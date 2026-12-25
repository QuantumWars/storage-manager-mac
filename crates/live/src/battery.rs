//! The battery, the devices around it, and what keeps the Mac awake.

use std::process::Command;

use objc2_core_foundation::CFDictionary;
use objc2_foundation::{NSProcessInfo, NSProcessInfoThermalState};
use serde_json::Value as Json;

use crate::registry::{Value, map, of_class, own, whole};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Charge {
    OnBattery,
    Charging,
    Full,
    /// Plugged in, but macOS holds the charge to spare the battery.
    Held,
}

#[derive(Clone, Debug)]
pub struct Battery {
    pub percent: u32,
    pub charge: Charge,
    /// Until empty or full. `None` while macOS works it out.
    pub minutes: Option<u32>,
    pub cycles: u32,
    /// Cycles that Apple promises.
    pub cycles_expected: u32,
    /// Milliampere hours now, when full, and when new.
    pub now_mah: u32,
    pub full_mah: u32,
    pub design_mah: u32,
    /// In °C.
    pub celsius: Option<f64>,
    pub volts: f64,
    /// Negative while the battery runs down.
    pub watts: f64,
}

impl Battery {
    /// What is left of the capacity when new. macOS rounds and smooths this, so
    /// its own number can differ by a percent or two.
    pub fn health_percent(&self) -> u32 {
        (100 * self.full_mah + self.design_mah / 2).checked_div(self.design_mah).unwrap_or(0).min(100)
    }
}

/// `None` on a Mac without a battery.
pub fn read() -> Option<Battery> {
    let entry = of_class(c"AppleSmartBattery").into_iter().next()?;
    let get = |key: &str| entry.get(key).and_then(|v| v.whole());
    let yes = |key: &str| entry.get(key).is_some_and(|v| v.yes());
    if !yes("BatteryInstalled") {
        return None;
    }
    let data = entry.map("BatteryData").unwrap_or_default();
    // Some versions of macOS keep these in the battery's own data.
    let either = |key: &str| whole(&data, key).or_else(|| get(key));
    let first = |keys: &[&str]| keys.iter().find_map(|k| either(k)).unwrap_or(0).max(0) as u32;
    let percent = get("CurrentCapacity")?.clamp(0, 100) as u32;
    let charge = match (yes("ExternalConnected"), yes("IsCharging"), yes("FullyCharged")) {
        (false, ..) => Charge::OnBattery,
        (_, true, _) => Charge::Charging,
        (_, _, true) => Charge::Full,
        _ => Charge::Held,
    };
    let volts = get("Voltage").unwrap_or(0) as f64 / 1e3;
    let amps = get("InstantAmperage").or_else(|| get("Amperage")).unwrap_or(0) as f64 / 1e3;
    Some(Battery {
        percent,
        charge,
        minutes: get("TimeRemaining")
            .filter(|m| (1..6000).contains(m))
            .filter(|_| matches!(charge, Charge::OnBattery | Charge::Charging))
            .map(|m| m as u32),
        cycles: either("CycleCount").unwrap_or(0).max(0) as u32,
        cycles_expected: get("DesignCycleCount9C").unwrap_or(1000).max(1) as u32,
        now_mah: first(&["AppleRawCurrentCapacity", "RemainingCapacity"]),
        full_mah: first(&["NominalChargeCapacity", "AppleRawMaxCapacity", "FullChargeCapacity"]),
        design_mah: first(&["DesignCapacity"]),
        celsius: temperature(either("Temperature")),
        volts,
        watts: volts * amps,
    })
}

/// Hundredths of a degree.
fn temperature(raw: Option<i64>) -> Option<f64> {
    raw.map(|t| t as f64 / 100.0).filter(|c| (1.0..90.0).contains(c))
}

/// The capacity in percent that macOS shows in its settings. It takes a moment.
pub fn official_health() -> Option<u32> {
    let out = Command::new("/usr/sbin/system_profiler").arg("SPPowerDataType").output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().find_map(|l| l.trim().strip_prefix("Maximum Capacity:"))?;
    line.trim().trim_end_matches('%').parse().ok()
}

/// How far macOS slows the Mac down against the heat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Thermal {
    #[default]
    Fine,
    Warm,
    Hot,
    Critical,
}

pub fn thermal() -> Thermal {
    match NSProcessInfo::processInfo().thermalState() {
        NSProcessInfoThermalState::Fair => Thermal::Warm,
        NSProcessInfoThermalState::Serious => Thermal::Hot,
        NSProcessInfoThermalState::Critical => Thermal::Critical,
        _ => Thermal::Fine,
    }
}

pub fn low_power_mode() -> bool {
    NSProcessInfo::processInfo().isLowPowerModeEnabled()
}

/// A program that does not let the Mac or its display sleep.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Awake {
    pub pid: i32,
    /// In the words of the program.
    pub reason: String,
    pub display: bool,
}

unsafe extern "C" {
    fn IOPMCopyAssertionsByProcess(made: *mut *const CFDictionary) -> i32;
}

pub fn keeps_awake() -> Vec<Awake> {
    let mut made: *const CFDictionary = std::ptr::null();
    // SAFETY: the call fills in a dictionary that then belongs to us.
    let all = unsafe {
        if IOPMCopyAssertionsByProcess(&raw mut made) != 0 {
            return Vec::new();
        }
        own(made)
    };
    let mut found: Vec<Awake> = all.map(|a| map(&a)).unwrap_or_default().iter()
        .flat_map(|(pid, list)| list.list().iter().filter_map(|a| awake(pid.parse().ok()?, a)))
        .collect();
    found.sort_by(|a, b| (a.pid, &a.reason).cmp(&(b.pid, &b.reason)));
    found.dedup();
    found
}

fn awake(pid: i32, assertion: &Value) -> Option<Awake> {
    let a = assertion.map()?;
    let kind = a.get("AssertionTrueType").or_else(|| a.get("AssertType"))?.text()?;
    let display = matches!(kind, "PreventUserIdleDisplaySleep" | "NoDisplaySleepAssertion");
    let system = matches!(
        kind,
        "PreventUserIdleSystemSleep" | "PreventSystemSleep" | "NoIdleSleepAssertion"
    );
    let on = whole(a, "AssertLevel").is_none_or(|l| l != 0);
    let reason = a.get("AssertName").and_then(Value::text).unwrap_or_default().to_owned();
    ((display || system) && on).then_some(Awake { pid, reason, display })
}

/// A Bluetooth device that is connected now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    /// Such as "Headphones".
    pub kind: String,
    /// The part, such as "Left", and its charge in percent.
    pub charge: Vec<(&'static str, u32)>,
}

pub fn devices() -> Vec<Device> {
    let args = ["SPBluetoothDataType", "-json"];
    let Ok(out) = Command::new("/usr/sbin/system_profiler").args(args).output() else {
        return Vec::new();
    };
    serde_json::from_slice(&out.stdout).map_or(Vec::new(), |json| parse_devices(&json))
}

fn parse_devices(json: &Json) -> Vec<Device> {
    const PARTS: [(&str, &str); 4] = [
        ("device_batteryLevelMain", ""),
        ("device_batteryLevelLeft", "Left"),
        ("device_batteryLevelRight", "Right"),
        ("device_batteryLevelCase", "Case"),
    ];
    let groups = json["SPBluetoothDataType"].as_array().into_iter().flatten();
    let connected = groups.flat_map(|g| g["device_connected"].as_array().into_iter().flatten());
    connected
        .flat_map(|d| d.as_object().into_iter().flatten())
        .map(|(name, d)| Device {
            name: name.clone(),
            kind: d["device_minorType"].as_str().unwrap_or("Device").to_owned(),
            charge: PARTS
                .iter()
                .filter_map(|(key, part)| {
                    Some((*part, d[key].as_str()?.trim_end_matches('%').trim().parse().ok()?))
                })
                .collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bluetooth_devices() {
        let json = serde_json::json!({"SPBluetoothDataType": [{
            "device_connected": [
                {"Pods": {"device_minorType": "Headphones", "device_batteryLevelLeft": "80%",
                          "device_batteryLevelCase": "35 %"}},
                {"Mouse": {}}],
            "device_not_connected": [{"Old": {"device_batteryLevelMain": "5%"}}]}]});
        let devices = parse_devices(&json);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].charge, [("Left", 80), ("Case", 35)]);
        assert_eq!((devices[1].kind.as_str(), devices[1].charge.len()), ("Device", 0));
    }

    #[test]
    fn only_what_prevents_sleep() {
        let assertion = |kind: &str, level: i64| {
            Value::Map(
                [
                    ("AssertType".to_owned(), Value::Text(kind.into())),
                    ("AssertName".to_owned(), Value::Text("Playing".into())),
                    ("AssertLevel".to_owned(), Value::Whole(level)),
                ]
                .into(),
            )
        };
        assert!(awake(1, &assertion("PreventUserIdleDisplaySleep", 255)).unwrap().display);
        assert!(!awake(1, &assertion("PreventUserIdleSystemSleep", 255)).unwrap().display);
        assert!(awake(1, &assertion("PreventUserIdleSystemSleep", 0)).is_none());
        assert!(awake(1, &assertion("UserIsActive", 255)).is_none());
    }
}
