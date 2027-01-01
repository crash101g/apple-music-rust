//! Finding the other devices of the network, over mDNS.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use tokio::sync::mpsc;

use crate::identity::clean_name;
use crate::protocol::DevicePlatform;

const SERVICE: &str = "_applemusicrust._tcp.local.";

#[derive(Debug, Clone)]
pub struct Found {
    pub device_id: String,
    pub name: String,
    pub platform: DevicePlatform,
    /// Every address to try, all of the local network.
    pub addrs: Vec<SocketAddr>,
}

#[derive(Debug)]
pub enum LanEvent {
    Up(Found),
    Down(String),
}

/// Whether an address is of the local network. Nothing else is called or answered.
pub fn is_nearby(ip: IpAddr) -> bool {
    let nearby = |ip: Ipv4Addr| ip.is_private() || ip.is_link_local() || ip.is_loopback();
    match ip {
        IpAddr::V4(ip) => nearby(ip),
        IpAddr::V6(ip) => ip.to_ipv4_mapped().is_some_and(nearby),
    }
}

/// Announces this device and listens for the others while it exists.
pub struct Discovery {
    daemon: ServiceDaemon,
    device_id: String,
    port: u16,
    fullname: Option<String>,
}

impl Discovery {
    pub fn start(
        device_id: &str,
        name: &str,
        port: u16,
        events: mpsc::Sender<LanEvent>,
    ) -> Result<Self, mdns_sd::Error> {
        let daemon = ServiceDaemon::new()?;
        let receiver = daemon.browse(SERVICE)?;
        let own = device_id.to_string();
        // It ends when the daemon does.
        let thread = std::thread::Builder::new().name("connect-mdns".into());
        let spawned = thread.spawn(move || {
            let mut known: HashMap<String, String> = HashMap::new();
            while let Ok(event) = receiver.recv() {
                let event = match event {
                    ServiceEvent::ServiceResolved(info) => {
                        let Some(found) = found(&info).filter(|f| f.device_id != own) else {
                            continue;
                        };
                        known.insert(info.get_fullname().into(), found.device_id.clone());
                        LanEvent::Up(found)
                    }
                    ServiceEvent::ServiceRemoved(_, fullname) => match known.remove(&fullname) {
                        Some(device_id) => LanEvent::Down(device_id),
                        None => continue,
                    },
                    _ => continue,
                };
                if events.blocking_send(event).is_err() {
                    break;
                }
            }
        });
        if let Err(error) = spawned {
            let _ = daemon.shutdown();
            return Err(mdns_sd::Error::Msg(error.to_string()));
        }
        let mut discovery = Self {
            daemon,
            device_id: device_id.to_string(),
            port,
            fullname: None,
        };
        discovery.announce(name);
        Ok(discovery)
    }

    /// Announces this device, under a new name if it already was.
    pub fn announce(&mut self, name: &str) {
        if let Some(old) = self.fullname.take() {
            let _ = self.daemon.unregister(&old);
        }
        let instance = format!("am-{}", &self.device_id[..12]);
        let properties = [
            ("id", self.device_id.as_str()),
            ("name", name),
            ("os", std::env::consts::OS),
            ("ver", "2"),
        ];
        let host = format!("{instance}.local.");
        let registered =
            ServiceInfo::new(SERVICE, &instance, &host, "", self.port, &properties[..]).and_then(
                |info| {
                    let info = info.enable_addr_auto();
                    let fullname = info.get_fullname().to_string();
                    self.daemon.register(info).map(|()| fullname)
                },
            );
        match registered {
            Ok(fullname) => self.fullname = Some(fullname),
            Err(error) => tracing::warn!(%error, "announcing this device failed"),
        }
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        if let Some(fullname) = self.fullname.take() {
            let _ = self.daemon.unregister(&fullname);
        }
        let _ = self.daemon.shutdown();
    }
}

fn found(info: &ServiceInfo) -> Option<Found> {
    if info.get_property_val_str("ver") != Some("2") {
        return None;
    }
    let device_id = info.get_property_val_str("id")?;
    if device_id.len() != 32 || !device_id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut addrs: Vec<SocketAddr> = info
        .get_addresses_v4()
        .into_iter()
        .map(|ip| SocketAddr::new(IpAddr::V4(*ip), info.get_port()))
        .filter(|addr| is_nearby(addr.ip()))
        .collect();
    if addrs.is_empty() {
        return None;
    }
    addrs.sort();
    addrs.truncate(4);
    Some(Found {
        device_id: device_id.to_string(),
        name: clean_name(info.get_property_val_str("name").unwrap_or_default()),
        platform: DevicePlatform::parse(info.get_property_val_str("os").unwrap_or_default()),
        addrs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_of_the_local_network_are_nearby() {
        for (ip, nearby) in [
            ("192.168.1.4", true),
            ("10.0.0.1", true),
            ("169.254.3.3", true),
            ("127.0.0.1", true),
            ("8.8.8.8", false),
            ("100.64.0.1", false),
            ("::ffff:8.8.8.8", false),
            ("2001:db8::1", false),
        ] {
            assert_eq!(is_nearby(ip.parse().unwrap()), nearby, "{ip}");
        }
    }
}
