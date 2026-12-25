//! What goes to and from the built-in disk, and how worn it is.

use std::ffi::c_void;
use std::ptr::null_mut;

use crate::registry::{Entry, of_class, whole};

/// Bytes since the Mac started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Traffic {
    pub read: u64,
    pub written: u64,
}

/// The built-in disk only. Its driver sits right on an NVMe device.
pub fn traffic() -> Traffic {
    let mut all = Traffic::default();
    for device in internal() {
        for driver in device.children() {
            let Some(counts) = driver.map("Statistics") else { continue };
            let bytes = |key| whole(&counts, key).unwrap_or(0).max(0) as u64;
            all.read += bytes("Bytes (Read)");
            all.written += bytes("Bytes (Write)");
        }
    }
    all
}

fn internal() -> Vec<Entry> {
    let mut devices = of_class(c"IOBlockStorageDevice");
    devices.retain(|d| d.get("NVMe SMART Capable").is_some_and(|c| c.yes()));
    devices
}

/// What the disk tells about its own health (SMART).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Health {
    /// How much of the promised life is used, in percent. It can pass 100.
    pub used_percent: u8,
    pub celsius: i32,
    /// Spare blocks left, and the least that is fine, in percent.
    pub spare_percent: u8,
    pub spare_least: u8,
    pub written: u64,
    pub read: u64,
    pub hours_on: u64,
    pub starts: u64,
    /// Times that the power went away without a warning.
    pub hard_stops: u64,
    pub errors: u64,
    /// The disk says that something is wrong.
    pub warning: bool,
}

type Uuid = [u8; 16];
const CLIENT: Uuid = *b"\xAA\x0F\xA6\xF9\xC2\xD6\x45\x7F\xB1\x0B\x59\xA1\x32\x53\x29\x2F";
const HEALTH: Uuid = *b"\xCC\xD1\xDB\x19\xFD\x9A\x4D\xAF\xBF\x95\x12\x45\x4B\x23\x0A\xB6";
const PLUG_IN: Uuid = *b"\xC2\x44\xE8\x58\x10\x9C\x11\xD4\x91\xD4\x00\x50\xE4\xC6\x42\x6F";

/// A Core Foundation UUID by value, as `QueryInterface` wants it.
#[repr(C)]
struct UuidBytes(Uuid);

/// The table of functions that every plug-in interface begins with.
#[repr(C)]
struct Functions {
    _reserved: *mut c_void,
    query: unsafe extern "C" fn(*mut c_void, UuidBytes, *mut *mut c_void) -> i32,
    _add_ref: unsafe extern "C" fn(*mut c_void) -> u32,
    release: unsafe extern "C" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct HealthFunctions {
    base: Functions,
    _version: u16,
    _revision: u16,
    read: unsafe extern "C" fn(*mut c_void, *mut [u8; 512]) -> i32,
}

unsafe extern "C" {
    fn IOCreatePlugInInterfaceForService(
        service: u32,
        client: *const c_void,
        interface: *const c_void,
        made: *mut *mut *mut Functions,
        score: *mut i32,
    ) -> i32;
    fn IODestroyPlugInInterface(interface: *mut *mut Functions) -> i32;
    fn CFUUIDCreateFromUUIDBytes(allocator: *const c_void, bytes: UuidBytes) -> *const c_void;
    fn CFRelease(object: *const c_void);
}

/// The answer of the disk, as the NVMe standard lays it out.
fn log_page(device: &Entry) -> Option<[u8; 512]> {
    let mut page = [0u8; 512];
    // SAFETY: the calls follow the rules for plug-ins: every object that is made
    // is released once, and an interface is used only if its query worked.
    unsafe {
        let client = CFUUIDCreateFromUUIDBytes(std::ptr::null(), UuidBytes(CLIENT));
        let plug_in_id = CFUUIDCreateFromUUIDBytes(std::ptr::null(), UuidBytes(PLUG_IN));
        let mut plug_in: *mut *mut Functions = null_mut();
        let mut score = 0;
        let made = IOCreatePlugInInterfaceForService(
            device.raw(),
            client,
            plug_in_id,
            &raw mut plug_in,
            &raw mut score,
        );
        CFRelease(client);
        CFRelease(plug_in_id);
        if made != 0 || plug_in.is_null() {
            return None;
        }
        let mut health: *mut *mut HealthFunctions = null_mut();
        let found =
            ((**plug_in).query)(plug_in.cast(), UuidBytes(HEALTH), (&raw mut health).cast());
        let mut done = false;
        if found == 0 && !health.is_null() {
            done = ((**health).read)(health.cast(), &raw mut page) == 0;
            ((**health).base.release)(health.cast());
        }
        IODestroyPlugInInterface(plug_in);
        done.then_some(page)
    }
}

fn parse(page: &[u8; 512]) -> Health {
    // The counters have 128 bits, of which the upper half stays empty.
    let count = |at: usize| page[at..].first_chunk().map_or(0, |b| u64::from_le_bytes(*b));
    // A unit is a thousand blocks of 512 bytes.
    let bytes = |at: usize| count(at).saturating_mul(512_000);
    Health {
        warning: page[0] != 0,
        celsius: i32::from(u16::from_le_bytes([page[1], page[2]])) - 273,
        spare_percent: page[3],
        spare_least: page[4],
        used_percent: page[5],
        read: bytes(32),
        written: bytes(48),
        starts: count(112),
        hours_on: count(128),
        hard_stops: count(144),
        errors: count(160),
    }
}

pub fn health() -> Option<Health> {
    internal().iter().find_map(log_page).map(|page| parse(&page))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_health_page() {
        let mut page = [0u8; 512];
        page[1..6].copy_from_slice(&[0x36, 0x01, 100, 99, 7]);
        page[48..56].copy_from_slice(&2_000_000u64.to_le_bytes());
        page[128] = 200;
        let h = parse(&page);
        assert_eq!((h.celsius, h.spare_percent, h.spare_least, h.used_percent), (37, 100, 99, 7));
        assert_eq!((h.written, h.hours_on, h.warning), (1_024_000_000_000, 200, false));
    }
}
