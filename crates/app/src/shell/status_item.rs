//! The item in the menu bar: Zish's glyph, how many tunnels are on, and a
//! red dot when one needs the user. GPUI has no such thing, so this talks to
//! AppKit; all of the app's own `unsafe` is in this file.

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_app_kit::{
    NSBaselineOffsetAttributeName, NSColor, NSFont, NSFontAttributeName,
    NSForegroundColorAttributeName, NSImage, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{
    NSData, NSMutableAttributedString, NSNumber, NSObject, NSRange, NSSize, NSString, ns_string,
};

/// The glyph at 2x. A template: macOS paints it for the menu bar's own
/// appearance.
const GLYPH: &[u8] = include_bytes!("../../../../build/darwin/tray_template.png");
const GLYPH_SIZE: f64 = 18.;

/// What the item says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Badge {
    /// Tunnels that are on.
    pub on: usize,
    /// Something needs the user.
    pub attention: bool,
}

/// Where the item is, in points from the top left of its screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    /// The screen's CoreGraphics display id.
    pub display: u32,
    pub screen_width: f64,
    pub screen_height: f64,
    pub center_x: f64,
    pub bottom: f64,
}

struct Ivars {
    on_click: Box<dyn Fn()>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Target` does
    // not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct Target;

    impl Target {
        #[unsafe(method(clicked:))]
        fn clicked(&self, _sender: Option<&NSObject>) {
            (self.ivars().on_click)();
        }
    }
);

impl Target {
    fn new(mtm: MainThreadMarker, on_click: Box<dyn Fn()>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars { on_click });
        // SAFETY: NSObject's `init` takes nothing and returns the object.
        unsafe { msg_send![super(this), init] }
    }
}

pub struct StatusItem {
    item: Retained<NSStatusItem>,
    /// The button holds its target weakly.
    _target: Retained<Target>,
    shown: Cell<Option<Badge>>,
    mtm: MainThreadMarker,
}

impl StatusItem {
    /// Puts the item in the menu bar; `None` off the main thread.
    /// `on_click` runs inside AppKit's event handling: it must not call back
    /// into GPUI, only leave a message.
    pub fn new(on_click: impl Fn() + 'static) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let target = Target::new(mtm, Box::new(on_click));
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        let button = item.button(mtm)?;
        if let Some(image) = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(GLYPH)) {
            image.setSize(NSSize::new(GLYPH_SIZE, GLYPH_SIZE));
            image.setTemplate(true);
            button.setImage(Some(&image));
        }
        button.setImagePosition(objc2_app_kit::NSCellImagePosition::ImageLeading);
        // SAFETY: `Target` implements `clicked:`, and is kept alive with the
        // item.
        unsafe {
            button.setTarget(Some(&target));
            button.setAction(Some(sel!(clicked:)));
        }
        let this = Self {
            item,
            _target: target,
            shown: Cell::new(None),
            mtm,
        };
        this.show(Badge::default());
        Some(this)
    }

    /// Updates the count and the dot, if they changed.
    pub fn show(&self, badge: Badge) {
        if self.shown.replace(Some(badge)) == Some(badge) {
            return;
        }
        let Some(button) = self.item.button(self.mtm) else {
            return;
        };
        button.setAttributedTitle(&title(badge));
        let label = match badge {
            Badge {
                on,
                attention: true,
            } => format!("Zish, {on} tunnels on, one needs attention"),
            Badge { on, .. } => format!("Zish, {on} tunnels on"),
        };
        button.setToolTip(Some(&NSString::from_str(&label)));
    }

    /// Where to hang the panel; `None` while the item is not on a screen.
    pub fn anchor(&self) -> Option<Anchor> {
        let button = self.item.button(self.mtm)?;
        let window = button.window()?;
        let screen = window.screen()?;
        let (item, all) = (window.frame(), screen.frame());
        let number = screen
            .deviceDescription()
            .objectForKey(ns_string!("NSScreenNumber"))?
            .downcast::<NSNumber>()
            .ok()?;
        Some(Anchor {
            display: number.unsignedIntValue(),
            screen_width: all.size.width,
            screen_height: all.size.height,
            center_x: item.origin.x + item.size.width / 2. - all.origin.x,
            // AppKit measures up from the bottom.
            bottom: all.origin.y + all.size.height - item.origin.y,
        })
    }
}

impl Drop for StatusItem {
    fn drop(&mut self) {
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}

/// " 3" and, when something needs attention, a small red dot after it.
fn title(badge: Badge) -> Retained<NSMutableAttributedString> {
    let count = match badge.on {
        0 => String::new(),
        n => format!(" {n}"),
    };
    let dot = if badge.attention { " ●" } else { "" };
    let text =
        NSMutableAttributedString::from_nsstring(&NSString::from_str(&format!("{count}{dot}")));
    // Ranges count UTF-16 units; both parts are in the basic plane.
    let (count_len, dot_len) = (count.chars().count(), dot.chars().count());
    // SAFETY: each attribute gets the type its name asks for, and both
    // ranges lie inside the text.
    unsafe {
        let weight = objc2_app_kit::NSFontWeightSemibold;
        text.addAttribute_value_range(
            NSFontAttributeName,
            &NSFont::monospacedDigitSystemFontOfSize_weight(12., weight),
            NSRange::new(0, count_len),
        );
        let range = NSRange::new(count_len, dot_len);
        text.addAttribute_value_range(NSFontAttributeName, &NSFont::systemFontOfSize(8.), range);
        text.addAttribute_value_range(
            NSForegroundColorAttributeName,
            &NSColor::systemRedColor(),
            range,
        );
        text.addAttribute_value_range(
            NSBaselineOffsetAttributeName,
            &NSNumber::new_f64(1.5),
            range,
        );
    }
    text
}
