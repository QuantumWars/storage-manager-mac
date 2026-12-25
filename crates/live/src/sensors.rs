//! Temperatures, fans and power, from the controller that runs them (the SMC).
//! This only reads. Nothing here can change a fan.

use std::ffi::c_void;

use crate::registry::of_class;

unsafe extern "C" {
    static mach_task_self_: u32;
    fn IOServiceOpen(service: u32, task: u32, kind: u32, connection: *mut u32) -> i32;
    fn IOServiceClose(connection: u32) -> i32;
    fn IOConnectCallStructMethod(
        connection: u32,
        selector: u32,
        input: *const c_void,
        input_size: usize,
        output: *mut c_void,
        output_size: *mut usize,
    ) -> i32;
}

/// One question to the controller, and its answer.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Message {
    key: u32,
    version: [u8; 6],
    limits: [u32; 4],
    size: u32,
    kind: u32,
    attributes: u8,
    _pad: [u8; 3],
    result: u8,
    status: u8,
    command: u8,
    index: u32,
    bytes: [u8; 32],
}

const _: () = {
    assert!(size_of::<Message>() == 80);
    assert!(std::mem::offset_of!(Message, limits) == 12);
    assert!(std::mem::offset_of!(Message, result) == 40);
    assert!(std::mem::offset_of!(Message, bytes) == 48);
};

const READ: u8 = 5;
const KEY_AT: u8 = 8;
const KEY_INFO: u8 = 9;

struct Controller(u32);

impl Drop for Controller {
    fn drop(&mut self) {
        // SAFETY: the connection is open, and closed only here.
        unsafe { IOServiceClose(self.0) };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    name: [u8; 4],
    size: u32,
    kind: [u8; 4],
}

impl Controller {
    fn open() -> Option<Controller> {
        let service = of_class(c"AppleSMC").into_iter().next()?;
        let mut connection = 0;
        // SAFETY: the service is valid, and the call fills in the connection.
        let done = unsafe { IOServiceOpen(service.raw(), mach_task_self_, 0, &raw mut connection) };
        (done == 0).then_some(Controller(connection))
    }

    fn ask(&self, question: &Message) -> Option<Message> {
        const SELECTOR: u32 = 2;
        let mut answer = Message::default();
        let mut size = size_of::<Message>();
        // SAFETY: both structs have the layout and size that the driver expects.
        let done = unsafe {
            IOConnectCallStructMethod(
                self.0,
                SELECTOR,
                (&raw const *question).cast(),
                size,
                (&raw mut answer).cast(),
                &raw mut size,
            )
        };
        (done == 0 && answer.result == 0).then_some(answer)
    }

    fn key(&self, name: [u8; 4]) -> Option<Key> {
        let question =
            Message { key: u32::from_be_bytes(name), command: KEY_INFO, ..Message::default() };
        let answer = self.ask(&question)?;
        Some(Key { name, size: answer.size, kind: answer.kind.to_be_bytes() })
    }

    fn read(&self, key: Key) -> Option<f64> {
        let question = Message {
            key: u32::from_be_bytes(key.name),
            size: key.size,
            command: READ,
            ..Message::default()
        };
        number(key.kind, &self.ask(&question)?.bytes)
    }

    /// The names of all values, about two thousand.
    fn names(&self) -> Vec<[u8; 4]> {
        let count = self.key(*b"#KEY").and_then(|k| self.read(k)).unwrap_or(0.0) as u32;
        (0..count)
            .filter_map(|index| {
                self.ask(&Message { command: KEY_AT, index, ..Message::default() })
            })
            .map(|answer| answer.key.to_be_bytes())
            .collect()
    }
}

/// The kinds of numbers that Apple silicon uses.
fn number(kind: [u8; 4], b: &[u8; 32]) -> Option<f64> {
    match &kind {
        b"flt " => Some(f64::from(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))),
        b"ui8 " => Some(f64::from(b[0])),
        b"ui16" => Some(f64::from(u16::from_be_bytes([b[0], b[1]]))),
        b"ui32" => Some(f64::from(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    Processor,
    Graphics,
    Memory,
    Disk,
    Battery,
    Wireless,
    Air,
}

impl Place {
    pub fn label(self) -> &'static str {
        match self {
            Place::Processor => "Processor",
            Place::Graphics => "Graphics",
            Place::Memory => "Memory",
            Place::Disk => "SSD",
            Place::Battery => "Battery",
            Place::Wireless => "Wi-Fi",
            Place::Air => "Air inside",
        }
    }

    /// The first letters of a name tell where the sensor is.
    fn of(name: [u8; 4]) -> Option<Place> {
        match &name[..2] {
            b"Tp" | b"Te" => Some(Place::Processor),
            b"Tg" => Some(Place::Graphics),
            b"Tm" => Some(Place::Memory),
            b"TH" => Some(Place::Disk),
            b"TB" => Some(Place::Battery),
            b"TW" => Some(Place::Wireless),
            b"Ta" => Some(Place::Air),
            _ => None,
        }
    }
}

/// A place in the Mac, in °C.
#[derive(Clone, Copy, Debug)]
pub struct Heat {
    pub place: Place,
    pub mean: f64,
    pub hottest: f64,
    pub sensors: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Fan {
    pub rpm: f64,
    pub least: f64,
    pub most: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Sensors {
    pub heat: Vec<Heat>,
    pub fans: Vec<Fan>,
    /// What the whole Mac uses, in watts.
    pub total_watts: Option<f64>,
    /// What comes in from the charger, in watts.
    pub charger_watts: Option<f64>,
}

impl Sensors {
    pub fn at(&self, place: Place) -> Option<&Heat> {
        self.heat.iter().find(|h| h.place == place)
    }
}

pub struct Reader {
    controller: Controller,
    heat: Vec<(Place, Key)>,
    fans: Vec<[Key; 3]>,
    total: Option<Key>,
    charger: Option<Key>,
}

/// Sensors that are off or broken say 0, or something absurd.
fn is_plausible(celsius: f64) -> bool {
    (5.0..130.0).contains(&celsius)
}

impl Reader {
    /// Looks at every name once, which takes a moment.
    pub fn new() -> Option<Reader> {
        let controller = Controller::open()?;
        let mut heat: Vec<(Place, Key)> = controller
            .names()
            .into_iter()
            .filter_map(|name| Some((Place::of(name)?, controller.key(name)?)))
            .filter(|(_, key)| key.kind == *b"flt ")
            .filter(|(_, key)| controller.read(*key).is_some_and(is_plausible))
            .collect();
        heat.sort_by_key(|(place, _)| *place);
        let count = controller.key(*b"FNum").and_then(|k| controller.read(k)).unwrap_or(0.0) as u8;
        let fans = (0..count.min(9))
            .filter_map(|i| {
                let key = |end: [u8; 2]| controller.key([b'F', b'0' + i, end[0], end[1]]);
                Some([key(*b"Ac")?, key(*b"Mn")?, key(*b"Mx")?])
            })
            .collect();
        let (total, charger) = (controller.key(*b"PSTR"), controller.key(*b"PDTR"));
        Some(Reader { controller, heat, fans, total, charger })
    }

    pub fn read(&self) -> Sensors {
        let mut heat: Vec<Heat> = Vec::new();
        for (place, key) in &self.heat {
            let Some(celsius) = self.controller.read(*key).filter(|c| is_plausible(*c)) else {
                continue;
            };
            match heat.last_mut() {
                Some(h) if h.place == *place => {
                    h.mean += (celsius - h.mean) / (h.sensors + 1) as f64;
                    h.hottest = h.hottest.max(celsius);
                    h.sensors += 1;
                }
                _ => heat.push(Heat { place: *place, mean: celsius, hottest: celsius, sensors: 1 }),
            }
        }
        let fans = self
            .fans
            .iter()
            .filter_map(|[rpm, least, most]| {
                let read = |key: &Key| self.controller.read(*key);
                Some(Fan { rpm: read(rpm)?, least: read(least)?, most: read(most)? })
            })
            .collect();
        let watts = |key: Option<Key>| self.controller.read(key?).filter(|w| *w >= 0.0);
        Sensors {
            heat,
            fans,
            total_watts: watts(self.total),
            charger_watts: watts(self.charger).filter(|w| *w > 0.1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_of_the_controller() {
        let mut bytes = [0u8; 32];
        bytes[..4].copy_from_slice(&42.5f32.to_le_bytes());
        assert_eq!(number(*b"flt ", &bytes), Some(42.5));
        assert_eq!(number(*b"ui16", &[1; 32]), Some(257.0));
        assert_eq!(number(*b"ch8*", &bytes), None);
    }

    #[test]
    fn names_tell_the_place() {
        assert_eq!(Place::of(*b"Tp09"), Some(Place::Processor));
        assert_eq!(Place::of(*b"TB0T"), Some(Place::Battery));
        assert_eq!(Place::of(*b"F0Ac"), None);
    }
}
