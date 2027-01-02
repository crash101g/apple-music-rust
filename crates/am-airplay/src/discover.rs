//! The AirPlay receivers of the local network, as mDNS announces them.

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};

const SERVICE: &str = "_airplay._tcp.local.";
/// How long the first question waits for the answers of the network.
const FIRST_ANSWERS: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receiver {
    /// The same across restarts and changes of address.
    pub id: String,
    pub name: String,
    pub addr: SocketAddr,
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
    let daemon = ServiceDaemon::new()
        .and_then(|daemon| daemon.browse(SERVICE).map(|events| (daemon, events)));
    let (daemon, events) = match daemon {
        Ok(started) => started,
        Err(error) => {
            tracing::warn!(%error, "cannot look for AirPlay receivers");
            return None;
        }
    };
    let listen = move || {
        // The search ends when the daemon does: it lives as long as this thread.
        let _daemon = daemon;
        while let Ok(event) = events.recv() {
            let mut found = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
            match event {
                ServiceEvent::ServiceResolved(info) => {
                    if let Some(receiver) = receiver(&info) {
                        found.insert(info.get_fullname().to_string(), receiver);
                    }
                }
                ServiceEvent::ServiceRemoved(_, fullname) => {
                    found.remove(&fullname);
                }
                _ => {}
            }
        }
    };
    let thread = std::thread::Builder::new().name("airplay-mdns".into());
    thread.spawn(listen).ok()?;
    Some(Browser {
        found: &FOUND,
        started: Instant::now(),
    })
}

fn receiver(info: &ServiceInfo) -> Option<Receiver> {
    let address = info
        .get_addresses()
        .iter()
        .find(|address| address.is_ipv4())?;
    // A Mac that receives AirPlay announces itself too: it is not another speaker.
    if is_own(*address) {
        return None;
    }
    let name = info.get_fullname().strip_suffix(SERVICE)?;
    let name = name.trim_end_matches('.').to_string();
    let id = info.get_property_val_str("deviceid").unwrap_or(&name);
    let property = |name| info.get_property_val_str(name);
    Some(Receiver {
        access: Access::new(property("act"), property("flags"), property("pw")),
        id: id.to_string(),
        addr: SocketAddr::new(*address, info.get_port()),
        name,
    })
}

/// Only an address of this computer can be bound.
fn is_own(address: IpAddr) -> bool {
    !cfg!(test) && !address.is_loopback() && UdpSocket::bind((address, 0)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_refusal_says_what_the_receiver_asks_for() {
        let says = |control, flags, password| Access::new(control, flags, password).refusal();
        assert!(says(Some("2"), Some("0x4"), None).contains("Anyone on the Same Network"));
        assert!(says(Some("0"), Some("0x84"), None).contains("password"));
        assert!(says(None, Some("0x8"), None).contains("code"));
        assert!(says(None, None, None).ends_with("(act=-, flags=0x0)"));
    }
}
