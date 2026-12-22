//! "Remove …?": small centred questions before something is removed. The
//! blue button is always the one that changes nothing.

use anyhow::Result;
use gpui::prelude::*;
use gpui::{App, Context, Entity, FontWeight, SharedString, Window, div, px};
use gpui_component::notification::Notification;
use gpui_component::{WindowExt as _, h_flex, v_flex};
use zish_core::model::{GroupId, ServerId, SetId, TunnelId};

use super::server::list;
use crate::state::AppState;
use crate::ui::components::{app_icon, danger_button, primary_button};
use crate::ui::palette::{hex, palette};

struct Confirm {
    title: String,
    text: String,
    /// The red button's word and what it does; `None` leaves only "OK".
    action: Option<(&'static str, Box<Act>)>,
    /// Close the sheet the question was asked from, once done.
    from_sheet: bool,
}

type Act = dyn Fn(&mut AppState, &mut Context<AppState>) -> Result<()>;

/// `from_sheet`: asked from the tunnel's own form, which closes with it.
pub fn confirm_remove_tunnel(
    state: Entity<AppState>,
    id: TunnelId,
    from_sheet: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(name) = state.read(cx).data.tunnel(id).map(|t| t.name.clone()) else {
        return;
    };
    let confirm = Confirm {
        title: format!("Remove “{name}”?"),
        text: "It turns off now and is removed from Zish. Nothing changes on the server.".into(),
        action: Some(("Remove", Box::new(move |s, cx| s.delete_tunnel(id, cx)))),
        from_sheet,
    };
    ask(state, confirm, window, cx);
}

pub fn confirm_remove_server(
    state: Entity<AppState>,
    id: ServerId,
    from_sheet: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let data = &state.read(cx).data;
    let Some(server) = data.server(id) else {
        return;
    };
    let name = server.display_name();
    let behind: Vec<_> = data
        .servers
        .iter()
        .filter(|s| s.jump_id == Some(id))
        .map(|s| s.display_name())
        .collect();
    let tunnels: Vec<_> = data.tunnels_of(id).map(|t| t.name.as_str()).collect();
    let confirm = if behind.is_empty() {
        let (text, word) = match tunnels.as_slice() {
            [] => (
                "Its password or passphrase leaves the Keychain too. Nothing changes on the server."
                    .to_string(),
                "Remove",
            ),
            [one] => (
                format!("This also removes its tunnel {one}. Nothing changes on the server."),
                "Remove Both",
            ),
            many => (
                format!(
                    "This also removes its {} tunnels: {}. Nothing changes on the server.",
                    many.len(),
                    list(many)
                ),
                "Remove All",
            ),
        };
        Confirm {
            title: format!("Remove “{name}”?"),
            text,
            action: Some((word, Box::new(move |s, cx| s.delete_server(id, cx)))),
            from_sheet,
        }
    } else {
        let go = if behind.len() == 1 { "goes" } else { "go" };
        Confirm {
            title: format!("“{name}” is still in use"),
            text: format!(
                "{} {go} through it. Change {} first, then remove it.",
                list(&behind),
                if behind.len() == 1 { "it" } else { "them" },
            ),
            action: None,
            from_sheet: false,
        }
    };
    ask(state, confirm, window, cx);
}

pub fn confirm_remove_group(
    state: Entity<AppState>,
    id: GroupId,
    window: &mut Window,
    cx: &mut App,
) {
    let data = &state.read(cx).data;
    let Some(name) = data.group(id).map(|g| g.name.clone()) else {
        return;
    };
    let text = match data.group_size(id) {
        0 => "It has no tunnels.".to_string(),
        1 => "Its tunnel stays in Zish, without a group.".into(),
        n => format!("Its {n} tunnels stay in Zish, without a group."),
    };
    let confirm = Confirm {
        title: format!("Remove the group “{name}”?"),
        text,
        action: Some(("Remove", Box::new(move |s, cx| s.delete_group(id, cx)))),
        from_sheet: false,
    };
    ask(state, confirm, window, cx);
}

pub fn confirm_clear_history(
    state: Entity<AppState>,
    id: TunnelId,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(t) = state.read(cx).data.tunnel(id) else {
        return;
    };
    let confirm = Confirm {
        title: format!("Clear the history of “{}”?", t.name),
        text: "It cannot be brought back. The tunnel stays as it is.".into(),
        action: Some(("Clear", Box::new(move |s, cx| s.clear_history(id, cx)))),
        from_sheet: false,
    };
    ask(state, confirm, window, cx);
}

pub fn confirm_remove_set(
    state: Entity<AppState>,
    id: SetId,
    from_sheet: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(set) = state.read(cx).data.set(id) else {
        return;
    };
    let text = match set.tunnels.len() {
        0 => "It has no tunnels.".to_string(),
        1 => "Its tunnel stays in Zish and keeps its current state.".into(),
        n => format!("Its {n} tunnels stay in Zish and keep their current state."),
    };
    let confirm = Confirm {
        title: format!("Remove the set “{}”?", set.name),
        text,
        action: Some(("Remove", Box::new(move |s, cx| s.delete_set(id, cx)))),
        from_sheet,
    };
    ask(state, confirm, window, cx);
}

fn ask(state: Entity<AppState>, confirm: Confirm, window: &mut Window, cx: &mut App) {
    let confirm = std::rc::Rc::new(confirm);
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = palette(cx);
        let wide = |b: gpui::Stateful<gpui::Div>| b.flex_1();
        let act = confirm.action.as_ref().map(|(word, _)| {
            let (state, confirm) = (state.clone(), confirm.clone());
            wide(danger_button(p, "act", *word, move |_, window, cx| {
                let Some((_, act)) = &confirm.action else {
                    return;
                };
                window.close_dialog(cx);
                match state.update(cx, |s, cx| act(s, cx)) {
                    Ok(()) if confirm.from_sheet => window.close_dialog(cx),
                    Ok(()) => {}
                    Err(e) => {
                        window.push_notification(Notification::error(e.to_string()), cx);
                    }
                }
            }))
        });
        let keep = if act.is_some() { "Cancel" } else { "OK" };
        let title: SharedString = confirm.title.clone().into();
        dialog
            .w(px(340.))
            .p_0()
            .rounded(px(12.))
            .bg(hex(p.alert))
            .close_button(false)
            .child(
                v_flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(20.))
                    .pt(px(22.))
                    .pb(px(18.))
                    .text_center()
                    .text_color(hex(p.text))
                    .child(app_icon(52.))
                    .child(
                        div()
                            .pt(px(6.))
                            .text_size(px(14.))
                            .font_weight(FontWeight::BOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(hex(p.body_text))
                            .child(confirm.text.clone()),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .pt(px(10.))
                            .gap(px(8.))
                            .children(act)
                            .child(wide(primary_button(p, "keep", keep, |_, window, cx| {
                                window.close_dialog(cx);
                            }))),
                    ),
            )
    });
}
