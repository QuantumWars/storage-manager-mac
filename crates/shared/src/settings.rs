//! What the person chose. The window writes it, and the menu bar item follows.

use std::path::Path;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

/// What an item in the menu bar is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Disk,
    Processor,
    Graphics,
    Memory,
    Network,
    DiskActivity,
    Battery,
    Heat,
}

impl Kind {
    pub const ALL: [Kind; 8] = [
        Kind::Disk,
        Kind::Processor,
        Kind::Graphics,
        Kind::Memory,
        Kind::Network,
        Kind::DiskActivity,
        Kind::Battery,
        Kind::Heat,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Disk => "Disk space",
            Kind::Processor => "Processor",
            Kind::Graphics => "Graphics",
            Kind::Memory => "Memory",
            Kind::Network => "Network",
            Kind::DiskActivity => "Disk activity",
            Kind::Battery => "Battery",
            Kind::Heat => "Temperature",
        }
    }

    /// The name of the page in the window that tells more.
    pub fn page(self) -> &'static str {
        match self {
            Kind::Disk => "Overview",
            Kind::Processor | Kind::Graphics => "Processor",
            Kind::Memory => "Memory",
            Kind::Network => "Network",
            Kind::DiskActivity => "Disk activity",
            Kind::Battery => "Battery",
            Kind::Heat => "Sensors",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub kind: Kind,
    /// The number next to the picture.
    pub number: bool,
}

/// Which problems the person wants to hear about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Alerts {
    pub low_disk: bool,
    pub memory: bool,
    pub growth: bool,
    pub heat: bool,
    pub worn_disk: bool,
    pub drain: bool,
    pub battery_low: bool,
    pub battery_80: bool,
}

impl Default for Alerts {
    fn default() -> Alerts {
        Alerts {
            low_disk: true,
            memory: true,
            growth: true,
            heat: true,
            worn_disk: true,
            drain: true,
            // macOS warns about a low battery itself.
            battery_low: false,
            battery_80: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub menu: Vec<Item>,
    /// Between two readings of the menu bar item.
    pub seconds: u64,
    pub alerts: Alerts,
}

impl Settings {
    pub const SECONDS: [u64; 4] = [2, 3, 5, 10];
}

impl Default for Settings {
    fn default() -> Settings {
        let item = |kind, number| Item { kind, number };
        // Narrow enough to fit next to a notch with some items of other apps.
        Settings {
            menu: vec![
                item(Kind::Disk, false),
                item(Kind::Processor, true),
                item(Kind::Memory, true),
                item(Kind::Network, false),
            ],
            // Each step repaints the items, which costs more than the readings.
            seconds: 5,
            alerts: Alerts::default(),
        }
    }
}

impl Settings {
    /// The defaults if there is no file, or if it makes no sense.
    pub fn load(path: &Path) -> Settings {
        let saved = std::fs::read(path).ok();
        let mut settings: Settings =
            saved.and_then(|s| serde_json::from_slice(&s).ok()).unwrap_or_default();
        settings.seconds = settings.seconds.clamp(1, 60);
        settings
    }

    /// Never leaves half a file behind.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let new = path.with_extension("new");
        std::fs::write(&new, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&new, path)
    }
}

/// Changes when the settings do.
pub fn changed_at(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_may_leave_things_out() {
        let some: Settings =
            serde_json::from_str(r#"{"menu": [{"kind": "disk-activity", "number": false}],
                "alerts": {"heat": false}}"#).unwrap();
        assert_eq!(some.menu, [Item { kind: Kind::DiskActivity, number: false }]);
        assert!(!some.alerts.heat && some.alerts.low_disk);
        assert_eq!(some.seconds, 5);
    }

    #[test]
    fn saving_and_loading() {
        let folder = std::env::temp_dir().join(format!("settings-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("settings.json");
        assert_eq!(Settings::load(&path), Settings::default());
        let mut changed = Settings { seconds: 10, menu: Vec::new(), ..Settings::default() };
        changed.alerts.battery_80 = true;
        changed.save(&path).unwrap();
        assert_eq!(Settings::load(&path), changed);
        std::fs::write(&path, "{").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
