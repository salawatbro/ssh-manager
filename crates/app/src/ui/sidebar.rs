//! The sidebar: search, the fixed routes, the groups and the sets.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Div, ElementId, Entity, Hsla, SharedString, Stateful, Window, div, px,
};
use gpui_component::input::Input;
use gpui_component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_component::tooltip::Tooltip;
use gpui_component::{Sizable as _, h_flex};
use zish_core::model::{Color, Group, SetId, TunnelSet};

use super::MainWindow;
use super::components::{drag_region, glyph, sub};
use super::describe::set_state;
use super::icons::Glyph;
use super::palette::{Palette, hex, palette, tile as tile_hex};
use super::route::Route;
use super::sheets;
use crate::actions::{LockZish, OpenSettings};
use crate::state::{AppState, Data};

/// The space left at the top for the traffic lights.
const TRAFFIC_LIGHTS: f32 = 38.;

impl MainWindow {
    pub(super) fn render_sidebar(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = palette(cx);
        let state = self.state.read(cx);
        let data = &state.data;
        let attention = data
            .tunnels
            .iter()
            .filter(|t| state.needs_attention(t.id))
            .count();

        let lock = state.settings().lock;

        // Nothing to search, group or worry about before the first server.
        let empty = data.servers.is_empty() && data.tunnels.is_empty();

        let mut items: Vec<AnyElement> = Vec::new();
        items.push(
            self.nav_item(
                p,
                "nav-all",
                Route::AllTunnels,
                (Glyph::List, hex(p.accent_text)),
                "All Tunnels",
                Count::Plain(data.tunnels.len()),
                cx,
            )
            .into_any_element(),
        );
        if !empty {
            items.push(
                self.nav_item(
                    p,
                    "nav-attention",
                    Route::NeedsAttention,
                    (Glyph::Warning, hex(p.bad_text)),
                    "Needs Attention",
                    Count::Badge(attention),
                    cx,
                )
                .into_any_element(),
            );
        }
        items.push(
            self.nav_item(
                p,
                "nav-servers",
                Route::Servers,
                (Glyph::Servers, hex(tile_hex(Color::Indigo))),
                "Servers",
                Count::Plain(data.servers.len()),
                cx,
            )
            .into_any_element(),
        );
        if !empty {
            items.push(heading(p, "Groups"));
            items.extend(data.groups.iter().map(|g| self.group_item(p, g, data, cx)));
            items.push(
                row(p, "nav-new-group", false)
                    .text_color(hex(p.muted))
                    .child(glyph(Glyph::Plus, 15., hex(p.muted)))
                    .child("New Group")
                    .on_click(cx.listener(|this, _, window, cx| {
                        sheets::group_form(this.state.clone(), None, window, cx);
                    }))
                    .into_any_element(),
            );
        }
        // A set is made of tunnels.
        if !data.tunnels.is_empty() || !data.sets.is_empty() {
            items.push(heading(p, "Sets"));
            items.extend(data.sets.iter().map(|s| self.set_item(p, state, s, cx)));
            items.push(
                row(p, "nav-new-set", false)
                    .text_color(hex(p.muted))
                    .child(glyph(Glyph::Plus, 15., hex(p.muted)))
                    .child("New Set")
                    .on_click(cx.listener(|this, _, window, cx| {
                        sheets::set_form(this.state.clone(), None, window, cx);
                    }))
                    .into_any_element(),
            );
        }

        div()
            .flex_none()
            .w(px(232.))
            .h_full()
            .flex()
            .flex_col()
            .bg(hex(p.sidebar))
            .border_r_1()
            .border_color(hex(p.sidebar_border))
            .child(drag_region().h(px(TRAFFIC_LIGHTS)).w_full())
            .when(!empty, |d| {
                d.child(
                    div().px(px(10.)).pb(px(12.)).child(
                        Input::new(&self.search)
                            .small()
                            .prefix(glyph(Glyph::Search, 13., hex(p.muted)))
                            .cleanable(true)
                            .bg(hex(p.search))
                            .border_color(gpui::transparent_black()),
                    ),
                )
            })
            .child(
                div()
                    .id("sidebar-items")
                    .flex_1()
                    .overflow_y_scroll()
                    .px(px(10.))
                    .pb(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .children(items),
            )
            .child(
                h_flex()
                    .px(px(10.))
                    .py(px(10.))
                    .gap(px(4.))
                    .child(
                        row(p, "settings", false)
                            .flex_1()
                            .child(glyph(Glyph::Gear, 15., hex(p.muted)))
                            .child(div().flex_1().child("Settings"))
                            .child(sub(p, "⌘,"))
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(OpenSettings), cx)
                            }),
                    )
                    .when(lock, |d| {
                        d.child(
                            row(p, "lock", false)
                                .w(px(32.))
                                .justify_center()
                                .tooltip(|window, cx| Tooltip::new("Lock Zish").build(window, cx))
                                .child(glyph(Glyph::Lock, 15., hex(p.muted)))
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(LockZish), cx)
                                }),
                        )
                    }),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn nav_item(
        &self,
        p: &'static Palette,
        id: impl Into<ElementId>,
        route: Route,
        (icon, icon_color): (Glyph, Hsla),
        label: impl Into<SharedString>,
        count: Count,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let selected = self.route == route;
        let icon_color = if selected { gpui::white() } else { icon_color };
        row(p, id, selected)
            .child(glyph(icon, 15., icon_color))
            .child(div().flex_1().truncate().child(label.into()))
            .child(count.render(p, selected))
            .on_click(cx.listener(move |this, _, _, cx| this.navigate(route, cx)))
    }

    /// A group; its right-click menu renames or removes it.
    fn group_item(
        &self,
        p: &'static Palette,
        g: &Group,
        data: &Data,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (state, id) = (self.state.clone(), g.id);
        self.nav_item(
            p,
            ElementId::named_usize("nav-group", id.0 as usize),
            Route::Group(id),
            (Glyph::Folder, hex(p.accent_text)),
            g.name.clone(),
            Count::Plain(data.group_size(id)),
            cx,
        )
        .context_menu(move |menu, _, _| {
            let (rename, remove) = (state.clone(), state.clone());
            menu.item(
                PopupMenuItem::new("Rename Group…").on_click(move |_, window, cx| {
                    let group = rename.read(cx).data.group(id).cloned();
                    if group.is_some() {
                        sheets::group_form(rename.clone(), group, window, cx);
                    }
                }),
            )
            .item(
                PopupMenuItem::new("Remove Group…").on_click(move |_, window, cx| {
                    sheets::confirm_remove_group(remove.clone(), id, window, cx);
                }),
            )
        })
        .into_any_element()
    }
}

impl MainWindow {
    /// A set and the button that turns it on or off. A click beside the
    /// button opens it; its right-click menu does too, or removes it.
    fn set_item(
        &self,
        p: &'static Palette,
        state: &AppState,
        s: &TunnelSet,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = s.id;
        let on = state.on_in_set(s) > 0;
        let switch = h_flex()
            .id(ElementId::named_usize("set-switch", id.0 as usize))
            .flex_none()
            .justify_center()
            .size(px(22.))
            .rounded(px(11.))
            .cursor_pointer()
            .map(|d| {
                if on {
                    d.bg(hex(p.accent))
                        .child(glyph(Glyph::Stop, 10., gpui::white()))
                } else {
                    d.bg(hex(p.button))
                        .border_1()
                        .border_color(hex(p.field_border))
                        .child(glyph(Glyph::Play, 10., hex(p.text)))
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                // Not a click on the row.
                cx.stop_propagation();
                this.act(window, cx, |s, _| s.toggle_set(id));
            }));
        let (edit, remove) = (self.state.clone(), self.state.clone());
        row(p, ElementId::named_usize("nav-set", id.0 as usize), false)
            .child(div().flex_1().min_w_0().truncate().child(s.name.clone()))
            .child(sub(p, set_state(state, s)).flex_none())
            .child(switch)
            .on_click(cx.listener(move |this, _, window, cx| {
                open_set(&this.state, id, window, cx);
            }))
            .context_menu(move |menu, _, _| {
                let (edit, remove) = (edit.clone(), remove.clone());
                menu.item(
                    PopupMenuItem::new("Edit Set…")
                        .on_click(move |_, window, cx| open_set(&edit, id, window, cx)),
                )
                .item(
                    PopupMenuItem::new("Remove Set…").on_click(move |_, window, cx| {
                        sheets::confirm_remove_set(remove.clone(), id, false, window, cx);
                    }),
                )
            })
            .into_any_element()
    }
}

fn open_set(state: &Entity<AppState>, id: SetId, window: &mut Window, cx: &mut App) {
    let set = state.read(cx).data.set(id).cloned();
    if set.is_some() {
        sheets::set_form(state.clone(), set, window, cx);
    }
}

enum Count {
    Plain(usize),
    /// Red when above zero (things that need the user).
    Badge(usize),
}

impl Count {
    fn render(self, p: &Palette, selected: bool) -> AnyElement {
        match self {
            Count::Badge(n) if n > 0 => h_flex()
                .justify_center()
                .min_w(px(18.))
                .h(px(18.))
                .px(px(5.))
                .rounded(px(9.))
                .bg(hex(p.bad_fill))
                .text_color(gpui::white())
                .text_size(px(11.))
                .child(n.to_string())
                .into_any_element(),
            Count::Badge(_) => div().into_any_element(),
            Count::Plain(n) => div()
                .text_size(px(12.))
                .text_color(if selected {
                    gpui::white()
                } else {
                    hex(p.muted)
                })
                .child(n.to_string())
                .into_any_element(),
        }
    }
}

fn row(p: &Palette, id: impl Into<ElementId>, selected: bool) -> gpui::Stateful<gpui::Div> {
    h_flex()
        .id(id.into())
        .gap(px(8.))
        .h(px(30.))
        .px(px(8.))
        .rounded(px(6.))
        .cursor_pointer()
        .when(selected, |d| d.bg(hex(p.accent)).text_color(gpui::white()))
        .when(!selected, |d| d.hover(|s| s.bg(hex(p.search).opacity(0.6))))
}

fn heading(p: &Palette, text: &'static str) -> AnyElement {
    div()
        .mt(px(14.))
        .mb(px(4.))
        .mx(px(8.))
        .text_size(px(11.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(hex(p.muted))
        .child(text)
        .into_any_element()
}
