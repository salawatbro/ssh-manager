//! The Location permission, which Zish needs for one thing: without it macOS
//! hides the Wi-Fi network's name. Zish never reads the location itself.

use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_core_location::{
    CLAuthorizationStatus, CLLocation, CLLocationManager, CLLocationManagerDelegate,
};
use objc2_foundation::{NSArray, NSError, NSObject};

use crate::state::Permission;

struct Ivars {
    on_change: Box<dyn Fn(Permission)>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Delegate` does
    // not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct Delegate;

    // SAFETY: nothing to uphold.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: the signatures are the protocol's, and macOS calls them on the
    // thread that made the manager, the main one.
    unsafe impl CLLocationManagerDelegate for Delegate {
        /// Also called once right after the delegate is set.
        #[unsafe(method(locationManagerDidChangeAuthorization:))]
        fn changed(&self, manager: &CLLocationManager) {
            (self.ivars().on_change)(permission(manager));
        }

        // Asking may take a location update (see `ask`): what it finds is
        // not looked at.
        #[unsafe(method(locationManager:didUpdateLocations:))]
        fn found(&self, manager: &CLLocationManager, _: &NSArray<CLLocation>) {
            // SAFETY: a plain call.
            unsafe { manager.stopUpdatingLocation() };
        }

        #[unsafe(method(locationManager:didFailWithError:))]
        fn failed(&self, manager: &CLLocationManager, _: &NSError) {
            // SAFETY: a plain call.
            unsafe { manager.stopUpdatingLocation() };
        }
    }
);

fn permission(manager: &CLLocationManager) -> Permission {
    // SAFETY: a plain call.
    match unsafe { manager.authorizationStatus() } {
        CLAuthorizationStatus::NotDetermined => Permission::NotAsked,
        CLAuthorizationStatus::AuthorizedAlways | CLAuthorizationStatus::AuthorizedWhenInUse => {
            Permission::Allowed
        }
        _ => Permission::Denied,
    }
}

pub struct Location {
    manager: Retained<CLLocationManager>,
    /// The manager holds its delegate weakly.
    _delegate: Retained<Delegate>,
}

impl Location {
    /// `None` without an app bundle, or off the main thread. `on_change`
    /// runs inside the system's event handling: it must only leave a
    /// message. It hears the permission now, and whenever it changes.
    pub fn new(on_change: impl Fn(Permission) + 'static) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        if !zish_core::is_bundled() {
            return None;
        }
        let delegate = Delegate::alloc(mtm).set_ivars(Ivars {
            on_change: Box::new(on_change),
        });
        // SAFETY: NSObject's `init` takes nothing and returns the object.
        let delegate: Retained<Delegate> = unsafe { msg_send![super(delegate), init] };
        // SAFETY: plain calls on the main thread, whose run loop delivers the
        // answers; the delegate lives as long as the manager.
        let manager = unsafe {
            let manager = CLLocationManager::new();
            manager.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            manager
        };
        Some(Self {
            manager,
            _delegate: delegate,
        })
    }

    /// Has macOS ask the user, if it has not yet. On a Mac the question may
    /// come only once a location is wanted, so one is asked for and thrown
    /// away.
    pub fn ask(&self) {
        // SAFETY: plain calls.
        unsafe {
            self.manager.requestWhenInUseAuthorization();
            self.manager.startUpdatingLocation();
        }
    }
}
