//! What the disk itself says: the APFS container, its volumes and snapshots.

use std::io;
use std::process::Command;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Volume {
    pub name: String,
    pub role: String,
    pub device: String,
    pub used: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Container {
    pub size: u64,
    pub free: u64,
    pub volumes: Vec<Volume>,
}

impl Container {
    pub fn data(&self) -> Option<&Volume> {
        self.volumes.iter().find(|v| v.role == "Data")
    }

    /// Space that belongs to the container and to no volume.
    pub fn overhead(&self) -> u64 {
        let used: u64 = self.volumes.iter().map(|v| v.used).sum();
        self.size.saturating_sub(self.free).saturating_sub(used)
    }
}

fn run(program: &str, args: &[&str]) -> io::Result<Vec<u8>> {
    let out = Command::new(program).args(args).output()?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(io::Error::other(format!("{program}: {}", String::from_utf8_lossy(&out.stderr).trim())))
    }
}

/// The container that holds the startup disk's Data volume.
pub fn startup_container() -> io::Result<Container> {
    let device = data_device()?;
    let bytes = run("/usr/sbin/diskutil", &["apfs", "list", "-plist"])?;
    parse_containers(&bytes, &device)
        .ok_or_else(|| io::Error::other("diskutil did not list the startup disk"))
}

/// The device of the Data volume, such as `disk3s1`.
fn data_device() -> io::Result<String> {
    // SAFETY: an all-zero `statfs` is valid, and the call fills it in.
    let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: the path is NUL-terminated and `fs` outlives the call.
    if unsafe { libc::statfs(c"/System/Volumes/Data".as_ptr(), &raw mut fs) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let name: Vec<u8> =
        fs.f_mntfromname.iter().take_while(|c| **c != 0).map(|c| *c as u8).collect();
    let name = String::from_utf8_lossy(&name).into_owned();
    Ok(name.trim_start_matches("/dev/").to_string())
}

fn parse_containers(bytes: &[u8], device: &str) -> Option<Container> {
    let root = plist::Value::from_reader(io::Cursor::new(bytes)).ok()?;
    let number = |d: &plist::Dictionary, key: &str| d.get(key)?.as_unsigned_integer();
    let text = |d: &plist::Dictionary, key: &str| Some(d.get(key)?.as_string()?.to_string());
    for container in root.as_dictionary()?.get("Containers")?.as_array()? {
        let c = container.as_dictionary()?;
        let volumes: Vec<Volume> = c
            .get("Volumes")?
            .as_array()?
            .iter()
            .filter_map(|v| {
                let v = v.as_dictionary()?;
                let role = v.get("Roles")?.as_array()?.first().and_then(|r| r.as_string());
                Some(Volume {
                    name: text(v, "Name")?,
                    role: role.unwrap_or("").to_string(),
                    device: text(v, "DeviceIdentifier")?,
                    used: number(v, "CapacityInUse")?,
                })
            })
            .collect();
        if volumes.iter().any(|v| v.device == device) {
            return Some(Container {
                size: number(c, "CapacityCeiling")?,
                free: number(c, "CapacityFree")?,
                volumes,
            });
        }
    }
    None
}

/// Names of the local snapshots of the Data volume.
pub fn snapshots() -> Vec<String> {
    let Ok(out) = run("/usr/bin/tmutil", &["listlocalsnapshots", "/System/Volumes/Data"]) else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out)
        .lines()
        .filter(|l| l.starts_with("com.apple."))
        .map(str::to_string)
        .collect()
}

fn space() -> io::Result<libc::statfs> {
    // SAFETY: as in `data_device`.
    let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: as in `data_device`.
    if unsafe { libc::statfs(c"/System/Volumes/Data".as_ptr(), &raw mut fs) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(fs)
}

/// Free bytes at this moment, straight from the file system.
pub fn free_now() -> io::Result<u64> {
    space().map(|fs| fs.f_bavail * u64::from(fs.f_bsize))
}

/// Bytes in use at this moment, on all volumes that share the space.
pub fn used_now() -> io::Result<u64> {
    space().map(|fs| (fs.f_blocks - fs.f_bfree.min(fs.f_blocks)) * u64::from(fs.f_bsize))
}

/// Free bytes as Finder counts them, with what macOS would purge on demand.
pub fn free_with_purgeable() -> Option<u64> {
    use objc2_foundation::{
        NSArray, NSNumber, NSString, NSURL, NSURLVolumeAvailableCapacityForImportantUsageKey,
    };
    let url = NSURL::fileURLWithPath(&NSString::from_str("/System/Volumes/Data"));
    // SAFETY: the key is a constant that Foundation defines.
    let key = unsafe { NSURLVolumeAvailableCapacityForImportantUsageKey };
    let values = url.resourceValuesForKeys_error(&NSArray::from_slice(&[key])).ok()?;
    let value = values.objectForKey(key)?;
    let number = value.downcast_ref::<NSNumber>()?;
    u64::try_from(number.as_i64()).ok()
}
