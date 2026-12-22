//! What a window shows while Zish is locked. It takes the place of the whole
//! window, so that nothing of it is left behind: no form, no dialog.

use gpui::prelude::*;
use gpui::{Context, Entity, FocusHandle, FontWeight, Subscription, Window, div, px};
use gpui_component::{h_flex, v_flex};
use zish_core::owner::Method;

use super::components::{app_icon, drag_region, glyph, link_button, sub};
use super::icons::Glyph;
use super::palette::{apply_theme, hex, palette};
use crate::state::AppState;

pub struct LockScreen {
    state: Entity<AppState>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl LockScreen {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        apply_theme(state.read(cx).settings().appearance, window, cx);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let subscriptions = vec![
            cx.observe_window_appearance(window, |this, window, cx| {
                apply_theme(this.state.read(cx).settings().appearance, window, cx);
            }),
            cx.observe(&state, |_, _, cx| cx.notify()),
        ];
        Self {
            state,
            focus,
            _subscriptions: subscriptions,
        }
    }

    /// The way of the big button.
    fn first_method(&self, cx: &Context<Self>) -> Method {
        if self.state.read(cx).has_touch_id() {
            Method::TouchId
        } else {
            Method::TouchIdOrPassword
        }
    }

    fn unlock(&mut self, method: Method, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| s.unlock(method, cx));
    }
}

impl Render for LockScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let state = self.state.read(cx);
        let (icon, label) = if state.has_touch_id() {
            (Glyph::Fingerprint, "Unlock with Touch ID")
        } else {
            (Glyph::Lock, "Unlock with Password…")
        };
        let tunnels = if state.settings().lock_keeps_tunnels {
            "Your tunnels keep running."
        } else {
            "Your tunnels are off."
        };
        let first = self.first_method(cx);
        let unlock = h_flex()
            .id("unlock")
            .mt(px(10.))
            .h(px(34.))
            .px(px(16.))
            .gap(px(7.))
            .rounded(px(6.))
            .bg(hex(p.accent))
            .text_color(gpui::white())
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .when(state.is_unlocking(), |d| d.opacity(0.6))
            .child(glyph(icon, 17., gpui::white()))
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| this.unlock(first, cx)));
        // macOS's own question: Zish has no field for the password.
        let password = state.has_touch_id().then(|| {
            link_button(
                p,
                "use-password",
                "Use Password…",
                cx.listener(|this, _, _, cx| this.unlock(Method::TouchIdOrPassword, cx)),
            )
        });
        let error = state
            .lock_error()
            .map(|e| sub(p, e.to_string()).text_color(hex(p.bad_text)));

        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(move |this, ev: &gpui::KeyDownEvent, _, cx| {
                if ev.keystroke.key == "enter" {
                    this.unlock(first, cx);
                }
            }))
            .bg(hex(p.content))
            .text_color(hex(p.text))
            .text_size(px(13.))
            .child(drag_region().flex_none().h(px(38.)).w_full())
            .child(
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .px(px(40.))
                    .pb(px(44.))
                    .text_center()
                    .child(app_icon(64.))
                    .child(
                        div()
                            .pt(px(4.))
                            .text_size(px(20.))
                            .font_weight(FontWeight::BOLD)
                            .child("Zish is locked"),
                    )
                    .child(div().text_color(hex(p.muted)).child(tunnels))
                    .child(unlock)
                    .children(password)
                    .children(error),
            )
    }
}
