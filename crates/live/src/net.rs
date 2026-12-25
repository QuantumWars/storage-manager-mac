//! The network: how much goes through, and how this Mac is connected.

use std::collections::HashMap;
use std::ffi::{CStr, c_void};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::process::Command;
use std::ptr::{null, null_mut};

use objc2_core_foundation::{CFString, CFType};
use objc2_core_wlan::CWWiFiClient;

use crate::registry::{Map, Value, own, value};

/// Bytes since the Mac started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Traffic {
    pub received: u64,
    pub sent: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wifi {
    /// In dBm. Closer to 0 is stronger.
    pub signal: i64,
    pub noise: i64,
    /// Megabits per second that the radio could do now.
    pub rate: f64,
    pub channel: i64,
}

/// The connection that macOS uses for the internet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Link {
    /// Such as `en0`.
    pub interface: String,
    pub address: Option<String>,
    pub address6: Option<String>,
    pub router: Option<String>,
    pub name_servers: Vec<String>,
    pub wifi: Option<Wifi>,
}

#[link(name = "SystemConfiguration", kind = "framework")]
unsafe extern "C" {
    fn SCDynamicStoreCopyValue(store: *const c_void, key: *const CFString) -> *const CFType;
}

fn setting(key: &str) -> Option<Map> {
    let key = CFString::from_str(key);
    // SAFETY: no store means a temporary one. The call hands over what it made.
    let found = unsafe { own(SCDynamicStoreCopyValue(null(), &raw const *key)) }?;
    if let Value::Map(m) = value(&found) { Some(m) } else { None }
}

/// The real interfaces, all named `en` and a number. Tunnels and bridges send
/// through these, so they would count twice.
fn is_real(name: &str) -> bool {
    name.strip_prefix("en").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

pub fn traffic() -> Traffic {
    let mut all = Traffic::default();
    let mut name =
        [libc::CTL_NET, libc::PF_ROUTE, 0, 0, libc::NET_RT_IFLIST2, 0];
    let mut len = 0usize;
    let mut ask = |buffer: *mut c_void, len: &mut usize| {
        // SAFETY: `buffer` is null or has room for `len` bytes.
        unsafe { libc::sysctl(name.as_mut_ptr(), 6, buffer, len, null_mut(), 0) }
    };
    if ask(null_mut(), &mut len) != 0 {
        return all;
    }
    // Leave room for an interface that appears in between.
    len += 1024;
    let mut buffer = vec![0u8; len];
    if ask(buffer.as_mut_ptr().cast(), &mut len) != 0 {
        return all;
    }
    let mut rest = &buffer[..len.min(buffer.len())];
    while let Some(size) = rest.first_chunk::<2>().map(|b| usize::from(u16::from_ne_bytes(*b))) {
        let Some((message, after)) = rest.split_at_checked(size).filter(|_| size >= 4) else { break };
        rest = after;
        if i32::from(message[3]) != libc::RTM_IFINFO2 || size < size_of::<libc::if_msghdr2>() {
            continue;
        }
        // SAFETY: the message is long enough, and the struct holds only integers.
        let info = unsafe { message.as_ptr().cast::<libc::if_msghdr2>().read_unaligned() };
        if interface_name(&message[size_of::<libc::if_msghdr2>()..]).is_some_and(is_real) {
            all.received += info.ifm_data.ifi_ibytes;
            all.sent += info.ifm_data.ifi_obytes;
        }
    }
    all
}

/// The name in the link address (`sockaddr_dl`) that follows each message. To
/// ask macOS for the name takes a hundred times as long.
fn interface_name(address: &[u8]) -> Option<&str> {
    const NAME: usize = 8;
    let len = usize::from(*address.get(5)?);
    std::str::from_utf8(address.get(NAME..NAME + len)?).ok()
}

/// The first address of each kind. Local IPv6 addresses are left out.
fn addresses(interface: &str) -> (Option<String>, Option<String>) {
    let (mut v4, mut v6) = (None, None);
    let mut first = null_mut();
    // SAFETY: the list is valid until it is freed below. An address is read as
    // the kind that its family says.
    unsafe {
        if libc::getifaddrs(&raw mut first) != 0 {
            return (None, None);
        }
        let mut next = first;
        while let Some(entry) = next.as_ref() {
            next = entry.ifa_next;
            let Some(address) = entry.ifa_addr.as_ref() else { continue };
            if CStr::from_ptr(entry.ifa_name).to_bytes() != interface.as_bytes() {
                continue;
            }
            match i32::from(address.sa_family) {
                libc::AF_INET if v4.is_none() => {
                    let a = entry.ifa_addr.cast::<libc::sockaddr_in>().read_unaligned();
                    v4 = Some(Ipv4Addr::from(u32::from_be(a.sin_addr.s_addr)).to_string());
                }
                libc::AF_INET6 if v6.is_none() => {
                    let a = entry.ifa_addr.cast::<libc::sockaddr_in6>().read_unaligned();
                    let a = Ipv6Addr::from(a.sin6_addr.s6_addr);
                    if !a.is_unicast_link_local() {
                        v6 = Some(a.to_string());
                    }
                }
                _ => {}
            }
        }
        libc::freeifaddrs(first);
    }
    (v4, v6)
}

fn wifi(interface: &str) -> Option<Wifi> {
    // SAFETY: these calls only read, and may come from any thread.
    unsafe {
        let radio = CWWiFiClient::sharedWiFiClient().interface()?;
        if radio.interfaceName()?.to_string() != interface || !radio.powerOn() {
            return None;
        }
        Some(Wifi {
            signal: radio.rssiValue() as i64,
            noise: radio.noiseMeasurement() as i64,
            rate: radio.transmitRate(),
            channel: radio.wlanChannel().map_or(0, |c| c.channelNumber() as i64),
        })
    }
}

/// `None` when there is no connection.
pub fn link() -> Option<Link> {
    let text = |m: &Map, key: &str| m.get(key).and_then(Value::text).map(str::to_owned);
    let v4 = setting("State:/Network/Global/IPv4");
    let global = v4.or_else(|| setting("State:/Network/Global/IPv6"))?;
    let interface = text(&global, "PrimaryInterface")?;
    let (address, address6) = addresses(&interface);
    let names = setting("State:/Network/Global/DNS").unwrap_or_default();
    let servers = names.get("ServerAddresses").map_or(&[][..], Value::list);
    Some(Link {
        address,
        address6,
        router: text(&global, "Router"),
        name_servers: servers.iter().filter_map(|s| s.text().map(str::to_owned)).collect(),
        wifi: wifi(&interface),
        interface,
    })
}

/// Bytes by process, for the connections that are open now.
pub fn by_process() -> HashMap<i32, Traffic> {
    let args = ["-P", "-L", "1", "-n", "-x", "-J", "bytes_in,bytes_out"];
    let Ok(out) = Command::new("/usr/bin/nettop").args(args).output() else {
        return HashMap::new();
    };
    String::from_utf8_lossy(&out.stdout).lines().filter_map(row).collect()
}

/// Reads rows such as `Google Chrome H.812,1024,2048,`.
fn row(line: &str) -> Option<(i32, Traffic)> {
    let mut parts = line.trim_end_matches(',').rsplitn(3, ',');
    let sent = parts.next()?.parse().ok()?;
    let received = parts.next()?.parse().ok()?;
    let pid = parts.next()?.rsplit_once('.')?.1.parse().ok()?;
    Some((pid, Traffic { received, sent }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_of_nettop() {
        let traffic = Traffic { received: 1024, sent: 2048 };
        assert_eq!(row("Google Chrome H.812,1024,2048,"), Some((812, traffic)));
        assert_eq!(row("com.apple.Safari,x.99,1024,2048,"), Some((99, traffic)));
        assert_eq!(row(",bytes_in,bytes_out,"), None);
    }

    #[test]
    fn names_of_interfaces() {
        assert_eq!(interface_name(b"\x14\x12\x0b\0\x06\x03\x06\0en0\x01\x02"), Some("en0"));
        assert_eq!(interface_name(b"\x14\x12\x0b\0\x06\x09\x06\0en0"), None);
        assert!(traffic().received > 0);
    }

    #[test]
    fn only_real_interfaces_count() {
        assert!(is_real("en0") && is_real("en12"));
        assert!(!is_real("utun3") && !is_real("en") && !is_real("bridge0") && !is_real("lo0"));
    }
}
