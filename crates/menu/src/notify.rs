//! Notifications. macOS allows them only for programs in an app.

use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_foundation::{NSBundle, NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest,
    UNUserNotificationCenter,
};

use crate::alerts::Alert;

fn in_an_app() -> bool {
    NSBundle::mainBundle().bundleIdentifier().is_some()
}

/// Asks the person once. macOS keeps the answer.
pub fn ask() {
    if in_an_app() {
        let answer = RcBlock::new(|_: Bool, _: *mut NSError| {});
        UNUserNotificationCenter::currentNotificationCenter()
            .requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert, &answer);
    }
}

pub fn show(alert: &Alert) {
    if !in_an_app() {
        eprintln!("{}: {}", alert.title, alert.text);
        return;
    }
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(&alert.title));
    content.setBody(&NSString::from_str(&alert.text));
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &NSString::from_str(&alert.id),
        &content,
        None,
    );
    UNUserNotificationCenter::currentNotificationCenter()
        .addNotificationRequest_withCompletionHandler(&request, None);
}
