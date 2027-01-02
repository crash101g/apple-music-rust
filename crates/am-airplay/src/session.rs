//! One receiver that is being played to: pairing, setting up, and the threads that
//! keep the sound going.

use std::collections::VecDeque;
use std::io::Cursor;
use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use plist::{Dictionary, Value};

use crate::crypto::{self, Sealer};
use crate::rtsp::Connection;
use crate::{alac, packets, tlv, Error};

pub const SAMPLE_RATE: u32 = 44_100;
pub const FRAMES_PER_PACKET: usize = 352;
/// How long after it is sent the sound is heard.
const LATENCY: u32 = 22_050 + SAMPLE_RATE;
pub const LATENCY_MS: f32 = LATENCY as f32 * 1000.0 / SAMPLE_RATE as f32;
/// Packets kept to be sent again, about eight seconds.
const KEPT: usize = 1024;
const FEEDBACK: Duration = Duration::from_secs(2);

/// Fills interleaved stereo samples at [`SAMPLE_RATE`] and returns how many frames
/// it had. What it had not is silence.
pub type Fill = Box<dyn FnMut(&mut [i16]) -> usize + Send>;

struct Shared {
    alive: AtomicBool,
    playing: AtomicBool,
    error: Mutex<Option<String>>,
    sent: Mutex<VecDeque<Vec<u8>>>,
    /// The sequence number and time of the next packet.
    next: Mutex<(u16, u32)>,
    /// The receiver is to drop what it has not played yet.
    flush: AtomicBool,
}

impl Shared {
    fn fail(&self, message: String) {
        self.alive.store(false, Ordering::Release);
        let mut error = self.error.lock().unwrap_or_else(PoisonError::into_inner);
        error.get_or_insert(message);
    }
}

pub struct Stream {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

impl Stream {
    /// Connects to a receiver and starts playing what `fill` gives. `modern` is where it
    /// takes AirPlay 2 and `classic` where it takes the AirPlay before it, which also goes
    /// where the first one is refused: it is plainer, and some receivers want more of
    /// AirPlay 2 than is known here. `volume` holds the bits of a gain from 0 to 1, sent
    /// to the receiver as its own volume.
    pub fn open(
        modern: Option<SocketAddr>,
        classic: Option<SocketAddr>,
        volume: Arc<AtomicU32>,
        fill: Fill,
    ) -> Result<Self, Error> {
        let nowhere = Error::Protocol("it has no address");
        let first = modern.map_or(Err(nowhere), Link::modern);
        let link = match (first, classic) {
            (Ok(link), _) => link,
            (Err(error), Some(classic)) => {
                tracing::info!(%error, "trying classic AirPlay");
                // Where both fail, the first one tells more.
                Link::classic(classic)
                    .map_err(|also| if modern.is_some() { error } else { also })?
            }
            (Err(error), None) => return Err(error),
        };
        link.play(volume, fill)
    }

    /// While paused nothing is taken from the source and the receiver hears silence.
    pub fn set_playing(&self, playing: bool) {
        self.shared.playing.store(playing, Ordering::Release);
        if !playing {
            // What is still on its way is not to be played.
            self.shared.flush.store(true, Ordering::Release);
            let mut sent = self
                .shared
                .sent
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            sent.clear();
        }
    }

    pub fn is_playing(&self) -> bool {
        self.shared.alive.load(Ordering::Acquire) && self.shared.playing.load(Ordering::Acquire)
    }

    pub fn last_error(&self) -> Option<String> {
        let error = self.shared.error.lock();
        error.unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.shared.alive.store(false, Ordering::Release);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> Result<JoinHandle<()>, Error> {
    let thread = std::thread::Builder::new().name(name.into());
    Ok(thread.spawn(work)?)
}

fn bind(local: IpAddr) -> Result<UdpSocket, Error> {
    let socket = UdpSocket::bind((local, 0))?;
    socket.set_read_timeout(Some(Duration::from_millis(200)))?;
    Ok(socket)
}

/// A receiver that waits for the sound.
struct Link {
    rtsp: Connection,
    uri: String,
    /// Stops what already runs when it is dropped.
    stream: Stream,
    audio: UdpSocket,
    control: UdpSocket,
    control_to: SocketAddr,
    /// The sound is encrypted, in AirPlay 2.
    sealer: Option<Sealer>,
    /// What an AirPlay 2 receiver wants open, whatever comes through it.
    events: Option<TcpStream>,
    session: u32,
    sequence: u16,
    timestamp: u32,
}

impl Stream {
    /// Nothing plays yet, but the time is told: a receiver asks for it while it answers.
    fn begin(timing: UdpSocket) -> Result<Self, Error> {
        let shared = Arc::new(Shared {
            alive: AtomicBool::new(true),
            playing: AtomicBool::new(true),
            error: Mutex::new(None),
            sent: Mutex::new(VecDeque::new()),
            next: Mutex::new((0, 0)),
            flush: AtomicBool::new(false),
        });
        // From here on, dropping the stream stops the threads: on an error too.
        let mut stream = Self {
            shared: shared.clone(),
            threads: Vec::new(),
        };
        let time = answer_time(timing, shared);
        stream.threads.push(spawn("airplay-time", time)?);
        Ok(stream)
    }
}

impl Link {
    fn modern(addr: SocketAddr) -> Result<Self, Error> {
        let mut rtsp = Connection::open(addr)?;
        let secret = pair(&mut rtsp)?;
        rtsp.encrypt(&secret);

        let local = rtsp.local_addr()?.ip();
        let timing = bind(local)?;
        let control = bind(local)?;
        let audio = bind(local)?;
        let session: u32 = rand::random();
        let uri = format!("rtsp://{local}/{session}");

        let event_port = setup_session(&mut rtsp, &uri, timing.local_addr()?.port())?;
        let stream = Stream::begin(timing)?;
        let events = TcpStream::connect_timeout(&(addr.ip(), event_port).into(), FEEDBACK)?;

        let key: [u8; 32] = rand::random();
        let ports = setup_audio(&mut rtsp, &uri, session, &key, control.local_addr()?.port())?;
        audio.connect((addr.ip(), ports.data))?;
        rtsp.request("RECORD", "RECORD", &uri, &[], &[])?;
        Ok(Self {
            rtsp,
            uri,
            stream,
            audio,
            control,
            control_to: (addr.ip(), ports.control).into(),
            sealer: Some(Sealer::new(&key)),
            events: Some(events),
            session,
            sequence: rand::random(),
            timestamp: rand::random(),
        })
    }

    /// The AirPlay of the first speakers, without encryption.
    fn classic(addr: SocketAddr) -> Result<Self, Error> {
        let mut rtsp = Connection::open(addr)?;
        let local = rtsp.local_addr()?.ip();
        let timing = bind(local)?;
        let control = bind(local)?;
        let audio = bind(local)?;
        let session: u32 = rand::random();
        let uri = format!("rtsp://{local}/{session}");

        let family = |ip: IpAddr| if ip.is_ipv4() { "IP4" } else { "IP6" };
        let sound = format!(
            "v=0\r\no=iTunes {session} 0 IN {} {local}\r\ns=iTunes\r\nc=IN {} {}\r\nt=0 0\r\n\
             m=audio 0 RTP/AVP 96\r\na=rtpmap:96 AppleLossless\r\n\
             a=fmtp:96 {FRAMES_PER_PACKET} 0 16 40 10 14 2 255 0 0 {SAMPLE_RATE}\r\n",
            family(local),
            family(addr.ip()),
            addr.ip(),
        );
        let headers = [("Content-Type", "application/sdp")];
        rtsp.request("ANNOUNCE", "ANNOUNCE", &uri, &headers, sound.as_bytes())?;

        let transport = format!(
            "RTP/AVP/UDP;unicast;interleaved=0-1;mode=record;control_port={};timing_port={}",
            control.local_addr()?.port(),
            timing.local_addr()?.port(),
        );
        let stream = Stream::begin(timing)?;
        let headers = [("Transport", transport.as_str())];
        let answer = rtsp.request("SETUP", "SETUP", &uri, &headers, &[])?;
        let port = |name: &str| {
            let mut fields = answer.header("Transport")?.split(';');
            let value = fields.find_map(|f| f.trim().strip_prefix(name)?.strip_prefix('='));
            value?.parse::<u16>().ok()
        };
        let data = port("server_port").ok_or(Error::Protocol("SETUP gave no port"))?;
        // Some take no questions about what was lost: then nothing listens there.
        let control_port = port("control_port").unwrap_or(data);
        rtsp.session = answer.header("Session").map(str::to_owned);
        audio.connect((addr.ip(), data))?;

        let (sequence, timestamp): (u16, u32) = (rand::random(), rand::random());
        let info = format!("seq={sequence};rtptime={timestamp}");
        let headers = [("Range", "npt=0-"), ("RTP-Info", info.as_str())];
        rtsp.request("RECORD", "RECORD", &uri, &headers, &[])?;
        Ok(Self {
            rtsp,
            uri,
            stream,
            audio,
            control,
            control_to: (addr.ip(), control_port).into(),
            sealer: None,
            events: None,
            session,
            sequence,
            timestamp,
        })
    }

    /// Starts the threads that keep the sound going.
    fn play(self, volume: Arc<AtomicU32>, fill: Fill) -> Result<Stream, Error> {
        let Self {
            mut rtsp,
            uri,
            mut stream,
            audio,
            control,
            control_to,
            sealer,
            events,
            session,
            sequence,
            timestamp,
        } = self;
        let shared = stream.shared.clone();
        let feedback = sealer.is_some();
        let mut gain = volume.load(Ordering::Relaxed);
        set_volume(&mut rtsp, &uri, f32::from_bits(gain))?;
        flush(&mut rtsp, &uri, sequence, timestamp)?;

        stream.threads.push(spawn(
            "airplay-control",
            resend(control.try_clone()?, shared.clone()),
        )?);
        let sender = Sender {
            audio,
            control,
            control_to,
            sealer,
            shared: shared.clone(),
            fill,
            sequence,
            timestamp,
            source: session,
        };
        stream.threads.push(spawn("airplay-audio", sender.run())?);

        let watched = shared.clone();
        stream.threads.push(spawn("airplay-rtsp", move || {
            let _events = events;
            let mut last = Instant::now();
            while watched.alive.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(100));
                let wanted = volume.load(Ordering::Relaxed);
                let mut result = Ok(());
                if watched.flush.swap(false, Ordering::AcqRel) {
                    let next = watched.next.lock();
                    let (sequence, timestamp) = *next.unwrap_or_else(PoisonError::into_inner);
                    result = flush(&mut rtsp, &uri, sequence, timestamp);
                }
                if result.is_ok() && wanted != gain {
                    gain = wanted;
                    result = set_volume(&mut rtsp, &uri, f32::from_bits(gain));
                }
                if feedback && result.is_ok() && last.elapsed() >= FEEDBACK {
                    last = Instant::now();
                    let sent = rtsp.request("feedback", "POST", "/feedback", &[], &[]);
                    result = sent.map(drop);
                }
                if let Err(error) = result {
                    watched.fail(error.to_string());
                }
            }
            let _ = rtsp.request("TEARDOWN", "TEARDOWN", &uri, &[], &[]);
        })?);
        Ok(stream)
    }
}

/// Transient pairing: the receiver keeps nothing of it.
fn pair(rtsp: &mut Connection) -> Result<Vec<u8>, Error> {
    let headers = [
        ("X-Apple-HKP", "4"),
        ("Content-Type", "application/octet-stream"),
    ];
    // Senders announce the pairing first; a receiver without this step ignores it.
    let _ = rtsp.request("pairing", "POST", "/pair-pin-start", &headers, &[]);
    let start = tlv::encode(&[
        (tlv::METHOD, &[0]),
        (tlv::STATE, &[1]),
        (tlv::FLAGS, &[0x10]),
    ]);
    let answer = rtsp.request("pairing", "POST", "/pair-setup", &headers, &start)?;
    let field = |data: &[u8], kind| {
        if tlv::value(data, tlv::ERROR).is_some() {
            return Err(Error::Protocol("pairing was refused"));
        }
        tlv::value(data, kind).ok_or(Error::Protocol("pairing is incomplete"))
    };
    let salt = field(&answer.body, tlv::SALT)?;
    let server = field(&answer.body, tlv::PUBLIC_KEY)?;
    let secret: [u8; 32] = rand::random();
    let proof = crypto::prove(&secret, &salt, &server)
        .ok_or(Error::Protocol("a pairing key that cannot be"))?;
    let reply = tlv::encode(&[
        (tlv::STATE, &[3]),
        (tlv::PUBLIC_KEY, &proof.public_key),
        (tlv::PROOF, &proof.proof),
    ]);
    let answer = rtsp.request("pairing", "POST", "/pair-setup", &headers, &reply)?;
    if field(&answer.body, tlv::PROOF)? != proof.expected {
        return Err(Error::Protocol("the receiver failed the pairing check"));
    }
    Ok(proof.key)
}

fn dictionary<const N: usize>(entries: [(&str, Value); N]) -> Value {
    Value::Dictionary(Dictionary::from_iter(entries))
}

fn setup(rtsp: &mut Connection, uri: &str, body: &Value) -> Result<Value, Error> {
    let mut bytes = Vec::new();
    body.to_writer_binary(&mut bytes)
        .map_err(|_| Error::Protocol("a request that cannot be written"))?;
    let headers = [("Content-Type", "application/x-apple-binary-plist")];
    let answer = rtsp.request("SETUP", "SETUP", uri, &headers, &bytes)?;
    Value::from_reader(Cursor::new(answer.body))
        .map_err(|_| Error::Protocol("SETUP answered no list"))
}

fn port(value: Option<&Value>) -> Result<u16, Error> {
    value
        .and_then(Value::as_unsigned_integer)
        .and_then(|port| u16::try_from(port).ok())
        .ok_or(Error::Protocol("SETUP gave no port"))
}

/// Returns the port of the events.
fn setup_session(rtsp: &mut Connection, uri: &str, timing: u16) -> Result<u16, Error> {
    let uuid = format!(
        "{:08X}-{:04X}-4{:03X}-A{:03X}-{:012X}",
        rand::random::<u32>(),
        rand::random::<u16>(),
        rand::random::<u16>() & 0xFFF,
        rand::random::<u16>() & 0xFFF,
        rand::random::<u64>() & 0xFFFF_FFFF_FFFF,
    );
    let body = dictionary([
        ("deviceID", "AA:BB:CC:DD:EE:FF".into()),
        ("macAddress", "AA:BB:CC:DD:EE:FF".into()),
        ("sessionUUID", uuid.into()),
        ("timingPort", u64::from(timing).into()),
        ("timingProtocol", "NTP".into()),
        ("isMultiSelectAirPlay", true.into()),
        ("groupContainsGroupLeader", false.into()),
        ("model", "iPhone14,3".into()),
        ("name", "Apple Music Rust".into()),
        ("osName", "iPhone OS".into()),
        ("osVersion", "16.5".into()),
        ("osBuildVersion", "20F66".into()),
        ("sourceVersion", "690.7.1".into()),
        ("senderSupportsRelay", false.into()),
        ("statsCollectionEnabled", false.into()),
    ]);
    let answer = setup(rtsp, uri, &body)?;
    port(answer.as_dictionary().and_then(|d| d.get("eventPort")))
}

struct Ports {
    data: u16,
    control: u16,
}

fn setup_audio(
    rtsp: &mut Connection,
    uri: &str,
    session: u32,
    key: &[u8; 32],
    control: u16,
) -> Result<Ports, Error> {
    let stream = dictionary([
        ("type", 96u64.into()),
        // ALAC, 44.1 kHz, 16 bit, stereo.
        ("audioFormat", 0x40000u64.into()),
        ("ct", 2u64.into()),
        ("spf", (FRAMES_PER_PACKET as u64).into()),
        ("sr", u64::from(SAMPLE_RATE).into()),
        ("audioMode", "default".into()),
        ("controlPort", u64::from(control).into()),
        ("isMedia", true.into()),
        ("latencyMin", 11_025u64.into()),
        ("latencyMax", 88_200u64.into()),
        ("shk", Value::Data(key.to_vec())),
        ("supportsDynamicStreamID", false.into()),
        ("streamConnectionID", u64::from(session).into()),
    ]);
    let body = dictionary([("streams", Value::Array(vec![stream]))]);
    let answer = setup(rtsp, uri, &body)?;
    let stream = answer
        .as_dictionary()
        .and_then(|d| d.get("streams"))
        .and_then(Value::as_array)
        .and_then(|streams| streams.first())
        .and_then(Value::as_dictionary)
        .ok_or(Error::Protocol("SETUP opened no stream"))?;
    Ok(Ports {
        data: port(stream.get("dataPort"))?,
        control: port(stream.get("controlPort"))?,
    })
}

/// The decibels AirPlay takes for a gain from 0 to 1: -30 is the quietest, and
/// -144 is silence.
fn decibels(gain: f32) -> f32 {
    if gain <= 0.0 {
        -144.0
    } else {
        30.0 * (gain.min(1.0) - 1.0)
    }
}

fn set_volume(rtsp: &mut Connection, uri: &str, gain: f32) -> Result<(), Error> {
    let body = format!("volume: {:.6}\r\n", decibels(gain));
    let headers = [("Content-Type", "text/parameters")];
    let method = "SET_PARAMETER";
    rtsp.request("the volume", method, uri, &headers, body.as_bytes())?;
    Ok(())
}

fn flush(rtsp: &mut Connection, uri: &str, sequence: u16, timestamp: u32) -> Result<(), Error> {
    let info = format!("seq={sequence};rtptime={timestamp}");
    let headers = [("Range", "npt=0-"), ("RTP-Info", info.as_str())];
    rtsp.request("FLUSH", "FLUSH", uri, &headers, &[])?;
    Ok(())
}

fn answer_time(socket: UdpSocket, shared: Arc<Shared>) -> impl FnOnce() {
    move || {
        let mut request = [0; 64];
        while shared.alive.load(Ordering::Acquire) {
            let Ok((length, from)) = socket.recv_from(&mut request) else {
                continue;
            };
            if let Some(reply) = packets::timing_reply(&request[..length], packets::ntp_now()) {
                let _ = socket.send_to(&reply, from);
            }
        }
    }
}

/// Sends again what the receiver says it missed.
fn resend(socket: UdpSocket, shared: Arc<Shared>) -> impl FnOnce() {
    move || {
        let mut request = [0; 64];
        while shared.alive.load(Ordering::Acquire) {
            let Ok((length, from)) = socket.recv_from(&mut request) else {
                continue;
            };
            let Some((first, count)) = packets::missing(&request[..length]) else {
                continue;
            };
            let sent = shared.sent.lock().unwrap_or_else(PoisonError::into_inner);
            let wanted = |packet: &&Vec<u8>| {
                let sequence = u16::from_be_bytes([packet[2], packet[3]]);
                sequence.wrapping_sub(first) < count
            };
            for packet in sent.iter().filter(wanted) {
                let _ = socket.send_to(&packets::resent(packet), from);
            }
        }
    }
}

struct Sender {
    audio: UdpSocket,
    control: UdpSocket,
    control_to: SocketAddr,
    /// None leaves the sound as it is, for classic AirPlay.
    sealer: Option<Sealer>,
    shared: Arc<Shared>,
    fill: Fill,
    sequence: u16,
    timestamp: u32,
    source: u32,
}

impl Sender {
    /// Sends one packet every time its sound is due.
    fn run(mut self) -> impl FnOnce() {
        move || {
            let start = Instant::now();
            let mut samples = [0i16; FRAMES_PER_PACKET * 2];
            let mut packet_number: u64 = 0;
            let mut synced = None;
            while self.shared.alive.load(Ordering::Acquire) {
                if synced.is_none_or(|at: Instant| at.elapsed() >= Duration::from_secs(1)) {
                    let first = synced.is_none();
                    let sync = packets::sync(first, self.timestamp, LATENCY, packets::ntp_now());
                    let _ = self.control.send_to(&sync, self.control_to);
                    synced = Some(Instant::now());
                }
                samples.fill(0);
                if self.shared.playing.load(Ordering::Acquire) {
                    (self.fill)(&mut samples);
                }
                self.send(packet_number == 0, &samples);

                packet_number += 1;
                let frames = packet_number * FRAMES_PER_PACKET as u64;
                let due = Duration::from_micros(frames * 1_000_000 / u64::from(SAMPLE_RATE));
                std::thread::sleep(due.saturating_sub(start.elapsed()));
            }
        }
    }

    fn send(&mut self, first: bool, samples: &[i16]) {
        let header = packets::audio_header(first, self.sequence, self.timestamp, self.source);
        let sound = alac::frame(samples);
        let mut packet = header.to_vec();
        if let Some(sealer) = &mut self.sealer {
            let (sealed, counter) = sealer.seal(&sound, &header[4..12]);
            packet.extend(sealed);
            packet.extend(counter.to_le_bytes());
        } else {
            packet.extend(sound);
        }
        // A packet lost here is asked again by the receiver.
        let _ = self.audio.send(&packet);
        let mut sent = self
            .shared
            .sent
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if sent.len() == KEPT {
            sent.pop_front();
        }
        sent.push_back(packet);
        drop(sent);
        self.sequence = self.sequence.wrapping_add(1);
        self.timestamp = self.timestamp.wrapping_add(FRAMES_PER_PACKET as u32);
        let next = self.shared.next.lock();
        *next.unwrap_or_else(PoisonError::into_inner) = (self.sequence, self.timestamp);
    }
}

#[cfg(test)]
mod fake;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_receiver_gets_the_sound_the_volume_and_the_end() {
        let fake = fake::start();
        let volume = Arc::new(AtomicU32::new(0.5f32.to_bits()));
        let fill = Box::new(|out: &mut [i16]| {
            out.fill(1234);
            out.len() / 2
        });
        let stream = Stream::open(Some(fake.addr), None, volume, fill).expect("a stream");
        let key: [u8; 32] = fake
            .key
            .recv()
            .expect("a key")
            .try_into()
            .expect("32 bytes");
        let patience = Duration::from_secs(2);
        let packet = fake.packets.recv_timeout(patience).expect("a packet");
        let (sealed, nonce) = packet[12..].split_at(packet.len() - 20);
        let mut full = [0; 12];
        full[4..].copy_from_slice(nonce);
        let clear = open_packet(&key, &full, sealed, &packet[4..12]);
        assert_eq!(clear, alac::frame(&[1234; FRAMES_PER_PACKET * 2]));
        assert_eq!(stream.last_error(), None);
        drop(stream);
        let heard = fake.done.join().expect("the receiver");
        assert_eq!(heard.volume, "volume: -15.000000");
        assert_eq!(
            heard.requests,
            [
                "POST",
                "POST",
                "POST",
                "SETUP",
                "SETUP",
                "RECORD",
                "SET_PARAMETER",
                "FLUSH",
                "TEARDOWN"
            ]
        );
    }

    fn open_packet(key: &[u8; 32], nonce: &[u8; 12], sealed: &[u8], aad: &[u8]) -> Vec<u8> {
        use chacha20poly1305::aead::{Aead, KeyInit, Payload};
        let cipher = chacha20poly1305::ChaCha20Poly1305::new(key.into());
        let payload = Payload { msg: sealed, aad };
        cipher
            .decrypt(nonce.into(), payload)
            .expect("the packet opens")
    }

    #[test]
    fn the_volume_goes_from_silence_to_full() {
        assert_eq!(decibels(0.0), -144.0);
        assert_eq!(decibels(1.0), 0.0);
        assert_eq!(decibels(0.5), -15.0);
    }
}
