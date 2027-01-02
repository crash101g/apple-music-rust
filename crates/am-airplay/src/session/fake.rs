//! A receiver made for the test, on this computer: it pairs, answers and takes the
//! sound. It proves the parts of the sender fit together, not that a real speaker
//! accepts them.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::sync::mpsc;

use num_bigint::BigUint;
use plist::Value;
use sha2::{Digest, Sha512};

use super::*;
use crate::crypto::test_support::server_values;

pub struct Heard {
    pub requests: Vec<String>,
    pub volume: String,
}

pub struct Fake {
    pub addr: SocketAddr,
    pub packets: mpsc::Receiver<Vec<u8>>,
    pub key: mpsc::Receiver<Vec<u8>>,
    pub done: JoinHandle<Heard>,
}

fn read_message(socket: &mut TcpStream, cipher: &mut Option<Sealer>) -> Option<Vec<u8>> {
    let Some(cipher) = cipher else {
        let mut piece = [0; 4096];
        let read = socket.read(&mut piece).ok()?;
        return (read > 0).then(|| piece[..read].to_vec());
    };
    let mut length = [0; 2];
    socket.read_exact(&mut length).ok()?;
    let mut sealed = vec![0; usize::from(u16::from_le_bytes(length)) + 16];
    socket.read_exact(&mut sealed).ok()?;
    cipher.open(&sealed, &length)
}

fn answer(socket: &mut TcpStream, cipher: &mut Option<Sealer>, body: &[u8]) {
    let mut message =
        format!("RTSP/1.0 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
    message.extend_from_slice(body);
    if let Some(cipher) = cipher {
        let length = (message.len() as u16).to_le_bytes();
        let sealed = cipher.seal(&message, &length).0;
        message = length.to_vec();
        message.extend(sealed);
    }
    socket.write_all(&message).expect("an answer sent");
}

fn list(entries: Vec<(&str, Value)>) -> Vec<u8> {
    let entries = entries.into_iter().map(|(k, v)| (k.to_string(), v));
    let value = Value::Dictionary(Dictionary::from_iter(entries));
    let mut out = Vec::new();
    value.to_writer_binary(&mut out).expect("a list");
    out
}

pub fn start() -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let addr = listener.local_addr().expect("an address");
    let events = TcpListener::bind("127.0.0.1:0").expect("a port");
    let data = UdpSocket::bind("127.0.0.1:0").expect("a port");
    let control = UdpSocket::bind("127.0.0.1:0").expect("a port");
    let (packet_out, packets) = mpsc::channel();
    let (key_out, key) = mpsc::channel();

    let ports = (
        events.local_addr().expect("events").port(),
        data.local_addr().expect("data").port(),
        control.local_addr().expect("control").port(),
    );
    std::thread::spawn(move || {
        let mut packet = [0; 2048];
        while let Ok(length) = data.recv(&mut packet) {
            if packet_out.send(packet[..length].to_vec()).is_err() {
                break;
            }
        }
    });

    let done = std::thread::spawn(move || {
        let _kept = (control, events);
        let (mut socket, _) = listener.accept().expect("a sender");
        let (mut open, mut seal) = (None, None);
        let mut heard = Heard {
            requests: Vec::new(),
            volume: String::new(),
        };
        let server = server_values(&[7; 16], &[9; 32]);
        while let Some(message) = read_message(&mut socket, &mut open) {
            let end = message
                .windows(4)
                .position(|w| w == b"\r\n\r\n")
                .expect("a head")
                + 4;
            let head = String::from_utf8_lossy(&message[..end]).to_string();
            let body = &message[end..];
            let request = head.split(' ').take(2).collect::<Vec<_>>().join(" ");
            let method = request.split(' ').next().unwrap_or_default().to_string();
            heard.requests.push(method.clone());
            if request.ends_with("/pair-pin-start") {
                answer(&mut socket, &mut seal, &[]);
                continue;
            }
            if request.ends_with("/pair-setup") {
                if tlv::value(body, tlv::STATE) == Some(vec![1]) {
                    let reply = tlv::encode(&[
                        (tlv::STATE, &[2]),
                        (tlv::SALT, &[7; 16]),
                        (tlv::PUBLIC_KEY, &server.public),
                    ]);
                    answer(&mut socket, &mut seal, &reply);
                    continue;
                }
                let a = tlv::value(body, tlv::PUBLIC_KEY).expect("A");
                let proof = tlv::value(body, tlv::PROOF).expect("M1");
                let secret = server.secret(&BigUint::from_bytes_be(&a));
                let mut digest = Sha512::new();
                digest.update(&a);
                digest.update(&proof);
                digest.update(&secret);
                let reply = tlv::encode(&[(tlv::STATE, &[4]), (tlv::PROOF, &digest.finalize())]);
                answer(&mut socket, &mut seal, &reply);
                let sealer =
                    |info| Some(Sealer::new(&crypto::derive(&secret, "Control-Salt", info)));
                open = sealer("Control-Write-Encryption-Key");
                seal = sealer("Control-Read-Encryption-Key");
                continue;
            }
            let reply = match method.as_str() {
                "SETUP" => {
                    let wanted = Value::from_reader(Cursor::new(body)).expect("a list");
                    let streams = wanted.as_dictionary().and_then(|d| d.get("streams"));
                    match streams.and_then(Value::as_array) {
                        None => list(vec![("eventPort", u64::from(ports.0).into())]),
                        Some(streams) => {
                            let shk = streams[0].as_dictionary().and_then(|d| d.get("shk"));
                            let shk = shk.and_then(Value::as_data).expect("a key");
                            key_out.send(shk.to_vec()).expect("a test");
                            let stream = Value::Dictionary(Dictionary::from_iter([
                                ("dataPort", Value::from(u64::from(ports.1))),
                                ("controlPort", Value::from(u64::from(ports.2))),
                            ]));
                            list(vec![("streams", Value::Array(vec![stream]))])
                        }
                    }
                }
                "SET_PARAMETER" => {
                    heard.volume = String::from_utf8_lossy(body).trim().to_string();
                    Vec::new()
                }
                _ => Vec::new(),
            };
            answer(&mut socket, &mut seal, &reply);
            if method == "TEARDOWN" {
                break;
            }
        }
        heard
    });
    Fake {
        addr,
        packets,
        key,
        done,
    }
}
