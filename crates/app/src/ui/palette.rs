//! The design's colours, for light and dark. The
//! shared chrome (window, text, borders) comes from gpui-component's theme;
//! these are the colours it has no name for.

use gpui::{App, Window};
use gpui_component::{ActiveTheme as _, Theme, ThemeMode};
use zish_core::model::{Appearance, Color};

use super::describe::Tone;

/// One appearance's colours, as `0xRRGGBB`.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    /// Primary buttons, the selected sidebar row.
    pub accent: u32,
    /// Links, and the chosen kind of a tunnel.
    pub accent_text: u32,
    /// The circle behind a question's icon.
    pub accent_soft: u32,
    /// "On", "✓ Free".
    pub ok_text: u32,
    /// A switch that is on.
    pub ok_fill: u32,
    /// Errors and destructive buttons.
    pub bad_text: u32,
    /// The badge of "Needs Attention".
    pub bad_fill: u32,
    /// The circle behind a warning's icon.
    pub bad_soft: u32,
    /// The key that does not match.
    pub bad_row: u32,
    /// The edge of a dangerous dialog.
    pub bad_border: u32,
    /// Reconnecting.
    pub warn_text: u32,
    /// The circle behind a milder warning's icon.
    pub warn_soft: u32,
    /// The strip that says what saving will do.
    pub note_fill: u32,
    pub note_border: u32,
    pub note_text: u32,
    /// The strip under a form section ("You'll open it at ...").
    pub hint_fill: u32,
    pub hint_text: u32,
    /// The window behind the lists, and sheets.
    pub content: u32,
    /// The panel under the menu-bar item.
    pub panel: u32,
    pub panel_border: u32,
    /// A small confirmation.
    pub alert: u32,
    /// A grouped list's card.
    pub card: u32,
    pub card_border: u32,
    /// The line between rows of a card.
    pub row_line: u32,
    pub sidebar: u32,
    pub sidebar_border: u32,
    pub header: u32,
    pub text: u32,
    /// Paragraphs of a dialog.
    pub body_text: u32,
    pub muted: u32,
    /// The selected row of a list.
    pub selected_row: u32,
    /// The chosen kind of a tunnel.
    pub kind_fill: u32,
    /// A switch that is off.
    pub switch_off: u32,
    pub button: u32,
    pub field: u32,
    pub field_border: u32,
    /// A button that cannot be pressed yet.
    pub disabled: u32,
    pub disabled_text: u32,
    pub search: u32,
    /// A segmented control, and its chosen part.
    pub track: u32,
    pub segment: u32,
    /// An icon to pick.
    pub icon_button: u32,
}

pub const LIGHT: Palette = Palette {
    dark: false,
    accent: 0x006ae6,
    accent_text: 0x005fcc,
    accent_soft: 0xe3efff,
    ok_text: 0x1a7030,
    ok_fill: 0x34c759,
    bad_text: 0xc00012,
    bad_fill: 0xd70015,
    bad_soft: 0xffe5e4,
    bad_row: 0xfff1f0,
    bad_border: 0xe0a3a6,
    warn_text: 0x8f4a00,
    warn_soft: 0xfff0db,
    note_fill: 0xfff7e0,
    note_border: 0xf3dc9a,
    note_text: 0x5c4400,
    hint_fill: 0xf2f7ff,
    hint_text: 0x1d4f91,
    content: 0xf5f5f7,
    panel: 0xf6f6f8,
    panel_border: 0xd1d1d6,
    alert: 0xf0f0f3,
    card: 0xffffff,
    card_border: 0xe5e5ea,
    row_line: 0xececf0,
    sidebar: 0xececef,
    sidebar_border: 0xd8d8dd,
    header: 0xfbfbfd,
    text: 0x1d1d1f,
    body_text: 0x3a3a3c,
    muted: 0x5c5c61,
    selected_row: 0xdbe8fd,
    kind_fill: 0xeef5ff,
    switch_off: 0xd3d3d9,
    button: 0xffffff,
    field: 0xffffff,
    field_border: 0xd1d1d6,
    disabled: 0xe5e5ea,
    disabled_text: 0x606065,
    search: 0xdcdce1,
    track: 0xe3e3e8,
    segment: 0xffffff,
    icon_button: 0xf2f2f7,
};

pub const DARK: Palette = Palette {
    dark: true,
    accent: 0x0a6fe0,
    accent_text: 0x5cadff,
    accent_soft: 0x1b3556,
    ok_text: 0x4be07a,
    ok_fill: 0x30d158,
    bad_text: 0xff8a84,
    bad_fill: 0xd92d2a,
    bad_soft: 0x4a2426,
    bad_row: 0x3b2224,
    bad_border: 0x7a3a3e,
    warn_text: 0xffb340,
    warn_soft: 0x46341a,
    note_fill: 0x3a2f14,
    note_border: 0x5c4a1c,
    note_text: 0xffdf9a,
    hint_fill: 0x1d2a3c,
    hint_text: 0xa9ccff,
    content: 0x1c1c1e,
    panel: 0x242426,
    panel_border: 0x3a3a3c,
    alert: 0x2c2c2f,
    card: 0x2c2c2e,
    card_border: 0x3a3a3c,
    row_line: 0x3a3a3c,
    sidebar: 0x28282a,
    sidebar_border: 0x3a3a3c,
    header: 0x252527,
    text: 0xf5f5f7,
    body_text: 0xd1d1d6,
    muted: 0xb0b0b6,
    selected_row: 0x1c3a5e,
    kind_fill: 0x1b2f4a,
    switch_off: 0x58585c,
    button: 0x3a3a3c,
    field: 0x1f1f21,
    field_border: 0x58585c,
    disabled: 0x3a3a3c,
    disabled_text: 0xa8a8ae,
    search: 0x3a3a3c,
    track: 0x3a3a3c,
    segment: 0x6a6a6f,
    icon_button: 0x3a3a3c,
};

/// A tile's fill, the same in both appearances.
pub fn tile(c: Color) -> u32 {
    match c {
        Color::Blue => 0x007aff,
        Color::Indigo => 0x5856d6,
        Color::Purple => 0xaf52de,
        Color::Pink => 0xff2d55,
        Color::Red => 0xff3b30,
        Color::Orange => 0xff9500,
        Color::Yellow => 0xe0a800,
        Color::Green => 0x34c759,
        Color::Teal => 0x30b0c7,
        Color::Sky => 0x2a9fd8,
        Color::Graphite => 0x8e8e93,
    }
}

/// The palette of the current appearance.
pub fn palette(cx: &App) -> &'static Palette {
    if cx.theme().is_dark() { &DARK } else { &LIGHT }
}

/// A `0xRRGGBB` colour for GPUI.
pub fn hex(c: u32) -> gpui::Hsla {
    gpui::rgb(c).into()
}

/// Sets the appearance (the system's when it is `Auto`) and gives gpui-component's controls the design's colours. Changing the mode
/// reloads its theme, so the colours are set again each time.
pub fn apply_theme(look: Appearance, window: &mut Window, cx: &mut App) {
    match look {
        Appearance::Light => Theme::change(ThemeMode::Light, Some(window), cx),
        Appearance::Dark => Theme::change(ThemeMode::Dark, Some(window), cx),
        Appearance::Auto => Theme::sync_system_appearance(Some(window), cx),
    }
    let p = palette(cx);
    let accent = hex(p.accent);
    Theme::update(cx, |t| {
        t.primary = accent;
        t.primary_hover = accent.opacity(0.9);
        t.primary_active = accent.opacity(0.8);
        // The tick of a checkbox.
        t.primary_foreground = gpui::white();
        // Buttons have tokens of their own.
        t.button_primary = accent;
        t.button_primary_hover = accent.opacity(0.9);
        t.button_primary_active = accent.opacity(0.8);
        t.button_primary_foreground = gpui::white();
        t.ring = accent;
        t.link = hex(p.accent_text);
        t.input = hex(p.field_border);
    });
    window.refresh();
}

impl Palette {
    pub fn tone(&self, tone: Tone) -> u32 {
        match tone {
            Tone::Muted => self.muted,
            Tone::Good => self.ok_text,
            Tone::Warn => self.warn_text,
            Tone::Bad => self.bad_text,
        }
    }
}
