//! The AirPlay receivers of the local network, as mDNS announces them.

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};

const SERVICE: &str = "_airplay._tcp.local.";
/// How the AirPlay before AirPlay 2 is announced, by some speakers alone.
const CLASSIC: &str = "_raop._tcp.local.";
/// What the receivers of screens made after the same free program (RPiPlay, UxPlay and
/// others) all call themselves. They only take sound locked with the copy protection of
/// Apple, which is not for this app to imitate.
const SCREEN_PROGRAM: &str = "2e388006-13ba-4041-9a67-25dd4a43d536";
/// The feature that pairs without a code.
const PAIRS_ALONE: u64 = 1 << 48;
/// How long the first question waits for the answers of the network.
const FIRST_ANSWERS: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receiver {
    /// The same across restarts and changes of address.
    pub id: String,
    pub name: String,
    /// Where it takes AirPlay 2.
    pub modern: Option<SocketAddr>,
    /// Where it takes the AirPlay before.
    pub classic: Option<SocketAddr>,
    /// It only takes sound protected by Apple.
    pub protected: bool,
    pub access: Access,
}

/// Who the receiver says it lets in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Access {
    /// Access control: `2` lets in only the devices of its owner.
    control: Option<String>,
    flags: u64,
    password: bool,
}

const CODE_FLAG: u64 = 0x8;
const PASSWORD_FLAG: u64 = 0x80;

impl Access {
    fn new(control: Option<&str>, flags: Option<&str>, password: Option<&str>) -> Self {
        let flags = flags.and_then(|f| f.strip_prefix("0x"));
        let flags = flags.and_then(|f| u64::from_str_radix(f, 16).ok());
        Self {
            control: control.map(str::to_string),
            flags: flags.unwrap_or(0),
            password: password == Some("true"),
        }
    }

    /// Why it does not let us in, as far as what it announces tells.
    pub fn refusal(&self) -> String {
        let control = self.control.as_deref();
        let reason = if control == Some("2") {
            "it only lets in its owner's devices: on a Mac, set \"Allow AirPlay for\" to \
             \"Anyone on the Same Network\""
        } else if self.password || self.flags & PASSWORD_FLAG != 0 {
            "it asks for a password, which is not supported yet: turn the password off"
        } else if self.flags & CODE_FLAG != 0 {
            "it asks for a code, which is not supported yet"
        } else {
            "it does not let this device in"
        };
        let control = control.unwrap_or("-");
        format!("{reason} (act={control}, flags={:#x})", self.flags)
    }
}

struct Browser {
    found: &'static Mutex<BTreeMap<String, Receiver>>,
    started: Instant,
}

/// The receivers known now. The first call starts the search and waits a moment.
pub fn receivers() -> Vec<Receiver> {
    static BROWSER: OnceLock<Option<Browser>> = OnceLock::new();
    let Some(browser) = BROWSER.get_or_init(start) else {
        return Vec::new();
    };
    std::thread::sleep(FIRST_ANSWERS.saturating_sub(browser.started.elapsed()));
    let found = browser.found.lock().unwrap_or_else(PoisonError::into_inner);
    found.values().cloned().collect()
}

fn start() -> Option<Browser> {
    static FOUND: Mutex<BTreeMap<String, Receiver>> = Mutex::new(BTreeMap::new());
    let search = || {
        let daemon = ServiceDaemon::new()?;
        let services = [daemon.browse(SERVICE)?, daemon.browse(CLASSIC)?];
        Ok::<_, mdns_sd::Error>((daemon, services))
    };
    let (daemon, services) = match search() {
        Ok(started) => started,
        Err(error) => {
            tracing::warn!(%error, "cannot look for AirPlay receivers");
            return None;
        }
    };
    for events in services {
        let daemon = daemon.clone();
        let listen = move || {
            // The search ends when the daemon does: it lives as long as this thread.
            let _daemon = daemon;
            while let Ok(event) = events.recv() {
                let mut found = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
                match event {
                    ServiceEvent::ServiceResolved(info) => add(&mut found, &info),
                    ServiceEvent::ServiceRemoved(_, fullname) => remove(&mut found, &fullname),
                    _ => {}
                }
            }
        };
        let thread = std::thread::Builder::new().name("airplay-mdns".into());
        thread.spawn(listen).ok()?;
    }
    Some(Browser {
        found: &FOUND,
        started: Instant::now(),
    })
}

/// A receiver is known by its name, which both services have.
fn name_of(fullname: &str) -> Option<(String, bool)> {
    if let Some(name) = fullname.strip_suffix(SERVICE) {
        return Some((name.trim_end_matches('.').to_string(), false));
    }
    let name = fullname.strip_suffix(CLASSIC)?.trim_end_matches('.');
    // The address of the hardware comes before it.
    Some((name.split_once('@')?.1.to_string(), true))
}

fn add(found: &mut BTreeMap<String, Receiver>, info: &ServiceInfo) {
    let address = info.get_addresses().iter().find(|a| a.is_ipv4());
    // A Mac that receives AirPlay announces itself too: it is not another speaker.
    let Some(address) = address.filter(|address| !is_own(**address)) else {
        return;
    };
    let Some((name, classic)) = name_of(info.get_fullname()) else {
        return;
    };
    let property = |name| info.get_property_val_str(name);
    let addr = Some(SocketAddr::new(*address, info.get_port()));
    let receiver = found.entry(name.clone()).or_insert_with(|| Receiver {
        id: name.clone(),
        name,
        modern: None,
        classic: None,
        protected: false,
        access: Access::default(),
    });
    if classic {
        // Without encryption, and with a sound that is not compressed by anything else.
        let plain = property("et").is_none_or(|kinds| kinds.split(',').any(|k| k == "0"));
        receiver.classic = addr.filter(|_| plain);
        return;
    }
    if let Some(id) = property("deviceid") {
        receiver.id = id.to_string();
    }
    receiver.access = Access::new(property("act"), property("flags"), property("pw"));
    receiver.protected = property("pi") == Some(SCREEN_PROGRAM);
    receiver.modern = addr.filter(|_| pairs_alone(property("features")));
}

/// Whether it can be paired with as this app does. One that does not say is asked.
fn pairs_alone(features: Option<&str>) -> bool {
    let word = |text: &str| u64::from_str_radix(text.trim().trim_start_matches("0x"), 16).ok();
    let Some((low, high)) = features.and_then(|f| f.split_once(',')) else {
        return features.is_none();
    };
    let features = word(low)
        .zip(word(high))
        .map(|(low, high)| high << 32 | low);
    features.is_none_or(|features| features & PAIRS_ALONE != 0)
}

fn remove(found: &mut BTreeMap<String, Receiver>, fullname: &str) {
    let Some((name, classic)) = name_of(fullname) else {
        return;
    };
    let Some(receiver) = found.get_mut(&name) else {
        return;
    };
    if classic {
        receiver.classic = None;
    } else {
        receiver.modern = None;
        receiver.protected = false;
    }
    if receiver.modern.is_none() && receiver.classic.is_none() {
        found.remove(&name);
    }
}

/// Only an address of this computer can be bound.
fn is_own(address: IpAddr) -> bool {
    !cfg!(test) && !address.is_loopback() && UdpSocket::bind((address, 0)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_services_are_one_speaker() {
        let mut found = BTreeMap::new();
        let announce = |service: &str, name: &str, port, properties: &[(&str, &str)]| {
            ServiceInfo::new(service, name, "a.local.", "10.0.0.9", port, properties).unwrap()
        };
        let classic = announce(CLASSIC, "AABBCCDDEEFF@Desk", 5000, &[("et", "0,1")]);
        add(&mut found, &classic);
        assert_eq!(found["Desk"].id, "Desk");
        let features = ("features", "0x405C4A00,0x5C340");
        let id = ("deviceid", "AA:BB:CC:DD:EE:FF");
        add(
            &mut found,
            &announce(SERVICE, "Desk", 7000, &[features, id]),
        );
        let desk = &found["Desk"];
        assert_eq!((found.len(), desk.id.as_str()), (1, "AA:BB:CC:DD:EE:FF"));
        assert_eq!(desk.modern.map(|a| a.port()), Some(7000));
        assert_eq!(desk.classic.map(|a| a.port()), Some(5000));
        assert!(!desk.protected);

        let screen = [("features", "0x527FFEE6,0x0"), ("pi", SCREEN_PROGRAM)];
        add(&mut found, &announce(SERVICE, "Screen", 7000, &screen));
        assert!(found["Screen"].protected && found["Screen"].modern.is_none());

        remove(&mut found, &format!("AABBCCDDEEFF@Desk.{CLASSIC}"));
        assert!(found["Desk"].classic.is_none());
        remove(&mut found, &format!("Desk.{SERVICE}"));
        assert!(!found.contains_key("Desk"));
    }

    #[test]
    fn the_refusal_says_what_the_receiver_asks_for() {
        let says = |control, flags, password| Access::new(control, flags, password).refusal();
        assert!(says(Some("2"), Some("0x4"), None).contains("Anyone on the Same Network"));
        assert!(says(Some("0"), Some("0x84"), None).contains("password"));
        assert!(says(None, Some("0x8"), None).contains("code"));
        assert!(says(None, None, None).ends_with("(act=-, flags=0x0)"));
    }
}
