//! The main window: sidebar, the route's list, and the selection's details.

use anyhow::Result;
use gpui::prelude::*;
use gpui::{Context, Entity, Subscription, Task, Window, div, px};
use gpui_component::dialog::DialogId;
use gpui_component::input::{InputEvent, InputState};
use gpui_component::notification::Notification;
use gpui_component::{WindowExt as _, h_flex};
use zish_core::model::{ServerId, TunnelId};
use zish_core::ssh::KnownKey;

use super::palette::{apply_theme, hex, palette};
use super::route::Route;
use super::sheets;
use super::testing::TestState;
use crate::state::AppState;

pub struct MainWindow {
    pub(super) state: Entity<AppState>,
    pub(super) route: Route,
    pub(super) tunnel: Option<TunnelId>,
    pub(super) server: Option<ServerId>,
    pub(super) search: Entity<InputState>,
    /// The selected server's known_hosts keys, read once per selection.
    pub(super) host_keys: Option<(ServerId, Vec<KnownKey>)>,
    pub(super) test: Option<(ServerId, TestState)>,
    pub(super) test_task: Option<Task<()>>,
    /// The question on screen, and its dialog.
    asking: Option<(u64, DialogId)>,
    _subscriptions: Vec<Subscription>,
}

impl MainWindow {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        apply_theme(state.read(cx).settings().appearance, window, cx);
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let subscriptions = vec![
            cx.observe_window_appearance(window, |this, window, cx| {
                apply_theme(this.state.read(cx).settings().appearance, window, cx);
            }),
            cx.observe_in(&state, window, |this, _, window, cx| {
                this.show_questions(window, cx);
                if let Some(id) = this.state.update(cx, |s, _| s.reveal.take()) {
                    this.navigate(Route::AllTunnels, cx);
                    this.tunnel = Some(id);
                }
                if let Some(e) = this.state.update(cx, |s, _| s.failure.take()) {
                    window.push_notification(Notification::error(e), cx);
                }
                cx.notify();
            }),
            // Closed, or replaced by the lock.
            cx.on_release(|this, cx| {
                this.state.update(cx, |s, cx| s.stop_inspecting(cx));
            }),
            cx.subscribe(&search, |_, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        let tunnel = state.update(cx, |s, _| {
            let first = || s.data.tunnels.first().map(|t| t.id);
            s.reveal.take().or_else(first)
        });
        // Something may have been asked while no window was open. Dialogs
        // need the finished window.
        cx.defer_in(window, |this, window, cx| this.show_questions(window, cx));
        Self {
            state,
            route: Route::AllTunnels,
            tunnel,
            server: None,
            search,
            host_keys: None,
            test: None,
            test_task: None,
            asking: None,
            _subscriptions: subscriptions,
        }
    }

    /// Keeps the dialog on screen in step with the state's list: closes one
    /// that was settled, opens the next.
    fn show_questions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let questions = &self.state.read(cx).questions;
        let settled = self.asking.take_if(|(id, _)| questions.get(*id).is_none());
        let next = match self.asking {
            Some(_) => None,
            None => questions.first().cloned(),
        };
        if let Some((_, dialog)) = settled {
            window.close_dialog_by_id(dialog, cx);
        }
        if let Some(q) = next {
            let id = q.id;
            self.asking = Some((id, sheets::question(self.state.clone(), q, window, cx)));
        }
    }

    /// Runs an action on the app state; a failure is shown as a notification.
    pub(super) fn act(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut AppState, &mut Context<AppState>) -> Result<()>,
    ) {
        if let Err(e) = self.state.update(cx, f) {
            window.push_notification(Notification::error(e.to_string()), cx);
        }
    }

    pub(super) fn navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        if route != Route::Servers {
            self.stop_inspecting(cx);
        }
        self.route = route;
        cx.notify();
    }

    /// Hangs up on the server being looked at.
    fn stop_inspecting(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| s.stop_inspecting(cx));
    }

    pub(super) fn select_server(&mut self, id: ServerId, cx: &mut Context<Self>) {
        if self.server != Some(id) {
            self.stop_inspecting(cx);
        }
        self.server = Some(id);
        let state = self.state.read(cx);
        self.host_keys = state
            .data
            .server(id)
            .map(|s| (id, state.known_host_keys(s)));
        cx.notify();
    }

    /// The search field's text, lower-cased; empty when nothing is typed.
    pub(super) fn query(&self, cx: &gpui::App) -> String {
        self.search.read(cx).value().trim().to_lowercase()
    }
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let state = self.state.read(cx);
        let first_run = state.data.tunnels.is_empty();
        let main = match self.route {
            Route::Servers => self.render_servers(window, cx).into_any_element(),
            _ if first_run => self.render_first_run(cx).into_any_element(),
            _ => self.render_tunnels(window, cx).into_any_element(),
        };
        let detail = match self.route {
            Route::Servers => self
                .render_server_detail(cx)
                .map(IntoElement::into_any_element),
            _ if first_run => None,
            _ => self
                .render_tunnel_detail(cx)
                .map(IntoElement::into_any_element),
        };
        h_flex()
            .size_full()
            .items_stretch()
            .bg(hex(p.content))
            .text_color(hex(p.text))
            .text_size(px(13.))
            .child(self.render_sidebar(window, cx))
            .child(div().flex_1().min_w_0().flex().flex_col().child(main))
            .children(detail)
    }
}
