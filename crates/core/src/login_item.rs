//! "Open at login": Zish as a login item of macOS (`SMAppService`). macOS
//! keeps the switch, not our database: the user can flip it in System
//! Settings too, so read [`status`] whenever it is shown.

use anyhow::{Result, anyhow, bail};
use objc2::msg_send;
use objc2_foundation::{NSAppleEventManager, NSBundle};
use objc2_service_management::{SMAppService, SMAppServiceStatus};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginItem {
    On,
    Off,
    /// Asked for, but the user has to allow it in System Settings.
    NeedsApproval,
    /// Not running from an app bundle (`cargo app`), so macOS has nothing to
    /// open.
    Unavailable,
}

pub fn status() -> LoginItem {
    if !is_bundled() {
        return LoginItem::Unavailable;
    }
    // SAFETY: plain calls without arguments; the class exists since macOS
    // 13, the oldest one Zish runs on.
    match unsafe { SMAppService::mainAppService().status() } {
        SMAppServiceStatus::Enabled => LoginItem::On,
        SMAppServiceStatus::RequiresApproval => LoginItem::NeedsApproval,
        // `NotFound` is what an app that never registered may get.
        _ => LoginItem::Off,
    }
}

/// Adds Zish to the login items, or takes it out.
pub fn set(on: bool) -> Result<()> {
    if !is_bundled() {
        bail!("Zish can open at login only as an app in the Applications folder.");
    }
    // SAFETY: as in `status`.
    let done = unsafe {
        let service = SMAppService::mainAppService();
        if on {
            service.registerAndReturnError()
        } else {
            service.unregisterAndReturnError()
        }
    };
    match (done, status()) {
        (Ok(()), _) => Ok(()),
        // Registering reports "not permitted" while the user has yet to
        // allow it; the status says so, and that is not a failure.
        (Err(_), LoginItem::NeedsApproval) if on => Ok(()),
        (Err(e), _) => Err(anyhow!("{}", e.localizedDescription())),
    }
}

/// Opens System Settings where login items are allowed.
pub fn open_system_settings() {
    // SAFETY: as in `status`.
    unsafe { SMAppService::openSystemSettingsLoginItems() }
}

/// Whether macOS opened the app as a login item. Only meaningful while the
/// app finishes launching: it reads the event that opened it.
pub fn opened_at_login() -> bool {
    const OPEN_APPLICATION: u32 = u32::from_be_bytes(*b"oapp");
    const PROPERTY_DATA: u32 = u32::from_be_bytes(*b"prdt");
    const LAUNCHED_AS_LOGIN_ITEM: u32 = u32::from_be_bytes(*b"lgit");
    let Some(event) = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent() else {
        return false;
    };
    // SAFETY: the methods' four-character codes are 32-bit unsigned.
    let id: u32 = unsafe { msg_send![&*event, eventID] };
    // SAFETY: as above; it returns a descriptor or nil.
    let data: Option<objc2::rc::Retained<objc2_foundation::NSAppleEventDescriptor>> =
        unsafe { msg_send![&*event, paramDescriptorForKeyword: PROPERTY_DATA] };
    id == OPEN_APPLICATION && data.is_some_and(|d| d.enumCodeValue() == LAUNCHED_AS_LOGIN_ITEM)
}

fn is_bundled() -> bool {
    NSBundle::mainBundle().bundleIdentifier().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_binary_is_no_login_item() {
        assert_eq!(status(), LoginItem::Unavailable);
        assert!(set(true).is_err());
        assert!(!opened_at_login());
    }
}
