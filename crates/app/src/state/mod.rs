//! [`AppState`]: the one entity that owns the tunnel manager. Views read its
//! fields and call its actions; it re-reads the database after each edit and
//! tells its observers (`cx.notify`).

mod alerts;
mod data;
mod history;
mod import;
mod inspected;
mod lock;
mod machine;
mod questions;
mod secrets;
mod sets;
mod settings;
pub mod shortcut;
mod status;
mod traffic;
mod wifi;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use futures::StreamExt as _;
use futures::channel::oneshot;
use gpui::{App, AppContext as _, Context, Entity, Subscription, Task};
use zeroize::Zeroizing;
use zish_core::db::Db;
use zish_core::login_item::LoginItem;
use zish_core::model::{
    Group, GroupId, Server, ServerId, Settings, Tunnel, TunnelEvent, TunnelId, TurnOn,
};
use zish_core::ssh::{ConnectError, HostKeyError, HostKeyInfo, KnownKey};
use zish_core::tunnel::{Env, Event, Manager, Problem, State};
use zish_core::{clock, loopback, ports, ssh_config};

pub use alerts::Alert;
pub use data::Data;
pub use import::{Import, Row as ImportRow};
pub use inspected::Inspected;
pub use machine::{AddressSetup, Machine, OpenAtLogin, Owner};
pub use questions::{Ask, Question, Questions};
pub use secrets::{Keychain, SecretStore};
pub use sets::Target;
pub use status::Statuses;
pub use traffic::{Rate, Traffic};

/// How often live traffic is sampled.
const TICK: Duration = Duration::from_secs(1);
/// How often the day's traffic is written down, in ticks.
const SAVE_USAGE_EVERY: u32 = 30;

/// What macOS lets Zish do: show notifications, or know the location.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Permission {
    /// Not running from an app bundle (`cargo app`).
    #[default]
    Unavailable,
    /// The user was not asked yet.
    NotAsked,
    Allowed,
    Denied,
}

/// What the tunnels carried today, and the part not saved yet.
#[derive(Default)]
struct Today {
    day: i64,
    total: HashMap<TunnelId, u64>,
    unsaved: HashMap<TunnelId, u64>,
    ticks: u32,
}

/// A secret typed in a form, kept for the Keychain.
pub type Secret = Zeroizing<String>;

pub struct AppState {
    manager: Manager,
    pub data: Data,
    pub statuses: Statuses,
    pub traffic: Traffic,
    pub questions: Questions,
    today: Today,
    /// A free port for each tunnel whose own was busy, found once when it
    /// failed (the search opens sockets: never in a render).
    free_ports: HashMap<TunnelId, u16>,
    machine: Machine,
    settings: Settings,
    login_item: LoginItem,
    /// The shortcuts macOS refused, because another app holds the keys.
    shortcuts_taken: Vec<Target>,
    importable: usize,
    watch: alerts::Alerts,
    recorder: history::Recorder,
    /// Each tunnel's last lines of history.
    recent: HashMap<TunnelId, Vec<TunnelEvent>>,
    /// What to tell the user outside the window; the shell takes it.
    pub alerts: Vec<Alert>,
    /// What macOS said about notifications; the shell keeps it.
    pub notifications: Permission,
    /// Whether Zish may know the Wi-Fi network's name.
    location: Permission,
    wifi: wifi::Watch,
    lock: lock::Lock,
    /// The server being looked at.
    pub inspected: Option<Inspected>,
    /// The tunnel to select in the main window, which takes it.
    pub reveal: Option<TunnelId>,
    /// Something went wrong after the action that caused it had returned;
    /// the window takes it and shows it.
    pub failure: Option<String>,
    _events: Task<()>,
    _ticks: Task<()>,
    _quit: Subscription,
    _sleep: [Subscription; 2],
}

/// Hears when the Mac falls asleep, or wakes up.
fn watch_sleep(cx: &mut Context<AppState>, falls_asleep: bool) -> Subscription {
    let state = cx.weak_entity();
    if falls_asleep {
        cx.on_system_sleep(move |cx| {
            let _ = state.update(cx, |s, cx| {
                s.recorder.fell_asleep();
                s.lock_for_sleep(cx);
            });
        })
    } else {
        cx.on_system_wake(move |cx| {
            let _ = state.update(cx, |s, _| s.recorder.woke_up());
        })
    }
}

impl AppState {
    /// The state on the user's own database, known_hosts and Keychain.
    pub fn open(cx: &mut App) -> Result<Entity<Self>> {
        Self::new(Db::open_default()?, Env::system()?, Machine::system()?, cx)
    }

    /// Starts the tunnel manager, and the tunnels marked to start with the
    /// app.
    pub fn new(db: Db, env: Env, machine: Machine, cx: &mut App) -> Result<Entity<Self>> {
        let data = Data::load(&db)?;
        let today = Today {
            day: clock::local(clock::now()).date(),
            total: db
                .usage(clock::local(clock::now()).date())?
                .into_iter()
                .collect(),
            ..Today::default()
        };
        let settings = db.settings()?;
        let login_item = machine.login.status();
        let lock = lock::Lock::new(
            settings.lock,
            machine.owner.has_touch_id(),
            !settings.lock_keeps_tunnels,
        );
        let start_now = !settings.lock || settings.lock_keeps_tunnels;
        let (manager, mut events) = Manager::new(db, env)?;
        // Only the empty state offers it.
        let importable = if data.servers.is_empty() {
            ssh_config::read(&machine.home.ssh_config(), &machine.home)
                .map(|found| Import::new(String::new(), found, &data).picked())
                .unwrap_or(0)
        } else {
            0
        };
        let state = cx.new(|cx: &mut Context<Self>| {
            let events = cx.spawn(async move |this, cx| {
                while let Some(ev) = events.next().await {
                    if this.update(cx, |this, cx| this.apply(ev, cx)).is_err() {
                        break;
                    }
                }
            });
            let ticks = cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(TICK).await;
                    if this.update(cx, |this, cx| this.tick(cx)).is_err() {
                        break;
                    }
                }
            });
            let quit = cx.on_app_quit(|this: &mut Self, _| {
                this.record_quit();
                let _ = this.save_usage();
                async {}
            });
            let sleep = [watch_sleep(cx, true), watch_sleep(cx, false)];
            let mut this = Self {
                manager,
                data,
                statuses: Statuses::default(),
                traffic: Traffic::default(),
                questions: Questions::default(),
                today,
                free_ports: HashMap::new(),
                machine,
                settings,
                login_item,
                shortcuts_taken: Vec::new(),
                importable,
                watch: alerts::Alerts::default(),
                recorder: history::Recorder::default(),
                recent: HashMap::new(),
                alerts: Vec::new(),
                notifications: Permission::default(),
                location: Permission::default(),
                wifi: wifi::Watch::default(),
                lock,
                inspected: None,
                reveal: None,
                failure: None,
                _events: events,
                _ticks: ticks,
                _quit: quit,
                _sleep: sleep,
            };
            this.refresh_history();
            this
        });
        if start_now {
            state.read(cx).manager.auto_start()?;
        }
        Ok(state)
    }

    fn apply(&mut self, ev: Event, cx: &mut Context<Self>) {
        match ev {
            Event::Status(st) => {
                // A deleted tunnel still reports that it stopped.
                let Some(t) = self.data.tunnel(st.tunnel_id) else {
                    return;
                };
                let id = t.id;
                let suggest = self.settings.suggest_port;
                let free = (suggest && st.problem == Some(Problem::PortBusy))
                    .then(|| ports::next_free(&t.bind_addr, t.bind_port))
                    .flatten();
                match free {
                    Some(port) => self.free_ports.insert(id, port),
                    None => self.free_ports.remove(&id),
                };
                // Any state but the error the question came with settles it.
                if st.state != State::Error {
                    self.questions.settle(id);
                }
                self.record(&st);
                self.statuses.0.insert(id, st);
            }
            Event::HostKey { tunnel_id, error } => {
                self.questions.add(Ask::HostKey(error), Some(tunnel_id));
            }
            Event::SignIn { tunnel_id, error } => {
                self.questions.add(Ask::SignIn(error), Some(tunnel_id));
            }
            Event::Code(request) => {
                let tunnel = request.tunnel_id;
                self.questions.add(Ask::Code(request), tunnel);
            }
        }
        cx.notify();
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let mut live = self.manager.statuses();
        live.retain(|st| self.data.tunnel(st.tunnel_id).is_some());
        let carried = self.traffic.sample(Instant::now(), &live);
        self.count_usage(carried);
        self.questions.prune();
        for st in live {
            self.statuses.0.insert(st.tunnel_id, st);
        }
        self.watch_tunnels();
        self.lock_when_away(cx);
        if self.today.ticks.is_multiple_of(wifi::LOOK_EVERY) {
            self.look_at_wifi(cx);
        }
        cx.notify();
    }

    fn watch_tunnels(&mut self) {
        let tunnels = self.data.tunnels.iter().filter_map(|t| {
            let state = self.statuses.get(t.id)?.state;
            Some((t.id, state, self.questions.waits_for_code(t.id)))
        });
        let settings = &self.settings;
        let mut new = self.watch.check(Instant::now(), tunnels);
        new.retain(|a| match a {
            Alert::Stopped(_) => settings.notify_stopped,
            // Nothing to say, but an old notification to take back.
            Alert::Back(_) | Alert::Over(_) | Alert::Rule(..) => true,
        });
        self.alerts.extend(new);
    }

    fn count_usage(&mut self, carried: Vec<(TunnelId, u64)>) {
        let day = clock::local(clock::now()).date();
        if day != self.today.day {
            let _ = self.save_usage();
            self.today = Today {
                day,
                ..Today::default()
            };
            self.refresh_history();
        }
        for (id, bytes) in carried {
            *self.today.total.entry(id).or_default() += bytes;
            *self.today.unsaved.entry(id).or_default() += bytes;
        }
        self.today.ticks += 1;
        if self.today.ticks >= SAVE_USAGE_EVERY {
            self.today.ticks = 0;
            // Only a statistic: a failed write is tried again with the next.
            let _ = self.save_usage();
        }
    }

    fn save_usage(&mut self) -> Result<()> {
        if self.today.unsaved.is_empty() {
            return Ok(());
        }
        let carried: Vec<_> = self.today.unsaved.iter().map(|(k, v)| (*k, *v)).collect();
        self.manager
            .db(|db| db.add_usage(self.today.day, &carried))?;
        self.today.unsaved.clear();
        Ok(())
    }

    /// Bytes a tunnel carried today, both ways.
    pub fn carried_today(&self, id: TunnelId) -> u64 {
        self.today.total.get(&id).copied().unwrap_or(0)
    }

    fn reload(&mut self, cx: &mut Context<Self>) -> Result<()> {
        self.data = self.manager.db(Data::load)?;
        cx.notify();
        Ok(())
    }

    // --- tunnels ----------------------------------------------------------

    pub fn start(&mut self, id: TunnelId) -> Result<()> {
        self.manager.start(id)
    }

    pub fn stop(&mut self, id: TunnelId) {
        self.manager.stop(id);
    }

    pub fn stop_all(&mut self) {
        self.manager.stop_all();
    }

    /// Whether a tunnel waits for the user: it failed, or its server asks
    /// for a code.
    pub fn needs_attention(&self, id: TunnelId) -> bool {
        self.statuses.needs_attention(id) || self.questions.waits_for_code(id)
    }

    /// Brings back the question a tunnel stopped on, by starting it again,
    /// unless it is still open.
    pub fn ask_again(&mut self, id: TunnelId) -> Result<()> {
        if self.questions.asked_by(id) {
            return Ok(());
        }
        self.start(id)
    }

    /// Asks again whether something answers where a running tunnel goes.
    pub fn check_far_end(&mut self, id: TunnelId) {
        self.manager.check_far_end(id);
    }

    /// Turns a tunnel on, or off if it is on (or on its way).
    pub fn toggle(&mut self, id: TunnelId) -> Result<()> {
        if self.statuses.is_on(id) {
            self.stop(id);
            Ok(())
        } else {
            self.start(id)
        }
    }

    /// Saves a tunnel (new when its id is `NEW`) and returns its id. A
    /// running tunnel restarts only if where it goes changed: a new name or
    /// a flipped switch must not drop its connections.
    pub fn save_tunnel(&mut self, t: &Tunnel, cx: &mut Context<Self>) -> Result<TunnelId> {
        let id = if t.id.is_new() {
            self.manager.db(|db| db.create_tunnel(t))?
        } else {
            let moved = self.data.tunnel(t.id).is_none_or(|old| !old.same_route(t));
            self.manager.db(|db| db.update_tunnel(t))?;
            if moved && self.manager.is_running(t.id) {
                self.manager.start(t.id)?;
            }
            t.id
        };
        let old = self.data.tunnel(id).map(|t| t.turn_on.clone());
        self.reload(cx)?;
        if let TurnOn::ByWifi(rule) = &t.turn_on
            && old.as_ref() != Some(&t.turn_on)
        {
            self.follow_new_rule(id, rule)?;
        }
        Ok(id)
    }

    pub fn delete_tunnel(&mut self, id: TunnelId, cx: &mut Context<Self>) -> Result<()> {
        self.manager.stop(id);
        self.manager.db(|db| db.delete_tunnel(id))?;
        self.statuses.0.remove(&id);
        self.traffic.forget(id);
        self.free_ports.remove(&id);
        self.questions.settle(id);
        self.reload(cx)
    }

    /// Adds a tunnel's own address to this Mac (macOS asks for the user's
    /// password), then turns the tunnel on if `start` is set.
    pub fn set_up_address(&mut self, id: TunnelId, start: bool, cx: &mut Context<Self>) {
        let Some(addr) = self
            .data
            .tunnel(id)
            .and_then(|t| loopback::parse(&t.bind_addr))
        else {
            return;
        };
        let set_up = self.machine.set_up_address.clone();
        // It waits for the user: off the main thread.
        let asked = cx.background_executor().spawn(async move { set_up(addr) });
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |this, cx| {
                let done = match answer {
                    Ok(true) if start => this.start(id),
                    // The user cancelled: the tunnel still offers "Set Up…".
                    Ok(_) => Ok(()),
                    Err(e) => Err(e),
                };
                this.failure = done.err().map(|e| e.to_string());
                cx.notify();
            });
        })
        .detach();
    }

    /// Moves a tunnel whose port was busy to `port`, and turns it on.
    pub fn use_port(&mut self, id: TunnelId, port: u16, cx: &mut Context<Self>) -> Result<()> {
        let mut t = self
            .data
            .tunnel(id)
            .cloned()
            .context("This tunnel no longer exists.")?;
        t.bind_port = port;
        self.save_tunnel(&t, cx)?;
        self.start(id)
    }

    /// The free port to offer a tunnel whose own is busy ("Use 8081").
    pub fn suggested_port(&self, id: TunnelId) -> Option<u16> {
        self.free_ports
            .get(&id)
            .copied()
            .filter(|_| self.settings.suggest_port)
    }

    // --- questions --------------------------------------------------------

    /// Takes a question off the list and starts the tunnels that asked it.
    fn settle_and_start(&mut self, question: u64, cx: &mut Context<Self>) -> Result<()> {
        cx.notify();
        let Some(q) = self.questions.take(question) else {
            return Ok(());
        };
        q.tunnels.into_iter().try_for_each(|t| self.start(t))
    }

    /// Starts the tunnels of a question once more (a new code is asked for).
    pub fn start_again(&mut self, question: u64, cx: &mut Context<Self>) -> Result<()> {
        self.settle_and_start(question, cx)
    }

    /// A connection test met a host key the user has to decide on.
    pub fn ask_about_key(&mut self, error: HostKeyError, cx: &mut Context<Self>) {
        self.questions.add(Ask::HostKey(error), None);
        cx.notify();
    }

    /// The user approved a new host key: records it and goes on.
    pub fn trust(
        &mut self,
        question: u64,
        info: &HostKeyInfo,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.manager.trust_host_key(info)?;
        self.settle_and_start(question, cx)
    }

    /// The user confirmed that a changed host key is right: it replaces the
    /// saved one.
    pub fn replace_key(
        &mut self,
        question: u64,
        info: &HostKeyInfo,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.manager.replace_host_key(info)?;
        self.settle_and_start(question, cx)
    }

    /// Tries a server's password again: stored in the Keychain when `save`
    /// is set, else used until the app quits.
    pub fn sign_in(
        &mut self,
        question: u64,
        server: ServerId,
        password: Secret,
        save: bool,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if save {
            secrets::save_password(&*self.machine.secrets, server, &password)?;
            self.manager.set_session_password(server, None);
        } else {
            self.manager.set_session_password(server, Some(password));
        }
        self.settle_and_start(question, cx)
    }

    /// Hands a one-time code to the login that waits for it.
    pub fn answer_code(&mut self, question: u64, code: Secret, cx: &mut Context<Self>) {
        if let Some(Question {
            ask: Ask::Code(request),
            ..
        }) = self.questions.take(question)
        {
            request.answer(code);
        }
        cx.notify();
    }

    /// The user closed a question without an answer. A login waiting for a
    /// code is given up and its tunnel turned off.
    pub fn dismiss(&mut self, question: u64, cx: &mut Context<Self>) {
        if let Some(Question {
            ask: Ask::Code(request),
            tunnels,
            ..
        }) = self.questions.take(question)
        {
            tunnels.into_iter().for_each(|t| self.stop(t));
            request.decline();
        }
        cx.notify();
    }

    // --- servers ----------------------------------------------------------

    /// Saves a server (new when its id is `NEW`) and its secret, if one was
    /// typed: the password, or the key's passphrase. Returns its id.
    pub fn save_server(
        &mut self,
        s: &Server,
        secret: Option<Secret>,
        cx: &mut Context<Self>,
    ) -> Result<ServerId> {
        s.validate()?;
        let new = s.id.is_new();
        let relogin =
            secret.is_some() || self.data.server(s.id).is_none_or(|old| !old.same_login(s));
        let id = if new {
            self.manager.db(|db| db.create_server(s))?
        } else {
            self.manager.db(|db| db.update_server(s))?;
            s.id
        };
        let typed = secret.as_deref().map(String::as_str);
        if let Err(e) = secrets::save(&*self.machine.secrets, id, s.auth_type, typed) {
            // A new server without its secret would only fail to log in.
            if new {
                let _ = self.manager.db(|db| db.delete_server(id));
            }
            self.reload(cx)?;
            return Err(e);
        }
        if secret.is_some() {
            self.manager.set_session_password(id, None);
        }
        self.reload(cx)?;
        if relogin {
            self.stop_inspecting(cx);
            for t in self.running_through(id) {
                self.manager.start(t)?;
            }
        }
        Ok(id)
    }

    /// The tunnels that are on and connect to a server or through it:
    /// changing its login restarts them.
    pub fn running_through(&self, id: ServerId) -> Vec<TunnelId> {
        let mut on = self.data.tunnels_through(id);
        on.retain(|t| self.statuses.is_on(*t));
        on
    }

    /// Deletes a server, its tunnels and its Keychain items.
    pub fn delete_server(&mut self, id: ServerId, cx: &mut Context<Self>) -> Result<()> {
        let tunnels: Vec<TunnelId> = self.data.tunnels_of(id).map(|t| t.id).collect();
        // Delete first: a jump host in use is refused, and then its tunnels
        // must stay on.
        self.manager.db(|db| db.delete_server(id))?;
        for t in &tunnels {
            self.manager.stop(*t);
        }
        self.stop_inspecting(cx);
        let forgotten = secrets::forget(&*self.machine.secrets, id);
        for t in tunnels {
            self.statuses.0.remove(&t);
            self.traffic.forget(t);
            self.free_ports.remove(&t);
            self.questions.settle(t);
        }
        self.reload(cx)?;
        forgotten
    }

    /// Logs in to a server and hangs up ("Test Connection").
    pub fn test_server(
        &self,
        s: Server,
        entered: Option<Secret>,
    ) -> oneshot::Receiver<Result<Duration, ConnectError>> {
        self.manager.test_server(s, entered)
    }

    pub fn known_host_keys(&self, s: &Server) -> Vec<KnownKey> {
        self.manager.known_host_keys(s)
    }

    pub fn agent_key_count(&self) -> oneshot::Receiver<Result<usize>> {
        self.manager.agent_key_count()
    }

    // --- groups -----------------------------------------------------------

    pub fn create_group(&mut self, name: &str, cx: &mut Context<Self>) -> Result<GroupId> {
        let g = Group {
            id: GroupId::NEW,
            name: name.trim().to_string(),
        };
        let id = self.manager.db(|db| db.create_group(&g))?;
        self.reload(cx)?;
        Ok(id)
    }

    pub fn rename_group(&mut self, id: GroupId, name: &str, cx: &mut Context<Self>) -> Result<()> {
        let g = Group {
            id,
            name: name.trim().to_string(),
        };
        self.manager.db(|db| db.update_group(&g))?;
        self.reload(cx)
    }

    pub fn delete_group(&mut self, id: GroupId, cx: &mut Context<Self>) -> Result<()> {
        self.manager.db(|db| db.delete_group(id))?;
        self.reload(cx)
    }
}
