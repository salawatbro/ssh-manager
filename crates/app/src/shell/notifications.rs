//! macOS notifications (`UNUserNotificationCenter`). They need the app
//! bundle: under `cargo app` there are none.

use std::ptr::NonNull;
use std::sync::Arc;

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_foundation::{NSArray, NSError, NSObject, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent, UNNotification,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSettings, UNNotificationSound, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};
use zish_core::model::TunnelId;

use crate::state::{Alert, AppState, Permission};
use crate::ui::describe::{Notice, back_notice, rule_notice, stopped_notice};

/// Keeps Zish's notifications in one stack.
const THREAD: &str = "tunnels";
/// The notification about more than one tunnel.
const SEVERAL: &str = "several";
const ONE: &str = "tunnel-";
const RULE: &str = "rule-";

/// What a notification is about. A new one takes the place of an old one
/// about the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum About {
    Tunnel(TunnelId),
    /// What its Wi-Fi rule did to a tunnel.
    Rule(TunnelId),
    Several,
}

impl About {
    fn id(self) -> String {
        match self {
            About::Tunnel(id) => format!("{ONE}{id}"),
            About::Rule(id) => format!("{RULE}{id}"),
            About::Several => SEVERAL.into(),
        }
    }

    fn parse(id: &str) -> Option<Self> {
        if id == SEVERAL {
            return Some(About::Several);
        }
        if let Some(id) = id.strip_prefix(RULE) {
            return id.parse().ok().map(About::Rule);
        }
        id.strip_prefix(ONE)?.parse().ok().map(About::Tunnel)
    }
}

struct Ivars {
    on_click: Box<dyn Fn(About) + Send + Sync>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Delegate` does
    // not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[ivars = Ivars]
    struct Delegate;

    // SAFETY: nothing to uphold.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: the signatures are the protocol's. macOS may call these on any
    // thread; the ivars are `Send + Sync`.
    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        /// Zish itself decides what is worth showing while it is in front.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _: &UNUserNotificationCenter,
            _: &UNNotification,
            done: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            done.call((UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::List
                | UNNotificationPresentationOptions::Sound,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn clicked(
            &self,
            _: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            done: &DynBlock<dyn Fn()>,
        ) {
            let id = response.notification().request().identifier().to_string();
            if let Some(about) = About::parse(&id) {
                (self.ivars().on_click)(about);
            }
            done.call(());
        }
    }
);

pub struct Notifications {
    center: Retained<UNUserNotificationCenter>,
    /// The centre holds its delegate weakly.
    _delegate: Retained<Delegate>,
    on_permission: Arc<dyn Fn(Permission) + Send + Sync>,
}

impl Notifications {
    /// `None` without an app bundle. The callbacks run on any thread: they
    /// must only leave a message.
    pub fn new(
        on_click: impl Fn(About) + Send + Sync + 'static,
        on_permission: impl Fn(Permission) + Send + Sync + 'static,
    ) -> Option<Self> {
        if !zish_core::is_bundled() {
            return None;
        }
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let delegate = Delegate::alloc().set_ivars(Ivars {
            on_click: Box::new(on_click),
        });
        // SAFETY: NSObject's `init` takes nothing and returns the object.
        let delegate: Retained<Delegate> = unsafe { msg_send![super(delegate), init] };
        center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        // What the last run said is over.
        center.removeAllDeliveredNotifications();
        let this = Self {
            center,
            _delegate: delegate,
            on_permission: Arc::new(on_permission),
        };
        this.check();
        Some(this)
    }

    /// Asks macOS whether notifications are allowed; `on_permission` gets
    /// the answer.
    pub fn check(&self) {
        let tell = self.on_permission.clone();
        let done = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
            // SAFETY: macOS passes a valid object for the call.
            let status = unsafe { settings.as_ref() }.authorizationStatus();
            tell(match status {
                UNAuthorizationStatus::NotDetermined => Permission::NotAsked,
                UNAuthorizationStatus::Denied => Permission::Denied,
                _ => Permission::Allowed,
            });
        });
        self.center
            .getNotificationSettingsWithCompletionHandler(&done);
    }

    /// Has macOS ask the user, once: later calls only repeat the answer.
    pub fn ask(&self) {
        let tell = self.on_permission.clone();
        let done = RcBlock::new(move |allowed: Bool, _: *mut NSError| {
            tell(if allowed.as_bool() {
                Permission::Allowed
            } else {
                Permission::Denied
            });
        });
        self.center
            .requestAuthorizationWithOptions_completionHandler(
                UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
                &done,
            );
    }

    /// Tells what became of the tunnels. While the user is `looking` at them
    /// there is only something to take back.
    pub fn tell(&self, state: &AppState, alerts: Vec<Alert>, looking: bool) {
        let settings = state.settings();
        let (mut stopped, mut back) = (Vec::new(), Vec::new());
        for alert in alerts {
            match alert {
                Alert::Stopped(id) => stopped.push(id),
                Alert::Rule(id, event) => {
                    if let Some(notice) = rule_notice(state, id, &event).filter(|_| !looking) {
                        self.post(About::Rule(id), &notice, settings.notify_sound);
                    }
                }
                Alert::Back(id) | Alert::Over(id) => {
                    self.withdraw(&[About::Tunnel(id), About::Several]);
                    if matches!(alert, Alert::Back(_)) && settings.notify_back {
                        back.push(id);
                    }
                }
            }
        }
        if looking {
            return;
        }
        for (tunnels, notice) in [
            (&stopped, stopped_notice(state, &stopped)),
            (&back, back_notice(state, &back)),
        ] {
            let about = match tunnels.as_slice() {
                [one] => About::Tunnel(*one),
                _ => About::Several,
            };
            if let Some(notice) = notice {
                self.post(about, &notice, settings.notify_sound);
            }
        }
    }

    fn post(&self, about: About, notice: &Notice, sound: bool) {
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&notice.title));
        content.setBody(&NSString::from_str(&notice.text));
        content.setThreadIdentifier(&NSString::from_str(THREAD));
        if sound {
            content.setSound(Some(&UNNotificationSound::defaultSound()));
        }
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(&about.id()),
            &content,
            None,
        );
        self.center
            .addNotificationRequest_withCompletionHandler(&request, None);
    }

    /// Takes notifications back from Notification Centre.
    fn withdraw(&self, about: &[About]) {
        let ids: Vec<_> = about.iter().map(|a| NSString::from_str(&a.id())).collect();
        self.center
            .removeDeliveredNotificationsWithIdentifiers(&NSArray::from_retained_slice(&ids));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_name_what_they_are_about() {
        for about in [
            About::Several,
            About::Tunnel(TunnelId(7)),
            About::Rule(TunnelId(7)),
        ] {
            assert_eq!(About::parse(&about.id()), Some(about));
        }
        assert_eq!(About::parse("tunnel-x"), None);
    }

    #[test]
    fn a_bare_binary_has_none() {
        assert!(Notifications::new(|_| {}, |_| {}).is_none());
    }
}
