//! The Wi-Fi network this Mac is on.

use objc2_core_wlan::CWWiFiClient;

/// The network's name, or `None` when the Mac is on none. macOS also says
/// `None` unless the user allowed the app to know the Mac's location, so ask
/// only then. Talks to a system service: keep it off the main thread.
pub fn current() -> Option<String> {
    // SAFETY: plain calls without arguments; the client may be used from any
    // thread.
    let name = unsafe { CWWiFiClient::sharedWiFiClient().interface()?.ssid()? };
    Some(name.to_string()).filter(|n| !n.is_empty())
}

#[cfg(test)]
mod tests {
    #[test]
    fn asking_does_no_harm() {
        // What it says depends on the Mac and on its permissions.
        let _ = super::current();
    }
}
