//! Starts the menu bar item at login, if the person wants that. macOS shows the
//! item in System Settings under Login Items.

use eframe::egui::Ui;
use objc2::rc::Retained;
use objc2_foundation::NSString;
use objc2_service_management::{SMAppService, SMAppServiceStatus};

const MENU_ID: &str = "local.storage-manager.menu";

pub struct Login {
    service: Retained<SMAppService>,
    on: bool,
}

impl Login {
    pub fn new() -> Option<Login> {
        shared::paths::menu_app()?;
        // SAFETY: the identifier is a valid string. An unknown one gives a
        // service with the status "not found".
        let service =
            unsafe { SMAppService::loginItemServiceWithIdentifier(&NSString::from_str(MENU_ID)) };
        let on = is_on(&service);
        Some(Login { service, on })
    }

    pub fn checkbox(&mut self, ui: &mut Ui) -> Result<(), String> {
        let mut on = self.on;
        let hint = "Keeps the menu bar item, its alerts and the memory history running";
        if !ui.checkbox(&mut on, "Start at login").on_hover_text(hint).changed() {
            return Ok(());
        }
        // SAFETY: the service is valid for as long as `self` is.
        let done = unsafe {
            if on {
                self.service.registerAndReturnError()
            } else {
                self.service.unregisterAndReturnError()
            }
        };
        self.on = is_on(&self.service);
        done.map_err(|e| format!("macOS did not change the login item: {}", e.localizedDescription()))
    }
}

fn is_on(service: &SMAppService) -> bool {
    // SAFETY: the service is valid.
    unsafe { service.status() == SMAppServiceStatus::Enabled }
}
