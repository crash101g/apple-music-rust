//! The connection that controls a receiver: RTSP, and HTTP for pairing, on one
//! socket that is encrypted once paired.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use crate::crypto::{derive, Sealer};
use crate::Error;

const PATIENCE: Duration = Duration::from_secs(5);
/// The longest piece of an encrypted message.
const FRAME: usize = 1024;
const TAG: usize = 16;
const LARGEST: usize = 1 << 20;

pub struct Connection {
    socket: TcpStream,
    ciphers: Option<(Sealer, Sealer)>,
    /// Decrypted bytes not read yet.
    clear: Vec<u8>,
    sequence: u32,
    /// Identifies this sender to the receiver.
    identity: String,
    /// What a classic receiver calls this session, sent back with every request.
    pub session: Option<String>,
}

pub struct Response {
    pub status: u16,
    head: String,
    pub body: Vec<u8>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        let mut lines = self.head.split("\r\n").filter_map(|l| l.split_once(':'));
        let (_, value) = lines.find(|(found, _)| found.eq_ignore_ascii_case(name))?;
        Some(value.trim())
    }
}

impl Connection {
    pub fn open(addr: SocketAddr) -> Result<Self, Error> {
        let socket = TcpStream::connect_timeout(&addr, PATIENCE)?;
        socket.set_read_timeout(Some(PATIENCE))?;
        socket.set_write_timeout(Some(PATIENCE))?;
        socket.set_nodelay(true)?;
        Ok(Self {
            socket,
            ciphers: None,
            clear: Vec::new(),
            sequence: 0,
            identity: format!("{:016X}", rand::random::<u64>()),
            session: None,
        })
    }

    pub fn local_addr(&self) -> Result<SocketAddr, Error> {
        Ok(self.socket.local_addr()?)
    }

    /// Encrypts everything from now on, with keys made from the pairing secret.
    pub fn encrypt(&mut self, secret: &[u8]) {
        let key = |info| Sealer::new(&derive(secret, "Control-Salt", info));
        self.ciphers = Some((
            key("Control-Write-Encryption-Key"),
            key("Control-Read-Encryption-Key"),
        ));
    }

    /// Sends a request and waits for its answer. `what` names it in errors.
    pub fn request(
        &mut self,
        what: &'static str,
        method: &str,
        uri: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Result<Response, Error> {
        let protocol = if uri.starts_with("/pair") {
            "HTTP/1.1"
        } else {
            "RTSP/1.0"
        };
        let mut message = format!(
            "{method} {uri} {protocol}\r\nCSeq: {}\r\nUser-Agent: AirPlay/550.10\r\n\
             DACP-ID: {id}\r\nClient-Instance: {id}\r\nActive-Remote: 1\r\n",
            self.sequence,
            id = self.identity,
        );
        self.sequence += 1;
        if let Some(session) = &self.session {
            message.push_str(&format!("Session: {session}\r\n"));
        }
        for (name, value) in headers {
            message.push_str(&format!("{name}: {value}\r\n"));
        }
        message.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
        let mut message = message.into_bytes();
        message.extend_from_slice(body);
        self.send(&message)?;

        let response = self.response()?;
        if response.status != 200 {
            return Err(Error::Refused {
                what,
                status: response.status,
            });
        }
        Ok(response)
    }

    fn send(&mut self, message: &[u8]) -> Result<(), Error> {
        let Some((out, _)) = &mut self.ciphers else {
            return Ok(self.socket.write_all(message)?);
        };
        let mut sealed = Vec::new();
        for piece in message.chunks(FRAME) {
            let length = (piece.len() as u16).to_le_bytes();
            sealed.extend_from_slice(&length);
            sealed.extend(out.seal(piece, &length).0);
        }
        Ok(self.socket.write_all(&sealed)?)
    }

    /// Reads some more of the answer into `clear`.
    fn receive(&mut self) -> Result<(), Error> {
        let Some((_, back)) = &mut self.ciphers else {
            let mut piece = [0; 2048];
            let read = self.socket.read(&mut piece)?;
            if read == 0 {
                return Err(Error::Protocol("the connection was closed"));
            }
            self.clear.extend_from_slice(&piece[..read]);
            return Ok(());
        };
        let mut length = [0; 2];
        self.socket.read_exact(&mut length)?;
        let mut sealed = vec![0; usize::from(u16::from_le_bytes(length)) + TAG];
        self.socket.read_exact(&mut sealed)?;
        let clear = back.open(&sealed, &length);
        self.clear
            .extend(clear.ok_or(Error::Protocol("a message did not decrypt"))?);
        Ok(())
    }

    fn response(&mut self) -> Result<Response, Error> {
        let header_end = loop {
            if let Some(at) = self.clear.windows(4).position(|w| w == b"\r\n\r\n") {
                break at + 4;
            }
            if self.clear.len() > LARGEST {
                return Err(Error::Protocol("endless headers"));
            }
            self.receive()?;
        };
        let (status, length) =
            parse_head(&self.clear[..header_end]).ok_or(Error::Protocol("no status line"))?;
        if length > LARGEST {
            return Err(Error::Protocol("an answer too long"));
        }
        while self.clear.len() < header_end + length {
            self.receive()?;
        }
        let mut body: Vec<u8> = self.clear.drain(..header_end + length).collect();
        let head = body.drain(..header_end).collect::<Vec<_>>();
        let head = String::from_utf8_lossy(&head).into_owned();
        Ok(Response { status, head, body })
    }
}

/// The status and the length of the body.
fn parse_head(head: &[u8]) -> Option<(u16, usize)> {
    let head = std::str::from_utf8(head).ok()?;
    let mut lines = head.split("\r\n");
    let status = lines.next()?.split(' ').nth(1)?.parse().ok()?;
    let length = lines
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse().ok());
    Some((status, length.unwrap_or(0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_head_of_an_answer_gives_status_and_length() {
        let head = b"RTSP/1.0 200 OK\r\ncontent-length: 12\r\nCSeq: 1\r\n\r\n";
        assert_eq!(parse_head(head), Some((200, 12)));
        assert_eq!(parse_head(b"HTTP/1.1 470 No\r\n\r\n"), Some((470, 0)));
    }
}
