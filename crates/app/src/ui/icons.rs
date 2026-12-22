//! The design's icons, as SVG path data on a 24×24 grid, drawn with a round
//! stroke. Served to GPUI by [`crate::assets`] under `zish/<name>.svg`;
//! GPUI paints an SVG as a mask, so the colour comes from `text_color`.

use zish_core::model::Icon;

/// An icon of the interface itself (not a tunnel's or a server's tile).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Search,
    List,
    Warning,
    Servers,
    Folder,
    Plus,
    Pencil,
    ChevronDown,
    Lock,
    Check,
    OpenService,
    ShareMac,
    WebProxy,
    Key,
    Shield,
    Info,
    Close,
    Gear,
    Tunnel,
    Bell,
    Wifi,
    Fingerprint,
    /// Turns a set on. Filled, like `Stop`.
    Play,
    Stop,
}

impl Glyph {
    pub const ALL: &'static [Glyph] = &[
        Glyph::Search,
        Glyph::List,
        Glyph::Warning,
        Glyph::Servers,
        Glyph::Folder,
        Glyph::Plus,
        Glyph::Pencil,
        Glyph::ChevronDown,
        Glyph::Lock,
        Glyph::Check,
        Glyph::OpenService,
        Glyph::ShareMac,
        Glyph::WebProxy,
        Glyph::Key,
        Glyph::Shield,
        Glyph::Info,
        Glyph::Close,
        Glyph::Gear,
        Glyph::Tunnel,
        Glyph::Bell,
        Glyph::Wifi,
        Glyph::Fingerprint,
        Glyph::Play,
        Glyph::Stop,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Glyph::Search => "search",
            Glyph::List => "list",
            Glyph::Warning => "warning",
            Glyph::Servers => "servers",
            Glyph::Folder => "folder",
            Glyph::Plus => "plus",
            Glyph::Pencil => "pencil",
            Glyph::ChevronDown => "chevron-down",
            Glyph::Lock => "lock",
            Glyph::Check => "check",
            Glyph::OpenService => "open-service",
            Glyph::ShareMac => "share-mac",
            Glyph::WebProxy => "web-proxy",
            Glyph::Key => "key",
            Glyph::Shield => "shield",
            Glyph::Info => "info",
            Glyph::Close => "close",
            Glyph::Gear => "gear",
            Glyph::Tunnel => "tunnel",
            Glyph::Bell => "bell",
            Glyph::Wifi => "wifi",
            Glyph::Fingerprint => "fingerprint",
            Glyph::Play => "play",
            Glyph::Stop => "stop",
        }
    }

    /// The asset path to hand to `svg().path(..)`.
    pub fn path(self) -> String {
        format!("zish/{}.svg", self.name())
    }

    fn svg(self) -> String {
        match self {
            Glyph::Play | Glyph::Stop => format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="{}" fill="black"/></svg>"#,
                self.d()
            ),
            _ => stroked(self.d(), 2.0),
        }
    }

    fn d(self) -> &'static str {
        match self {
            Glyph::Search => "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM20 20l-4-4",
            Glyph::List => "M4 6h16M4 12h16M4 18h16",
            Glyph::Warning => "M12 3 2 20h20L12 3zM12 10v4M12 17v.5",
            Glyph::Servers => SERVER,
            Glyph::Folder => {
                "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"
            }
            Glyph::Plus => "M12 5v14M5 12h14",
            Glyph::Pencil => "M4 20h4L19 9l-4-4L4 16z",
            Glyph::ChevronDown => "m6 9 6 6 6-6",
            Glyph::Lock => LOCK,
            Glyph::Check => "M5 12.5 10 17.5 19 7",
            Glyph::OpenService => "M3 12h11M10 8l4 4-4 4M15 4h4a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2h-4",
            Glyph::ShareMac => "M21 12H10M14 8l-4 4 4 4M9 4H5a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h4",
            Glyph::WebProxy => GLOBE,
            Glyph::Key => KEY,
            Glyph::Shield => SHIELD,
            Glyph::Info => "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 8v5M12 16v.5",
            Glyph::Close => "M6 6l12 12M18 6 6 18",
            Glyph::Gear => GEAR,
            Glyph::Fingerprint => FINGERPRINT,
            Glyph::Play => "M3 1.5v7l6-3.5z",
            Glyph::Stop => {
                "M2.5 1.5h5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1h-5a1 1 0 0 1-1-1v-5a1 1 0 0 1 1-1z"
            }
            Glyph::Wifi => {
                "M5 12.5a10 10 0 0 1 14 0M8.5 16a5 5 0 0 1 7 0M2 9a15 15 0 0 1 20 0M12 19.5h.01"
            }
            Glyph::Bell => "M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9M10.3 21a1.9 1.9 0 0 0 3.4 0",
            Glyph::Tunnel => "M4 20v-8a8 8 0 0 1 16 0v8M9 20v-7a3 3 0 0 1 6 0v7",
        }
    }
}

const SERVER: &str = "M5 4h14a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM5 13h14a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2zM7 7.5h.01M7 16.5h.01";
const GEAR: &str = "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z";
const FINGERPRINT: &str = "M12 10a2 2 0 0 0-2 2c0 1.02-.1 2.51-.26 4M14 13.12c0 2.38 0 6.38-1 8.88M17.29 21.02c.12-.6.43-2.3.5-3.02M2 12a10 10 0 0 1 18-6M2 16h.01M21.8 16c.2-2 .131-5.354 0-6M5 19.5C5.5 18 6 15 6 12a6 6 0 0 1 .34-2M8.65 22c.21-.66.45-1.32.57-2M9 6.8a6 6 0 0 1 9 5.2v2";
const KEY: &str = "M8 11a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM11 12 20 3M17 6l3 3M15 8l2 2";
const SHIELD: &str = "M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z";
const LOCK: &str = "M6 11h12v10H6zM8 11V7a4 4 0 0 1 8 0v4";
const GLOBE: &str =
    "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM3 12h18M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18";

/// The asset path of a tile's icon.
pub fn tile_path(icon: Icon) -> String {
    format!("zish/tile-{}.svg", icon.as_str())
}

fn tile_d(icon: Icon) -> &'static str {
    match icon {
        Icon::Database => {
            "M4 5c0-1.7 3.6-3 8-3s8 1.3 8 3-3.6 3-8 3-8-1.3-8-3zM4 5v14c0 1.7 3.6 3 8 3s8-1.3 8-3V5M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3"
        }
        Icon::Layers => "M12 2 2 7l10 5 10-5-10-5zM2 17l10 5 10-5M2 12l10 5 10-5",
        Icon::Globe => GLOBE,
        Icon::Monitor => {
            "M5 4h14a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM8 20h8M12 16v4"
        }
        Icon::Container => "M21 8 12 3 3 8v8l9 5 9-5zM3 8l9 5 9-5M12 13v8",
        Icon::Plug => "M9 2v6M15 2v6M6 8h12v4a6 6 0 0 1-12 0zM12 18v4",
        Icon::Server => SERVER,
        Icon::Lock => LOCK,
        Icon::Terminal => "M4 17l6-5-6-5M12 19h8",
        Icon::Mail => "M3 5h18v14H3zM3 5l9 7 9-7",
        Icon::Chart => "M5 20V11M11 20V5M17 20v-6M3 20h18",
        Icon::Cloud => "M7 18a5 5 0 1 1 1-9.9A6 6 0 0 1 19 10a4 4 0 0 1-1 8z",
        Icon::Home => "M3 11 12 4l9 7M5 10v10h14V10",
        Icon::Key => KEY,
        Icon::Shield => SHIELD,
    }
}

fn stroked(d: &str, width: f32) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round"><path d="{d}"/></svg>"#
    )
}

/// The app's icon (the design's concept A, without its shadow).
const APP_ICON: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="100 100 824 824"><defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#4aa0ff"/><stop offset="1" stop-color="#0a5bd9"/></linearGradient></defs><rect x="100" y="100" width="824" height="824" rx="185" fill="url(#g)"/><g fill="none" stroke="#ffffff" stroke-linecap="round"><path d="M252 760V500A260 260 0 0 1 772 500V760" stroke-width="56"/><path d="M332 760V560A180 180 0 0 1 692 560V760" stroke-width="48" stroke-opacity="0.6"/><path d="M412 760V620A100 100 0 0 1 612 620V760" stroke-width="40" stroke-opacity="0.35"/></g><circle cx="512" cy="690" r="40" fill="#ffd60a"/></svg>"##;
/// Its asset path, for `img(..)`: it has colours of its own.
pub const APP_ICON_PATH: &str = "zish/app-icon.svg";

/// The SVG for an asset path under `zish/`, if it names one of ours.
pub fn svg_for(path: &str) -> Option<String> {
    if path == APP_ICON_PATH {
        return Some(APP_ICON.to_string());
    }
    let name = path.strip_prefix("zish/")?.strip_suffix(".svg")?;
    if let Some(tile) = name.strip_prefix("tile-") {
        return Icon::parse(tile).map(|i| stroked(tile_d(i), 2.0));
    }
    Glyph::ALL
        .iter()
        .find(|g| g.name() == name)
        .map(|g| g.svg())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_has_an_svg() {
        for &i in Icon::ALL {
            assert!(svg_for(&tile_path(i)).is_some(), "{i:?}");
        }
        for &g in Glyph::ALL {
            assert!(svg_for(&g.path()).is_some(), "{g:?}");
        }
        assert!(svg_for(APP_ICON_PATH).is_some());
        assert!(svg_for("zish/nope.svg").is_none());
        assert!(svg_for("icons/search.svg").is_none());
    }
}
