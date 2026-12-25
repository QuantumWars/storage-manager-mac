//! Reads macOS's registry of hardware, and turns its values into plain ones.

use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_void};
use std::ptr::{NonNull, null, null_mut};

use objc2_core_foundation::{
    CFArray, CFBoolean, CFData, CFDictionary, CFNumber, CFRetained, CFString, CFType,
};

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(class: *const c_char) -> *mut CFDictionary;
    fn IOServiceNameMatching(name: *const c_char) -> *mut CFDictionary;
    /// Takes over `matching`.
    fn IOServiceGetMatchingServices(port: u32, matching: *mut CFDictionary, found: *mut u32) -> i32;
    fn IOIteratorNext(iterator: u32) -> u32;
    fn IOObjectRelease(object: u32) -> i32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: *const CFString,
        allocator: *const c_void,
        options: u32,
    ) -> *mut CFType;
    fn IORegistryEntryGetChildIterator(entry: u32, plane: *const c_char, found: *mut u32) -> i32;
}

pub type Map = HashMap<String, Value>;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Whole(i64),
    Real(f64),
    Yes(bool),
    Text(String),
    Bytes(Vec<u8>),
    List(Vec<Value>),
    Map(Map),
    Other,
}

impl Value {
    pub fn whole(&self) -> Option<i64> {
        match self {
            Value::Whole(n) => Some(*n),
            Value::Real(n) => Some(*n as i64),
            _ => None,
        }
    }

    pub fn yes(&self) -> bool {
        matches!(self, Value::Yes(true)) || matches!(self, Value::Whole(n) if *n != 0)
    }

    pub fn text(&self) -> Option<&str> {
        if let Value::Text(t) = self { Some(t) } else { None }
    }

    pub fn list(&self) -> &[Value] {
        if let Value::List(l) = self { l } else { &[] }
    }

    pub fn map(&self) -> Option<&Map> {
        if let Value::Map(m) = self { Some(m) } else { None }
    }
}

/// A whole number of a map, such as a counter.
pub fn whole(map: &Map, key: &str) -> Option<i64> {
    map.get(key)?.whole()
}

/// Copies a value of Core Foundation.
pub fn value(from: &CFType) -> Value {
    if let Some(s) = from.downcast_ref::<CFString>() {
        Value::Text(s.to_string())
    } else if let Some(b) = from.downcast_ref::<CFBoolean>() {
        Value::Yes(b.as_bool())
    } else if let Some(n) = from.downcast_ref::<CFNumber>() {
        match (n.is_float_type(), n.as_i64(), n.as_f64()) {
            (false, Some(n), _) => Value::Whole(n),
            (_, _, Some(n)) => Value::Real(n),
            _ => Value::Other,
        }
    } else if let Some(d) = from.downcast_ref::<CFData>() {
        Value::Bytes(d.to_vec())
    } else if let Some(a) = from.downcast_ref::<CFArray>() {
        // SAFETY: property lists hold only Core Foundation objects.
        let a = unsafe { a.cast_unchecked::<CFType>() };
        Value::List(a.to_vec().iter().map(|v| value(v)).collect())
    } else if let Some(d) = from.downcast_ref::<CFDictionary>() {
        Value::Map(map(d))
    } else {
        Value::Other
    }
}

/// Copies a dictionary. A number as a key turns into its text.
pub fn map(from: &CFDictionary) -> Map {
    // SAFETY: property lists hold only Core Foundation objects.
    let from = unsafe { from.cast_unchecked::<CFType, CFType>() };
    let (keys, values) = from.to_vecs();
    keys.iter()
        .zip(&values)
        .filter_map(|(k, v)| {
            let key = match value(k) {
                Value::Text(t) => t,
                Value::Whole(n) => n.to_string(),
                _ => return None,
            };
            Some((key, value(v)))
        })
        .collect()
}

/// Takes over an object that a function with Create or Copy in its name made.
///
/// # Safety
/// `made` must be null or such an object, of the type `T`.
pub unsafe fn own<T: objc2_core_foundation::Type>(made: *const T) -> Option<CFRetained<T>> {
    // SAFETY: the caller hands over an object with one reference.
    NonNull::new(made.cast_mut()).map(|p| unsafe { CFRetained::from_raw(p) })
}

/// Something in the registry.
pub struct Entry(u32);

impl Drop for Entry {
    fn drop(&mut self) {
        // SAFETY: this is the only owner of the reference.
        unsafe { IOObjectRelease(self.0) };
    }
}

fn entries(iterator: u32) -> Vec<Entry> {
    let iterator = Entry(iterator);
    // SAFETY: the iterator is valid, or 0, which gives 0.
    std::iter::from_fn(|| match unsafe { IOIteratorNext(iterator.0) } {
        0 => None,
        entry => Some(Entry(entry)),
    })
    .collect()
}

fn matching(wanted: *mut CFDictionary) -> Vec<Entry> {
    let mut found = 0;
    // SAFETY: `wanted` was just made, and this call takes it over.
    if wanted.is_null() || unsafe { IOServiceGetMatchingServices(0, wanted, &raw mut found) } != 0 {
        return Vec::new();
    }
    entries(found)
}

pub fn of_class(class: &CStr) -> Vec<Entry> {
    // SAFETY: the name ends in a NUL.
    matching(unsafe { IOServiceMatching(class.as_ptr()) })
}

pub fn of_name(name: &CStr) -> Vec<Entry> {
    // SAFETY: the name ends in a NUL.
    matching(unsafe { IOServiceNameMatching(name.as_ptr()) })
}

impl Entry {
    /// The entry itself. It is valid for as long as `self` is.
    pub fn raw(&self) -> u32 {
        self.0
    }

    pub fn get(&self, key: &str) -> Option<Value> {
        let key = CFString::from_str(key);
        // SAFETY: entry and key are valid, and a null allocator is the usual one.
        let made = unsafe { IORegistryEntryCreateCFProperty(self.0, &raw const *key, null(), 0) };
        // SAFETY: the call above hands over what it made.
        unsafe { own(made) }.map(|v| value(&v))
    }

    pub fn map(&self, key: &str) -> Option<Map> {
        if let Some(Value::Map(m)) = self.get(key) { Some(m) } else { None }
    }

    pub fn children(&self) -> Vec<Entry> {
        let mut found = 0;
        // SAFETY: the entry is valid, and the name of the plane ends in a NUL.
        let done = unsafe {
            IORegistryEntryGetChildIterator(self.0, c"IOService".as_ptr(), &raw mut found)
        };
        if done == 0 { entries(found) } else { Vec::new() }
    }
}

pub fn sysctl<T: Copy + Default>(name: &CStr) -> Option<T> {
    let mut value = T::default();
    let mut len = size_of::<T>();
    // SAFETY: `value` has room for `len` bytes. It is used only for plain numbers.
    let done = unsafe {
        libc::sysctlbyname(name.as_ptr(), (&raw mut value).cast(), &raw mut len, null_mut(), 0)
    };
    (done == 0 && len == size_of::<T>()).then_some(value)
}

pub fn sysctl_text(name: &CStr) -> Option<String> {
    let mut buffer = [0u8; 256];
    let mut len = buffer.len();
    // SAFETY: `buffer` has room for `len` bytes.
    let done = unsafe {
        libc::sysctlbyname(name.as_ptr(), buffer.as_mut_ptr().cast(), &raw mut len, null_mut(), 0)
    };
    let text = buffer.get(..len).filter(|_| done == 0)?;
    Some(String::from_utf8_lossy(text).trim_end_matches('\0').to_owned())
}
