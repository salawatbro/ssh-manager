//! The part of the tunnel form that makes a Wi-Fi rule: on which networks,
//! or on all but which.

use gpui::prelude::*;
use gpui::{AnyElement, Context, ElementId, Entity, Subscription, Window, div, px};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{Sizable as _, h_flex, v_flex};
use zish_core::model::WifiRule;

use super::form::segmented;
use crate::actions::AllowLocation;
use crate::state::{AppState, Permission};
use crate::ui::components::{glyph, link_button, row_fill, sub};
use crate::ui::describe::rule_sentence;
use crate::ui::icons::Glyph;
use crate::ui::palette::{Palette, hex, palette};

pub struct Networks {
    state: Entity<AppState>,
    except: bool,
    /// Every network offered, and whether it is chosen.
    networks: Vec<(String, bool)>,
    /// The field for a name that is not offered.
    adding: Option<(Entity<InputState>, Subscription)>,
    /// A new rule nobody touched yet: it starts with the current network.
    untouched: bool,
    _subscription: Subscription,
}

impl Networks {
    pub fn new(state: Entity<AppState>, rule: Option<&WifiRule>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&state, |this: &mut Self, _, cx| {
            this.offer(cx);
            cx.notify();
        });
        let mut this = Self {
            except: rule.is_some_and(|r| r.except),
            networks: rule.map_or(Vec::new(), |r| {
                r.networks.iter().map(|n| (n.clone(), true)).collect()
            }),
            state,
            adding: None,
            untouched: rule.is_none(),
            _subscription: subscription,
        };
        this.offer(cx);
        this
    }

    /// Adds the networks Zish knows of to the list. The one the Mac is on
    /// may become known only while the form is open.
    fn offer(&mut self, cx: &Context<Self>) {
        let state = self.state.read(cx);
        for name in state.known_networks() {
            if !self.networks.iter().any(|(n, _)| *n == name) {
                self.networks.push((name, false));
            }
        }
        self.networks.sort();
        if let Some(now) = state.network().filter(|_| self.untouched) {
            for (name, on) in &mut self.networks {
                *on = name == now;
            }
        }
    }

    /// The rule as chosen; without a network while none is.
    pub fn rule(&self) -> WifiRule {
        let chosen = self.networks.iter().filter(|(_, on)| *on);
        WifiRule {
            except: self.except,
            networks: chosen.map(|(name, _)| name.clone()).collect(),
        }
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("The network’s name"));
        input.update(cx, |i, cx| i.focus(window, cx));
        let done = cx.subscribe(&input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.added(cx);
            }
        });
        self.adding = Some((input, done));
        cx.notify();
    }

    /// Takes the typed name in, chosen.
    fn added(&mut self, cx: &mut Context<Self>) {
        let Some((input, _)) = self.adding.take() else {
            return;
        };
        // Spaces around a name are nearly always a slip.
        let name = input.read(cx).value().trim().to_string();
        if !name.is_empty() {
            self.networks.retain(|(n, _)| *n != name);
            self.networks.push((name, true));
            self.networks.sort();
            self.untouched = false;
        }
        cx.notify();
    }

    /// Why the rule cannot work yet, and the way out.
    fn trouble(&self, p: &'static Palette, cx: &Context<Self>) -> Option<AnyElement> {
        let (why, way) = match self.state.read(cx).location() {
            Permission::Allowed => return None,
            Permission::NotAsked => (
                "macOS tells Zish the network’s name only if it may use your location.",
                Some("Allow…"),
            ),
            Permission::Denied => (
                "Zish may not see which Wi-Fi this is. Allow it under Location Services.",
                Some("Open Settings…"),
            ),
            Permission::Unavailable => ("Wi-Fi rules work in the Zish app only.", None),
        };
        let row = h_flex()
            .gap(px(8.))
            .py(px(6.))
            .child(sub(p, why).flex_1().min_w_0().text_color(hex(p.warn_text)))
            .children(way.map(|label| {
                link_button(p, "allow-location", label, |_, window, cx| {
                    window.dispatch_action(Box::new(AllowLocation), cx);
                })
                .text_size(px(12.))
            }));
        Some(row.into_any_element())
    }
}

impl Render for Networks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let now = self.state.read(cx).network().map(str::to_string);
        let view = cx.entity();
        let mode = segmented(
            p,
            "wifi-mode",
            &["Only on these", "Except on these"],
            usize::from(self.except),
            move |i, _, cx| {
                view.update(cx, |this, cx| {
                    this.except = i == 1;
                    cx.notify();
                });
            },
        );
        let rows = self.networks.iter().enumerate().map(|(i, (name, on))| {
            h_flex()
                .id(ElementId::named_usize("network", i))
                .h(px(32.))
                .gap(px(10.))
                .cursor_pointer()
                .child(Checkbox::new(ElementId::named_usize("network-pick", i)).checked(*on))
                .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                .when(now.as_ref() == Some(name), |d| {
                    d.child(sub(p, "Connected now").flex_none())
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some((_, on)) = this.networks.get_mut(i) {
                        *on = !*on;
                        this.untouched = false;
                        cx.notify();
                    }
                }))
        });
        let add = match &self.adding {
            Some((input, _)) => h_flex()
                .h(px(32.))
                .child(div().w(px(224.)).child(Input::new(input).small()))
                .into_any_element(),
            None => h_flex()
                .h(px(28.))
                .gap(px(5.))
                .child(glyph(Glyph::Plus, 12., hex(p.accent_text)))
                .child(link_button(
                    p,
                    "add-network",
                    "Add Network…",
                    cx.listener(|this, _, window, cx| this.add(window, cx)),
                ))
                .into_any_element(),
        };
        v_flex()
            .border_t_1()
            .border_color(hex(p.row_line))
            .child(
                v_flex()
                    .px(px(12.))
                    .py(px(10.))
                    .gap(px(2.))
                    .child(mode)
                    .children(self.trouble(p, cx))
                    .children(rows)
                    .child(add),
            )
            .child(
                row_fill(div(), p.hint_fill, false, false)
                    .px(px(12.))
                    .py(px(9.))
                    .text_size(px(12.5))
                    .text_color(hex(p.hint_text))
                    .child(rule_sentence(&self.rule())),
            )
    }
}
