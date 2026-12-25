//! Notifications. macOS allows them only for programs in an app.

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{Bool, ProtocolObject};
use objc2::{AnyThread, define_class, msg_send};
use objc2_foundation::{NSBundle, NSError, NSObject, NSObjectProtocol, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest,
    UNNotificationResponse, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};
use shared::paths;

use crate::alerts::{Alert, page_of};

define_class!(
    // SAFETY: NSObject asks nothing of its subclasses, and this one has no Drop.
    #[unsafe(super(NSObject))]
    #[name = "StorageManagerClicks"]
    struct Clicks;

    unsafe impl NSObjectProtocol for Clicks {}

    unsafe impl UNUserNotificationCenterDelegate for Clicks {
        /// A click only opens the page. What to do is decided there.
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn clicked(
            &self,
            _: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            done: &DynBlock<dyn Fn()>,
        ) {
            let id = response.notification().request().identifier().to_string();
            paths::open_main_app_at(page_of(&id));
            done.call(());
        }
    }
);

impl Clicks {
    fn new() -> Retained<Clicks> {
        let this = Clicks::alloc().set_ivars(());
        // SAFETY: the init of NSObject takes nothing.
        unsafe { msg_send![super(this), init] }
    }
}

fn in_an_app() -> bool {
    NSBundle::mainBundle().bundleIdentifier().is_some()
}

/// Asks the person once. macOS keeps the answer.
pub fn ask() {
    if in_an_app() {
        let center = UNUserNotificationCenter::currentNotificationCenter();
        // The center does not keep it, so it stays for as long as this program runs.
        let clicks = Box::leak(Box::new(Clicks::new()));
        center.setDelegate(Some(ProtocolObject::from_ref(&**clicks)));
        let answer = RcBlock::new(|_: Bool, _: *mut NSError| {});
        center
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
