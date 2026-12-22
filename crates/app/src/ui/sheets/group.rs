//! New Group / Rename Group.

use gpui::prelude::*;
use gpui::{App, Context, Entity, Subscription, Window, div, px};
use gpui_component::WindowExt as _;
use gpui_component::input::{Input, InputEvent, InputState};
use zish_core::model::Group;

use super::form::{error_line, footer, sheet, show, title};
use crate::state::AppState;
use crate::ui::components::{button, submit_button};
use crate::ui::palette::palette;

pub struct GroupForm {
    state: Entity<AppState>,
    renaming: Option<Group>,
    name: Entity<InputState>,
    error: Option<String>,
    _subscription: Subscription,
}

pub fn open(state: Entity<AppState>, renaming: Option<Group>, window: &mut Window, cx: &mut App) {
    let form = cx.new(|cx| GroupForm::new(state, renaming, window, cx));
    show(form, 380., |_| {}, window, cx);
}

impl GroupForm {
    fn new(
        state: Entity<AppState>,
        renaming: Option<Group>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let current = renaming.as_ref().map_or("", |g| &g.name).to_string();
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Clients")
                .default_value(current)
        });
        name.update(cx, |n, cx| n.focus(window, cx));
        let subscription = cx.subscribe_in(
            &name,
            window,
            |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.save(window, cx),
                _ => {}
            },
        );
        Self {
            state,
            renaming,
            name,
            error: None,
            _subscription: subscription,
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let renaming = self.renaming.as_ref().map(|g| g.id);
        let result = self.state.update(cx, |s, cx| match renaming {
            Some(id) => s.rename_group(id, &name, cx),
            None => s.create_group(&name, cx).map(|_| ()),
        });
        match result {
            Ok(()) => window.close_dialog(cx),
            Err(e) => {
                self.error = Some(e.to_string());
                cx.notify();
            }
        }
    }
}

impl Render for GroupForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let ready = !self.name.read(cx).value().trim().is_empty();
        let (heading, action) = if self.renaming.is_some() {
            ("Rename Group", "Rename")
        } else {
            ("New Group", "Create Group")
        };
        let mut body = vec![
            div()
                .pt(px(8.))
                .child(Input::new(&self.name))
                .into_any_element(),
        ];
        body.extend(error_line(p, self.error.as_deref()));
        let foot = footer(Vec::new())
            .child(button(p, "cancel", "Cancel", |_, window, cx| {
                window.close_dialog(cx);
            }))
            .child(submit_button(
                p,
                "save",
                action,
                ready,
                cx.listener(|this, _, window, cx| this.save(window, cx)),
            ));
        let note = "Groups keep related tunnels together in the sidebar.";
        sheet(p, title(p, heading, note), body, foot, window)
    }
}
