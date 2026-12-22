//! The real window, drawn headless: every screen and sheet is laid out and
//! painted with real fonts and the Metal renderer, without showing anything
//! on the user's screen. Runs on its own database, known_hosts and secret
//! store. Set `ZISH_SHOTS=<folder>` to keep the pictures as PNG files.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use gpui::{
    AppContext as _, Entity, HeadlessAppContext, InputEvent as _, Keystroke, MouseButton,
    MouseDownEvent, MouseUpEvent, WindowHandle, point, px, size,
};
use gpui_component::{Root, WindowExt as _};
use zish_app::actions::{AllowLocation, OpenSettings, OpenZish, Quit};
use zish_app::assets::Assets;
use zish_app::state::{
    AppState, Ask, Inspected, Machine, OpenAtLogin, Owner, Permission, SecretStore, Target,
};
use zish_app::ui::palette::apply_theme;
use zish_app::ui::{LockScreen, MainWindow, Panel, SettingsWindow};
use zish_core::credentials::Credentials;
use zish_core::db::Db;
use zish_core::inspect::Snapshot;
use zish_core::login_item::LoginItem;
use zish_core::model::{
    Appearance, AuthType, Color, EventKind, Group, GroupId, Icon, Server, ServerId, SetId, Tunnel,
    TunnelEvent, TunnelId, TunnelKind, TunnelSet, TurnOn, WifiRule,
};
use zish_core::owner::{Answer, Method};
use zish_core::ssh::{AuthError, AuthReason, HostKeyError, HostKeyInfo, KnownKey};
use zish_core::ssh_config::Home;
use zish_core::tunnel::{CodeRequest, Env, FarEnd, Problem, State, Status};

/// Secrets in memory: no test touches the user's Keychain.
#[derive(Clone, Default)]
struct Memory(Rc<RefCell<BTreeMap<String, String>>>);

impl SecretStore for Memory {
    fn set(&self, account: &str, value: &str) -> anyhow::Result<()> {
        self.0.borrow_mut().insert(account.into(), value.into());
        Ok(())
    }
    fn delete(&self, account: &str) -> anyhow::Result<()> {
        self.0.borrow_mut().remove(account);
        Ok(())
    }
}

/// The login item in memory: no test changes the user's.
#[derive(Clone)]
struct Login(Rc<Cell<LoginItem>>);

impl OpenAtLogin for Login {
    fn status(&self) -> LoginItem {
        self.0.get()
    }
    fn set(&self, on: bool) -> anyhow::Result<()> {
        self.0.set(if on { LoginItem::On } else { LoginItem::Off });
        Ok(())
    }
    fn open_system_settings(&self) {}
}

/// The Mac's owner in memory: macOS asks nobody during a test.
struct FakeOwner {
    answer: Mutex<Answer>,
    away: Mutex<Duration>,
    asked: Mutex<Vec<Method>>,
}

impl Owner for FakeOwner {
    fn has_touch_id(&self) -> bool {
        true
    }
    fn ask(&self, method: Method, _: &str) -> anyhow::Result<Answer> {
        self.asked.lock().unwrap().push(method);
        Ok(*self.answer.lock().unwrap())
    }
    fn away_for(&self) -> Duration {
        *self.away.lock().unwrap()
    }
}

/// Which of the app's windows a test looks at.
#[derive(Clone, Copy, PartialEq)]
enum Shown {
    /// The main window, this high.
    Main(f32),
    Panel,
    Settings,
    Lock,
}

struct Fixture {
    cx: HeadlessAppContext,
    state: Entity<AppState>,
    window: WindowHandle<Root>,
    dir: PathBuf,
    secrets: Memory,
    /// The addresses the user was asked to add to the Mac.
    asked: Arc<Mutex<Vec<Ipv4Addr>>>,
    login: Login,
    owner: Arc<FakeOwner>,
}

impl Fixture {
    fn new(fill: impl FnOnce(&Db)) -> Self {
        Self::open(Shown::Main(1000.), fill)
    }

    fn open(shown: Shown, fill: impl FnOnce(&Db)) -> Self {
        Self::with_config(shown, None, fill)
    }

    /// With a `~/.ssh/config` of its own.
    fn with_config(shown: Shown, config: Option<&str>, fill: impl FnOnce(&Db)) -> Self {
        let secrets = Memory::default();
        let dir = std::env::temp_dir().join(format!("zish-ui-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join(".ssh")).unwrap();
        if let Some(config) = config {
            std::fs::write(dir.join(".ssh/config"), config).unwrap();
        }
        let db = Db::open(&dir.join("zish.db")).unwrap();
        fill(&db);
        let env = Env {
            known_hosts: dir.join("known_hosts"),
            credentials: Arc::new(|_| Ok(Credentials::default())),
        };
        let asked = Arc::new(Mutex::new(Vec::new()));
        let login = Login(Rc::new(Cell::new(LoginItem::Off)));
        let owner = Arc::new(FakeOwner {
            answer: Mutex::new(Answer::Yes),
            away: Mutex::default(),
            asked: Mutex::default(),
        });
        let machine = Machine {
            owner: owner.clone(),
            login: Box::new(login.clone()),
            // Tests say themselves which network was seen.
            wifi: Arc::new(|| None),
            home: Home {
                dir: dir.clone(),
                user: "me".into(),
            },
            secrets: Box::new(secrets.clone()),
            // Notes the address, and says the user cancelled.
            set_up_address: {
                let asked = asked.clone();
                Arc::new(move |addr| {
                    asked.lock().unwrap().push(addr);
                    Ok(false)
                })
            },
        };
        let mut cx = HeadlessAppContext::with_platform(
            Arc::new(gpui_platform_apple::AppleTextSystem::new()),
            Arc::new(Assets),
            gpui_platform::current_headless_renderer,
        );
        cx.allow_parking();
        let state = cx.update(|cx| {
            gpui_component::init(cx);
            AppState::new(db, env, machine, cx).unwrap()
        });
        let size = match shown {
            Shown::Main(height) => size(px(1180.), px(height)),
            Shown::Panel => cx.update(|cx| Panel::size(state.read(cx), px(900.))),
            Shown::Settings => SettingsWindow::SIZE,
            Shown::Lock => size(px(760.), px(520.)),
        };
        let window = cx
            .open_window(size, {
                let state = state.clone();
                move |window, cx| {
                    let view: gpui::AnyView = match shown {
                        Shown::Main(_) => cx.new(|cx| MainWindow::new(state, window, cx)).into(),
                        Shown::Panel => cx.new(|cx| Panel::new(state, px(900.), window, cx)).into(),
                        Shown::Lock => cx.new(|cx| LockScreen::new(state, window, cx)).into(),
                        Shown::Settings => {
                            cx.new(|cx| SettingsWindow::new(state, window, cx)).into()
                        }
                    };
                    cx.new(|cx| Root::new(view, window, cx))
                }
            })
            .unwrap();
        cx.run_until_parked();
        Self {
            cx,
            state,
            window,
            dir,
            secrets,
            asked,
            login,
            owner,
        }
    }

    fn click(&mut self, x: f32, y: f32) {
        let position = point(px(x), px(y));
        let (button, click_count) = (MouseButton::Left, 1);
        let down = MouseDownEvent {
            button,
            position,
            click_count,
            ..Default::default()
        };
        let up = MouseUpEvent {
            button,
            position,
            click_count,
            ..Default::default()
        };
        for ev in [down.to_platform_input(), up.to_platform_input()] {
            let _ = self.cx.update_window(self.window.into(), |_, window, cx| {
                window.dispatch_event(ev, cx);
            });
            self.cx.run_until_parked();
        }
    }

    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            let key = Keystroke {
                key: c.to_string(),
                key_char: Some(c.to_string()),
                ..Default::default()
            };
            let _ = self.cx.update_window(self.window.into(), |_, window, cx| {
                window.dispatch_keystroke(key, cx);
            });
        }
        self.cx.run_until_parked();
    }

    /// Presses keys, written as `alt-cmd-t`.
    fn key(&mut self, keys: &'static str) {
        let key = Keystroke::parse(keys).unwrap();
        let _ = self.cx.update_window(self.window.into(), |_, window, cx| {
            window.dispatch_keystroke(key, cx);
        });
        self.cx.run_until_parked();
    }

    fn dark(&mut self) {
        let _ = self.cx.update_window(self.window.into(), |_, window, cx| {
            apply_theme(Appearance::Dark, window, cx)
        });
    }

    /// Lets the entrance and exit animations finish.
    fn settle(&mut self) {
        for _ in 0..5 {
            std::thread::sleep(Duration::from_millis(100));
            self.cx.advance_clock(Duration::from_millis(100));
            let _ = self
                .cx
                .update_window(self.window.into(), |_, window, _| window.refresh());
            self.cx.run_until_parked();
        }
    }

    fn dialog_open(&mut self) -> bool {
        self.cx
            .update_window(self.window.into(), |_, window, cx| {
                window.has_active_dialog(cx)
            })
            .unwrap()
    }

    fn shot(&mut self, name: &str) {
        self.settle();
        let image = self.cx.capture_screenshot(self.window.into()).unwrap();
        assert!(image.width() > 0);
        if let Some(out) = std::env::var_os("ZISH_SHOTS") {
            image
                .save(PathBuf::from(out).join(format!("{name}.png")))
                .unwrap();
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Lets one test at a time use port 5432 of this Mac. The first tunnel of
/// [`sample`] listens there and the form for a new tunnel tries it, which takes
/// it for a moment: two tests at once would find it busy. Every test that turns
/// that tunnel on or opens that form holds this, from before its fixture (so
/// that the fixture, and its tunnels, are gone first).
fn postgres_port() -> MutexGuard<'static, ()> {
    static PORT: Mutex<()> = Mutex::new(());
    // A failed test poisons it, and says nothing about the port.
    PORT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Two servers (one behind the other), a group, and four tunnels.
fn sample(db: &Db) {
    let server = |name: &str, host: &str, jump_id| Server {
        id: ServerId::NEW,
        name: name.into(),
        host: host.into(),
        // Nothing listens there: no test reaches a real SSH server.
        port: 1,
        user: "deploy".into(),
        auth_type: AuthType::Agent,
        key_path: String::new(),
        jump_id,
        icon: Server::DEFAULT_ICON,
        color: Server::DEFAULT_COLOR,
    };
    let bastion = db
        .create_server(&server("bastion", "127.0.0.1", None))
        .unwrap();
    let prod = db
        .create_server(&server("db-01.prod", "10.0.4.12", Some(bastion)))
        .unwrap();
    let work = db
        .create_group(&Group {
            id: GroupId::NEW,
            name: "Work".into(),
        })
        .unwrap();
    let add = |name: &str, kind, port, group_id, icon, color| {
        let (dest_host, dest_port) = match kind {
            TunnelKind::Socks => (String::new(), 0),
            _ => ("localhost".to_string(), 3000),
        };
        db.create_tunnel(&Tunnel {
            id: TunnelId::NEW,
            server_id: prod,
            name: name.into(),
            kind,
            bind_addr: "127.0.0.1".into(),
            bind_port: port,
            dest_host,
            dest_port,
            turn_on: TurnOn::Manually,
            reconnect: true,
            group_id,
            icon,
            color,
        })
        .unwrap();
    };
    let (l, r, d) = (TunnelKind::Local, TunnelKind::Remote, TunnelKind::Socks);
    add("postgres", l, 5432, Some(work), Icon::Database, Color::Blue);
    add(
        "admin panel",
        l,
        8080,
        Some(work),
        Icon::Monitor,
        Color::Purple,
    );
    add("travel proxy", d, 1080, None, Icon::Globe, Color::Teal);
    add("webhook", r, 9000, None, Icon::Plug, Color::Orange);
}

/// A status of tunnel `id`, as the manager would report it.
fn status(id: i64, state: State, problem: Option<Problem>) -> Status {
    Status {
        tunnel_id: TunnelId(id),
        state,
        detail: String::new(),
        problem,
        retry_at: (state == State::Retrying).then(|| Instant::now() + Duration::from_secs(9)),
        down: 0,
        up: 0,
        connections: 6,
        since: (state == State::Running).then(|| SystemTime::now() - Duration::from_secs(8040)),
        far_end: (state == State::Running).then_some(FarEnd::Answers),
    }
}

impl Fixture {
    fn show_statuses(&mut self, all: Vec<Status>) {
        self.cx.update(|cx| {
            self.state.update(cx, |s, cx| {
                s.statuses
                    .0
                    .extend(all.into_iter().map(|st| (st.tunnel_id, st)));
                cx.notify();
            })
        });
        self.cx.run_until_parked();
    }

    fn read<R>(&mut self, f: impl FnOnce(&AppState) -> R) -> R {
        self.cx.update(|cx| f(self.state.read(cx)))
    }

    /// The Mac has been on this network for a while.
    fn on_wifi(&mut self, network: Option<&str>) {
        self.cx.update(|cx| {
            self.state.update(cx, |s, cx| {
                s.set_location(Permission::Allowed, cx);
                let start = Instant::now();
                for after in [0, 20] {
                    let seen = network.map(str::to_string);
                    s.saw_wifi(start + Duration::from_secs(after), seen, cx);
                }
            })
        });
        self.settle();
    }

    fn ask(&mut self, ask: Ask, tunnel: i64) {
        self.cx.update(|cx| {
            self.state.update(cx, |s, cx| {
                s.questions.add(ask, Some(TunnelId(tunnel)));
                cx.notify();
            })
        });
        self.settle();
    }
}

#[test]
fn first_run() {
    let mut fx = Fixture::new(|_| {});
    fx.shot("first-run");
    fx.dark();
    fx.shot("first-run-dark");
}

#[test]
fn main_window() {
    let mut fx = Fixture::new(sample);
    fx.show_statuses(vec![
        status(1, State::Running, None),
        status(2, State::Error, Some(Problem::PortBusy)),
        status(3, State::Retrying, Some(Problem::Lost)),
        status(4, State::Error, Some(Problem::SignIn)),
    ]);
    fx.shot("main");
    fx.dark();
    fx.shot("main-dark");
}

#[test]
fn the_menu_bar_panel() {
    let mut fx = Fixture::open(Shown::Panel, |_| {});
    fx.shot("panel-empty");

    let mut fx = Fixture::open(Shown::Panel, sample);
    fx.show_statuses(vec![
        status(1, State::Running, None),
        status(3, State::Retrying, Some(Problem::Lost)),
        status(4, State::Error, Some(Problem::SignIn)),
    ]);
    fx.shot("panel");
    fx.dark();
    fx.shot("panel-dark");
    // The tunnel in trouble moved to the top; under it the first switch.
    fx.click(290., 116.);
    fx.settle();
    assert!(!fx.read(|s| s.statuses.is_on(TunnelId(1))), "turned off");
    // "Turn All Off".
    fx.click(80., 290.);
    fx.settle();

    let mut fx = Fixture::open(Shown::Panel, |db| {
        sample(db);
        let t = db.tunnel(TunnelId(1)).unwrap().unwrap();
        for i in 0..30 {
            db.create_tunnel(&Tunnel {
                name: format!("t{i}"),
                ..t.clone()
            })
            .unwrap();
        }
    });
    fx.shot("panel-many");
}

#[test]
fn settings() {
    let mut fx = Fixture::open(Shown::Settings, |_| {});
    fx.shot("settings-general");
    // Dark, at once.
    fx.click(418., 170.);
    fx.shot("settings-general-dark");
    // "Open at login", then "Show in the Dock".
    fx.click(589., 317.);
    fx.click(589., 370.);
    assert_eq!(fx.login.0.get(), LoginItem::On);
    // The shortcut: a letter alone is none, ⌘W does not close the window.
    fx.click(580., 422.);
    fx.shot("settings-shortcut");
    fx.key("t");
    fx.key("shift-cmd-w");
    let s = fx.read(|s| s.settings().clone());
    assert_eq!((s.appearance, s.show_in_dock), (Appearance::Dark, true));
    assert_eq!(s.panel_shortcut, "shift-cmd-w");
    fx.click(580., 422.);
    fx.key("escape");
    assert_eq!(
        fx.read(|s| s.settings().panel_shortcut.clone()),
        "shift-cmd-w"
    );
    fx.click(580., 422.);
    fx.key("backspace");
    assert_eq!(fx.read(|s| s.settings().panel_shortcut.clone()), "");

    let mut fx = Fixture::open(Shown::Settings, |_| {});
    fx.cx.update(|cx| {
        fx.state
            .update(cx, |s, cx| s.set_shortcuts_taken(vec![Target::Panel], cx))
    });
    fx.login.0.set(LoginItem::NeedsApproval);
    fx.cx
        .update(|cx| fx.state.update(cx, AppState::refresh_login_item));
    fx.shot("settings-trouble");
    fx.click(274., 63.);
    fx.shot("settings-tunnels");
    fx.click(589., 167.);
    fx.click(589., 257.);
    fx.click(570., 310.);
    fx.shot("settings-waits");
    let s = fx.read(|s| s.settings().clone());
    assert!(!s.new_tunnels_reconnect && !s.suggest_port);
    fx.click(366., 63.);
    fx.shot("settings-notifications");
    fx.click(589., 166.);
    fx.click(589., 219.);
    fx.click(589., 271.);
    fx.click(589., 361.);
    let s = fx.read(|s| s.settings().clone());
    assert!(!s.notify_stopped && !s.notify_back && s.notify_wifi && s.notify_sound);
    fx.click(458., 63.);
    fx.shot("settings-security");
    // The lock goes on, and off, only for the owner.
    *fx.owner.answer.lock().unwrap() = Answer::No;
    fx.click(589., 166.);
    fx.settle();
    assert!(!fx.read(|s| s.settings().lock));
    *fx.owner.answer.lock().unwrap() = Answer::Yes;
    fx.click(589., 166.);
    fx.shot("settings-lock");
    assert!(fx.read(|s| s.settings().lock && !s.is_locked()));
}

const CONFIG: &str = "\
Host staging
  HostName staging.example.com
  User dev
Host build-01
  HostName 10.0.7.3
  User ci
  ProxyJump gate
Host github.com
  IdentityFile ~/.ssh/github
Host jump
  HostName 127.0.0.1
  User deploy
  Port 1
Host gate
  HostName gate.example.com
  Port 2222
Host aws
  ProxyCommand aws ssm start-session --target %h
";

#[test]
fn servers_are_imported() {
    let mut fx = Fixture::with_config(Shown::Main(1000.), Some(CONFIG), sample);
    fx.click(90., 152.);
    fx.shot("servers-import");
    fx.click(1012., 28.);
    fx.shot("import");
    fx.dark();
    fx.shot("import-dark");
    // Dropping the jump host drops "build-01" with it.
    fx.click(500., 456.);
    fx.shot("import-dropped");
    // Its own box brings both back.
    fx.click(392., 290.);
    fx.click(745., 588.);
    fx.settle();
    assert!(!fx.dialog_open(), "imported and closed");
    let (build, gate) = fx.read(|s| {
        let find = |n: &str| s.data.servers.iter().find(|s| s.name == n).cloned();
        (find("build-01").unwrap(), find("gate").unwrap())
    });
    assert_eq!(build.jump_id, Some(gate.id));
    assert_eq!((gate.port, gate.user.as_str()), (2222, "me"));
    assert_eq!(
        fx.read(|s| s.data.servers.len()),
        5,
        "bastion was there already, GitHub and AWS stayed out"
    );
}

#[test]
fn the_first_servers_are_offered_for_import() {
    let mut fx = Fixture::with_config(Shown::Main(1000.), Some(CONFIG), |_| {});
    assert_eq!(fx.read(AppState::importable), 4);
    fx.shot("first-run-import");

    // Without a configuration the sheet says so and offers another file.
    let mut fx = Fixture::new(sample);
    fx.click(90., 152.);
    fx.click(1012., 28.);
    fx.shot("import-no-file");
}

/// [`sample`] with a set of the first two tunnels, and one of the third
/// that turns the others off.
fn with_sets(db: &Db) {
    sample(db);
    let add = |name: &str, tunnels: &[i64], turns_others_off| {
        db.save_set(&TunnelSet {
            id: SetId::NEW,
            name: name.into(),
            shortcut: String::new(),
            in_menu_bar: true,
            turns_others_off,
            tunnels: tunnels.iter().map(|t| TunnelId(*t)).collect(),
        })
        .unwrap();
    };
    add("Prod debug", &[1, 2, 4], false);
    add("Travel", &[3], true);
}

#[test]
fn a_set_is_made_and_edited() {
    let mut fx = Fixture::new(sample);
    fx.click(90., 317.);
    fx.settle();
    fx.type_text("Debug");
    fx.shot("set-new");
    // The panel's shortcut is refused, another one taken.
    fx.click(746., 274.);
    fx.key("alt-cmd-t");
    fx.click(500., 406.);
    fx.shot("set-shortcut-used");
    fx.click(753., 716.);
    assert!(fx.dialog_open(), "not with that shortcut");
    fx.click(746., 279.);
    fx.key("alt-cmd-1");
    // "webhook", by its box; the others go off.
    fx.click(402., 515.);
    fx.click(500., 637.);
    fx.shot("set-filled");
    fx.click(753., 705.);
    fx.settle();
    assert!(!fx.dialog_open(), "created and closed");
    let set = fx.read(|s| s.data.sets[0].clone());
    assert_eq!(
        set,
        TunnelSet {
            id: SetId(1),
            name: "Debug".into(),
            shortcut: "alt-cmd-1".into(),
            in_menu_bar: true,
            turns_others_off: true,
            tunnels: vec![TunnelId(1), TunnelId(4)],
        }
    );
    assert_eq!(
        fx.read(|s| s.shortcuts().len()),
        2,
        "the panel's and its own"
    );

    // A click on its name opens it.
    fx.click(50., 318.);
    fx.shot("set-edit");
    fx.click(430., 705.);
    fx.shot("remove-set");
    fx.click(513., 307.);
    fx.settle();
    assert!(!fx.dialog_open());
    assert_eq!(
        fx.read(|s| (s.data.sets.len(), s.data.tunnels.len())),
        (0, 4)
    );
}

#[test]
fn sets_turn_tunnels_on_and_off() {
    let _port = postgres_port();
    let mut fx = Fixture::new(with_sets);
    fx.show_statuses(vec![
        status(1, State::Running, None),
        status(4, State::Running, None),
    ]);
    fx.shot("sets");
    let on = |fx: &mut Fixture| fx.read(|s| [1, 2, 3, 4].map(|t| s.statuses.is_on(TunnelId(t))));
    // Any tunnel on: the button turns the set off.
    fx.click(202., 318.);
    fx.settle();
    assert_eq!(on(&mut fx), [false; 4]);
    fx.click(202., 318.);
    fx.settle();
    // (8080, the second one's port, may be in use on this Mac.)
    let now = on(&mut fx);
    assert!(now[0] && !now[2] && now[3], "{now:?}");
    // "Travel" turns the others off.
    fx.click(202., 349.);
    fx.settle();
    assert_eq!(on(&mut fx), [false, false, true, false]);

    let mut fx = Fixture::open(Shown::Panel, with_sets);
    fx.show_statuses(vec![
        status(1, State::Running, None),
        status(4, State::Running, None),
    ]);
    fx.shot("panel-sets");
    fx.dark();
    fx.shot("panel-sets-dark");
    fx.click(80., 80.);
    fx.settle();
    assert!(!fx.read(|s| s.statuses.is_on(TunnelId(1))));
}

#[test]
fn a_clicked_notification_shows_its_tunnel() {
    let mut fx = Fixture::new(sample);
    // Servers are on screen.
    fx.click(90., 152.);
    fx.cx.update(|cx| {
        fx.state.update(cx, |s, cx| {
            s.reveal = Some(TunnelId(3));
            cx.notify();
        })
    });
    fx.shot("revealed");
    assert_eq!(fx.read(|s| s.reveal), None, "the window took it");
}

#[test]
fn a_tunnels_history() {
    let now = zish_core::clock::now();
    let mut fx = Fixture::new(|db| {
        sample(db);
        for (ago, kind, detail) in [
            (4 * 86_400 + 60, EventKind::PortBusy, "5432"),
            (4 * 86_400, EventKind::Connected, ""),
            (86_400 + 7200, EventKind::LostInSleep, ""),
            (86_400 + 3600, EventKind::ReconnectedAfterSleep, ""),
            (86_400, EventKind::TurnedOffBySet, "Prod debug"),
            (60, EventKind::Unreachable, ""),
            (30, EventKind::Connected, ""),
            // Too old to keep.
            (31 * 86_400, EventKind::Quit, ""),
        ] {
            let e = TunnelEvent {
                at: now - ago,
                kind,
                detail: detail.into(),
            };
            db.add_event(TunnelId(1), &e).unwrap();
        }
    });
    assert_eq!(fx.read(|s| s.history(TunnelId(1)).unwrap().len()), 7);
    fx.shot("history-recent");
    fx.click(920., 720.);
    fx.shot("history");
    fx.dark();
    fx.shot("history-dark");
    // "Problems", then everything again.
    fx.click(778., 141.);
    fx.settle();
    fx.click(770., 203.);
    fx.shot("history-problems");
    fx.click(778., 141.);
    fx.settle();
    fx.click(770., 175.);
    fx.settle();
    // "Clear History…" asks first.
    fx.click(408., 601.);
    fx.shot("history-clear");
    assert_eq!(fx.read(|s| s.history(TunnelId(1)).unwrap().len()), 7);
    fx.click(513., 307.);
    fx.shot("history-cleared");
    assert!(fx.read(|s| s.history(TunnelId(1)).unwrap().is_empty()));
    assert!(fx.dialog_open(), "the history stays open");
}

#[test]
fn what_happens_is_written_down() {
    let mut fx = Fixture::new(with_sets);
    let id = TunnelId(4);
    // Its server cannot be reached; its set then turns it off.
    fx.cx.update(|cx| {
        fx.state.update(cx, |s, _| s.start(id)).unwrap();
    });
    fx.settle();
    fx.cx.update(|cx| {
        fx.state.update(cx, |s, _| s.toggle_set(SetId(1))).unwrap();
    });
    fx.settle();
    let kinds: Vec<_> = fx.read(|s| s.recent_events(id).iter().map(|e| e.kind).collect());
    assert_eq!(kinds, [EventKind::TurnedOffBySet, EventKind::Unreachable]);
}

/// Tunnel 4 on "Office" only, tunnel 3 everywhere but on "Home".
fn with_rules(db: &Db) {
    sample(db);
    for (id, except, network) in [(4, false, "Office"), (3, true, "Home")] {
        let mut t = db.tunnel(TunnelId(id)).unwrap().unwrap();
        t.turn_on = TurnOn::ByWifi(WifiRule {
            except,
            networks: vec![network.into()],
        });
        db.update_tunnel(&t).unwrap();
    }
}

#[test]
fn tunnels_follow_the_wifi() {
    let mut fx = Fixture::new(with_rules);
    fx.shot("wifi-unavailable");
    let on = |fx: &mut Fixture| fx.read(|s| [3, 4].map(|t| s.statuses.is_on(TunnelId(t))));
    fx.on_wifi(Some("Home"));
    assert_eq!(on(&mut fx), [false, false]);
    fx.click(500., 348.);
    fx.shot("wifi-waiting");
    fx.on_wifi(Some("Office"));
    assert_eq!(on(&mut fx), [true, true]);
    fx.on_wifi(Some("Cafe"));
    assert_eq!(on(&mut fx), [true, false]);
    // The user's own switch stays while the rule sees no difference.
    fx.cx.update(|cx| {
        fx.state.update(cx, |s, _| s.start(TunnelId(4))).unwrap();
    });
    fx.on_wifi(None);
    assert_eq!(on(&mut fx), [true, true]);
    fx.on_wifi(Some("Home"));
    assert_eq!(on(&mut fx), [false, true]);
    let last = |s: &AppState| s.recent_events(TunnelId(3))[0].clone();
    let last = fx.read(last);
    assert_eq!(
        (last.kind, last.detail.as_str()),
        (EventKind::OffJoined, "Home")
    );
    fx.shot("wifi-followed");
}

#[test]
fn a_wifi_rule_is_made() {
    let _port = postgres_port();
    let mut fx = Fixture::open(Shown::Main(1400.), sample);
    fx.on_wifi(Some("Office"));
    fx.click(780., 28.);
    fx.settle();
    fx.click(764., 831.);
    fx.shot("wifi-form");
    // The current network is chosen; one more, typed, and the other way
    // round.
    fx.click(425., 940.);
    fx.settle();
    fx.type_text("Cafe");
    fx.key("enter");
    fx.click(701., 876.);
    fx.shot("wifi-form-filled");
    fx.click(781., 1137.);
    fx.settle();
    assert!(!fx.dialog_open(), "added and closed");
    let t = fx.read(|s| s.data.tunnels.last().cloned()).unwrap();
    assert_eq!(
        t.turn_on,
        TurnOn::ByWifi(WifiRule {
            except: true,
            networks: vec!["Cafe".into(), "Office".into()],
        })
    );
    assert!(!fx.read(|s| s.statuses.is_on(t.id)), "its rule decides");
    fx.on_wifi(Some("Home"));
    assert!(fx.read(|s| s.statuses.is_on(t.id)));
}

/// The buttons that ask something of the app as a whole reach it.
#[test]
fn buttons_reach_the_shell() {
    let heard = |fx: &mut Fixture| {
        // As on a real screen: an action takes another way without it.
        let _ = fx.cx.update_window(fx.window.into(), |_, window, _| {
            window.activate_window();
        });
        fx.cx.run_until_parked();
        assert!(fx.cx.update(|cx| cx.active_window()).is_some());
        let heard: Rc<RefCell<Vec<&'static str>>> = Rc::default();
        fx.cx.update(|cx| {
            let h = heard.clone();
            cx.on_action(move |_: &OpenSettings, _| h.borrow_mut().push("settings"));
            let h = heard.clone();
            cx.on_action(move |_: &OpenZish, _| h.borrow_mut().push("open"));
            let h = heard.clone();
            cx.on_action(move |_: &Quit, _| h.borrow_mut().push("quit"));
            let h = heard.clone();
            cx.on_action(move |_: &AllowLocation, _| h.borrow_mut().push("location"));
        });
        heard
    };
    let mut fx = Fixture::new(with_rules);
    let main = heard(&mut fx);
    fx.cx.update(|cx| {
        fx.state
            .update(cx, |s, cx| s.set_location(Permission::NotAsked, cx))
    });
    fx.settle();
    fx.click(60., 975.);
    // "Allow…" on the row of "travel proxy".
    fx.shot("wifi-not-asked");
    fx.click(740., 287.);
    assert_eq!(*main.borrow(), ["settings", "location"]);

    let mut fx = Fixture::open(Shown::Panel, |_| {});
    let panel = heard(&mut fx);
    let height = fx
        .cx
        .update(|cx| Panel::size(fx.state.read(cx), px(900.)).height);
    let from_bottom = |y: f32| height.as_f32() - y;
    fx.click(80., from_bottom(26.));
    fx.click(80., from_bottom(54.));
    fx.click(80., from_bottom(121.));
    assert_eq!(*panel.borrow(), ["quit", "settings", "open"]);
}

fn locked(db: &Db) {
    sample(db);
    let mut s = db.settings().unwrap();
    // No test asks macOS for a system-wide shortcut.
    s.panel_shortcut = String::new();
    s.lock = true;
    db.set_settings(&s).unwrap();
}

#[test]
fn the_lock_opens_for_the_owner() {
    let mut fx = Fixture::open(Shown::Lock, locked);
    assert!(fx.read(AppState::is_locked), "it starts closed");
    fx.shot("lock");
    fx.dark();
    fx.shot("lock-dark");
    *fx.owner.answer.lock().unwrap() = Answer::No;
    fx.click(380., 324.);
    fx.settle();
    assert!(fx.read(AppState::is_locked));
    fx.click(380., 364.);
    fx.settle();
    *fx.owner.answer.lock().unwrap() = Answer::Yes;
    fx.key("enter");
    fx.settle();
    assert!(!fx.read(AppState::is_locked));
    assert_eq!(
        *fx.owner.asked.lock().unwrap(),
        [Method::TouchId, Method::TouchIdOrPassword, Method::TouchId]
    );

    let mut fx = Fixture::open(Shown::Panel, locked);
    fx.shot("panel-locked");
    fx.click(280., 34.);
    fx.settle();
    fx.shot("panel-unlocked");
    assert!(!fx.read(AppState::is_locked));
}

#[test]
fn the_lock_closes_by_itself() {
    let _port = postgres_port();
    let mut fx = Fixture::open(Shown::Lock, |db| {
        locked(db);
        let mut s = db.settings().unwrap();
        s.lock_keeps_tunnels = false;
        db.set_settings(&s).unwrap();
        let mut t = db.tunnel(TunnelId(4)).unwrap().unwrap();
        t.turn_on = TurnOn::WithMac;
        db.update_tunnel(&t).unwrap();
    });
    let on = |s: &AppState| s.statuses.is_on(TunnelId(4));
    assert!(!fx.read(on), "it waits for the owner");
    fx.key("enter");
    fx.settle();
    assert!(fx.read(on));
    // Nobody at the Mac: a tick notices.
    *fx.owner.away.lock().unwrap() = Duration::from_secs(14 * 60);
    fx.settle();
    fx.settle();
    assert!(!fx.read(AppState::is_locked));
    *fx.owner.away.lock().unwrap() = Duration::from_secs(15 * 60);
    fx.settle();
    fx.settle();
    fx.settle();
    assert!(fx.read(AppState::is_locked));
    assert!(!fx.read(on), "and its tunnels go off");
    let last = fx.read(|s| s.recent_events(TunnelId(4))[0].kind);
    assert_eq!(last, EventKind::OffLocked);
}

/// ⌘Q puts Zish away, not out: its windows go, its tunnels do not.
#[test]
fn the_windows_close_without_the_tunnels() {
    let _port = postgres_port();
    let mut fx = Fixture::new(sample);
    fx.cx
        .update(|cx| zish_app::shell::start(fx.state.clone(), cx));
    fx.cx.run_until_parked();
    fx.cx.update(zish_app::shell::open_settings);
    fx.cx.run_until_parked();
    let own = fx.window.window_id();
    let others = |fx: &mut Fixture| {
        let all = fx.cx.update(|cx| cx.windows());
        all.iter().filter(|w| w.window_id() != own).count()
    };
    assert_eq!(others(&mut fx), 2);
    fx.cx.update(|cx| {
        fx.state
            .update(cx, |s, _| s.start(TunnelId(1)).expect("it starts"))
    });
    fx.settle();
    fx.cx.update(zish_app::shell::close_windows);
    fx.settle();
    assert_eq!(others(&mut fx), 0);
    assert!(fx.read(|s| s.statuses.is_on(TunnelId(1))));
    fx.cx.update(zish_app::shell::open_main);
    fx.cx.run_until_parked();
    assert_eq!(others(&mut fx), 1, "and it comes back");
}

/// The shell swaps what its window shows: under the lock there is nothing
/// left to see or to type into.
#[test]
fn locking_empties_the_window() {
    let mut fx = Fixture::open(Shown::Lock, locked);
    fx.cx
        .update(|cx| zish_app::shell::start(fx.state.clone(), cx));
    fx.cx.run_until_parked();
    let own = fx.window.window_id();
    let main = fx.cx.update(|cx| {
        let mut all = cx.windows().into_iter();
        all.find(|w| w.window_id() != own).expect("the main window")
    });
    fx.window = main.downcast().unwrap();
    fx.shot("shell-locked");
    fx.key("enter");
    fx.settle();
    fx.shot("shell-unlocked");
    // A form is open when the lock closes.
    fx.click(780., 28.);
    fx.settle();
    assert!(fx.dialog_open());
    fx.cx.update(|cx| fx.state.update(cx, |s, cx| s.lock(cx)));
    fx.settle();
    assert!(!fx.dialog_open(), "it went with the window's content");
    fx.shot("shell-locked-again");
}

#[test]
fn servers() {
    let mut fx = Fixture::new(sample);
    fx.click(90., 159.);
    fx.click(500., 150.);
    fx.shot("servers");
}

/// A look at a server that has a bit of everything.
fn busy_server() -> Snapshot {
    let said = r#"@system
Linux
@cores
4
@load
1.42 0.35 0.30 1/312 4242
@uptime
1050000.12 4000000.00
@memory
MemTotal:        8000000 kB
MemAvailable:    3000000 kB
@ports
LISTEN 0 128 0.0.0.0:22 0.0.0.0:*
LISTEN 0 128 127.0.0.53%lo:53 0.0.0.0:*
LISTEN 0 128 0.0.0.0:80 0.0.0.0:* users:(("nginx",pid=1,fd=5))
LISTEN 0 128 127.0.0.1:3000 0.0.0.0:* users:(("node",pid=2,fd=5))
LISTEN 0 128 127.0.0.1:5432 0.0.0.0:*
LISTEN 0 128 10.0.4.12:6379 0.0.0.0:*
LISTEN 0 128 0.0.0.0:8080 0.0.0.0:*
@services
backup.service loaded failed failed Nightly backup of everything the shop has sold so far this year
cron.service loaded active running Regular background program processing daemon
nginx.service loaded active running A high performance web server
@disks
/dev/vda1 80000000 60000000 15000000 80% /
/dev/vdb1 100000000 95000000 5000000 95% /var/lib/postgresql
@containers
grafana|Up 3 days (healthy)|0.0.0.0:8080->80/tcp
@containers-read
@end
"#;
    let mut seen = Snapshot::read(said).unwrap();
    seen.cpu = Some(0.37);
    seen
}

#[test]
fn a_look_at_a_server() {
    let _port = postgres_port();
    let mut fx = Fixture::new(sample);
    fx.click(90., 159.);
    fx.click(500., 150.);
    fx.shot("look-none");
    let id = ServerId(2);
    let see = |fx: &mut Fixture, seen| {
        fx.cx.update(|cx| {
            fx.state.update(cx, |s, cx| {
                s.inspected = Some(Inspected::seen(id, seen));
                cx.notify();
            })
        });
        fx.settle();
    };
    see(&mut fx, busy_server());
    fx.shot("look");
    fx.click(920., 745.);
    fx.shot("look-everything");
    fx.key("escape");
    fx.settle();
    assert!(!fx.dialog_open());
    // "Add Tunnel" beside nginx: 80 is not for apps to use on a Mac.
    fx.click(1116., 395.);
    fx.shot("look-add-tunnel");
    assert!(fx.dialog_open());
    fx.key("escape");
    fx.settle();
    fx.dark();
    fx.shot("look-dark");
    // A Mac tells little, and says so.
    see(
        &mut fx,
        Snapshot::read("@system\nDarwin\n@disks\n/dev/disk3s1 9 60 40 6% /\n@end\n").unwrap(),
    );
    fx.shot("look-little");

    // Another screen, and Zish hangs up.
    see(&mut fx, busy_server());
    fx.click(90., 80.);
    assert!(fx.read(|s| s.inspected.is_none()));
}

#[test]
fn a_look_that_fails_says_why() {
    let mut fx = Fixture::new(sample);
    fx.click(90., 159.);
    fx.click(500., 150.);
    fx.cx.update(|cx| {
        // Nothing listens at its jump host.
        fx.state.update(cx, |s, cx| s.inspect(ServerId(2), cx))
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while fx.read(|s| s.inspected(ServerId(2)).unwrap().error.is_none()) {
        assert!(Instant::now() < deadline, "no answer");
        std::thread::sleep(Duration::from_millis(20));
        fx.cx.run_until_parked();
    }
    fx.shot("look-failed");
}

#[test]
fn a_tunnel_to_nowhere() {
    let mut fx = Fixture::new(sample);
    // Not from the manager: the once-a-second look at it changes nothing.
    let nowhere = Status {
        far_end: Some(FarEnd::Silent),
        ..status(1, State::Running, None)
    };
    fx.show_statuses(vec![nowhere.clone(), status(2, State::Running, None)]);
    fx.shot("far-end-silent");
    let mut fx = Fixture::open(Shown::Panel, sample);
    fx.show_statuses(vec![nowhere]);
    fx.shot("far-end-panel");
}

#[test]
fn a_tunnel_is_added_and_edited() {
    let _port = postgres_port();
    let mut fx = Fixture::new(sample);
    fx.click(780., 28.);
    fx.shot("tunnel-new");
    // Enter in a field does not throw the form away.
    fx.click(700., 545.);
    fx.key("enter");
    fx.settle();
    assert!(fx.dialog_open());
    // "postgres" is taken, so the form offers another name.
    fx.click(763., 901.);
    fx.settle();
    assert!(!fx.dialog_open(), "saved and closed");
    let names: Vec<_> = fx.read(|s| s.data.tunnels.iter().map(|t| t.name.clone()).collect());
    assert_eq!(names.last().unwrap(), "postgres 2");

    // Another port: the form says the tunnel restarts before it is saved.
    fx.show_statuses(vec![status(1, State::Running, None)]);
    fx.click(1134., 45.);
    fx.settle();
    fx.click(781., 537.);
    fx.type_text("1");
    fx.shot("tunnel-edit");
}

#[test]
fn a_tunnel_gets_an_address_of_its_own() {
    let _port = postgres_port();
    // An address no Mac has: one the user set up needs no question.
    // The port is free, so that only the address decides.
    let port = 5432;
    let mut fx = Fixture::new(sample);
    fx.click(780., 28.);
    fx.settle();
    // The address on this Mac: clear "localhost", type another.
    fx.click(700., 545.);
    for _ in 0..20 {
        fx.key("backspace");
        fx.key("delete");
    }
    fx.type_text("127.9.87.65");
    fx.shot("tunnel-own-address");
    fx.click(763., 930.);
    fx.settle();
    assert!(!fx.dialog_open(), "saved and closed");
    let t = fx.read(|s| s.data.tunnels.last().cloned()).unwrap();
    assert_eq!((t.bind_addr.as_str(), t.bind_port), ("127.9.87.65", port));
    if !zish_core::loopback::is_set_up(Ipv4Addr::new(127, 9, 87, 65)) {
        assert_eq!(*fx.asked.lock().unwrap(), [Ipv4Addr::new(127, 9, 87, 65)]);
    }

    let mut fx = Fixture::new(|db| {
        sample(db);
        let mut t = db.tunnel(TunnelId(1)).unwrap().unwrap();
        t.bind_addr = "127.9.87.65".into();
        db.update_tunnel(&t).unwrap();
    });
    fx.show_statuses(vec![status(1, State::Error, Some(Problem::NoAddress))]);
    fx.shot("no-address");
    fx.click(745., 127.);
    fx.settle();
    assert_eq!(fx.asked.lock().unwrap().len(), 1, "Set Up… asks");
}

#[test]
fn a_tunnel_is_removed_from_its_form() {
    let mut fx = Fixture::new(sample);
    fx.click(1134., 45.);
    fx.settle();
    fx.click(415., 901.);
    fx.shot("remove-tunnel");
    fx.click(513., 307.);
    fx.settle();
    // Both the question and the form are gone.
    assert!(!fx.dialog_open());
    assert_eq!(fx.read(|s| s.data.tunnels.len()), 3);
}

#[test]
fn a_server_is_added() {
    let mut fx = Fixture::new(sample);
    fx.click(90., 152.);
    fx.click(1110., 28.);
    fx.settle();
    fx.type_text("new.example.com");
    fx.shot("server-new");
    fx.dark();
    fx.shot("server-new-dark");
    // Without a user name it cannot be added.
    fx.click(781., 595.);
    assert!(fx.dialog_open());
    fx.click(680., 276.);
    fx.type_text("me");
    fx.click(781., 595.);
    fx.settle();
    assert!(!fx.dialog_open());
    let saved = fx.read(|s| s.data.servers.iter().find(|s| s.name == "new").cloned());
    let saved = saved.expect("named after the address");
    assert_eq!(
        (saved.host.as_str(), saved.user.as_str()),
        ("new.example.com", "me")
    );
}

#[test]
fn a_busy_port_offers_a_free_one() {
    let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let busy = held.local_addr().unwrap().port();
    let mut fx = Fixture::new(|db| {
        sample(db);
        let mut t = db.tunnel(TunnelId(1)).unwrap().unwrap();
        t.bind_port = busy;
        db.update_tunnel(&t).unwrap();
    });
    let id = TunnelId(1);
    // The first row's switch.
    fx.click(792., 127.);
    fx.settle();
    assert!(fx.read(|s| s.statuses.needs_attention(id)));
    let free = fx.read(|s| s.suggested_port(id)).expect("a free port");
    fx.shot("busy-port");
    // "Use N", left of the switch.
    fx.click(725., 127.);
    assert_eq!(fx.read(|s| s.data.tunnel(id).unwrap().bind_port), free);
}

#[test]
fn a_low_window_scrolls_its_sheets() {
    let _port = postgres_port();
    let mut fx = Fixture::open(Shown::Main(560.), sample);
    fx.click(780., 28.);
    fx.shot("tunnel-new-low");
    let mut fx = Fixture::open(Shown::Main(480.), sample);
    fx.click(90., 152.);
    fx.click(500., 164.);
    fx.shot("servers-low");
}

#[test]
fn search_and_groups() {
    let mut fx = Fixture::new(sample);
    fx.click(110., 50.);
    fx.type_text("grafana");
    fx.shot("nothing-found");
    let mut fx = Fixture::new(sample);
    fx.click(70., 250.);
    fx.settle();
    fx.type_text("Clients");
    fx.shot("group-new");
}

fn questions_of() -> Vec<(&'static str, Ask)> {
    const KEY: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIF6Nmp5mp2oNyPDEfEPJNX4htX8WlRG18lq5WH0+OMMv";
    let info = HostKeyInfo {
        host: "db-02.example.com".into(),
        port: 22,
        server_name: "db-02".into(),
        algorithm: "ssh-ed25519".into(),
        fingerprint: "SHA256:Hc2nVx7RtQp4Lm9ZaKe1WsYb6JdUf0GiT8oN3rCqM5k".into(),
        key: russh::keys::PublicKey::from_openssh(KEY).unwrap(),
    };
    let saved = KnownKey {
        algorithm: "ssh-ed25519".into(),
        fingerprint: "SHA256:3fK8wQm2Lr7Yp0Zc5vNt1HbXeJ4uGs6aDkPq9wEx2Tb".into(),
    };
    let sign_in = |reason| {
        Ask::SignIn(AuthError {
            server_id: ServerId(1),
            server_name: "bastion".into(),
            user: "deploy".into(),
            reason,
        })
    };
    vec![
        (
            "ask-new-key",
            Ask::HostKey(HostKeyError::Unknown(info.clone())),
        ),
        (
            "ask-changed-key",
            Ask::HostKey(HostKeyError::Changed { info, saved }),
        ),
        ("ask-password", sign_in(AuthReason::WrongPassword)),
        (
            "ask-key-refused",
            sign_in(AuthReason::KeyRefused("/k/id_ed25519".into())),
        ),
        ("ask-code-refused", sign_in(AuthReason::CodeRefused)),
    ]
}

#[test]
fn questions() {
    let mut fx = Fixture::new(sample);
    for (name, ask) in questions_of() {
        fx.ask(ask, 1);
        assert!(fx.dialog_open(), "{name}");
        fx.shot(name);
        // Turning the tunnel off settles its question and closes the dialog.
        fx.cx.update(|cx| {
            fx.state.update(cx, |s, cx| {
                s.questions.settle(TunnelId(1));
                cx.notify();
            })
        });
        fx.settle();
        assert!(!fx.dialog_open(), "{name} is settled");
    }
}

#[test]
fn a_password_is_typed_again() {
    let _port = postgres_port();
    let mut fx = Fixture::new(sample);
    let (_, ask) = questions_of().remove(2);
    fx.ask(ask.clone(), 1);
    // The same server stops another tunnel: still one question.
    fx.ask(ask, 2);
    fx.type_text("pa55");
    fx.shot("ask-password-typed");
    fx.click(745., 339.);
    fx.settle();
    assert!(!fx.dialog_open());
    assert_eq!(fx.secrets.0.borrow()["1"], "pa55");
    assert!(fx.read(|s| s.statuses.is_on(TunnelId(1)) && s.statuses.is_on(TunnelId(2))));
}

#[test]
fn a_code_reaches_the_waiting_login() {
    let mut fx = Fixture::new(sample);
    let (request, mut answer) = CodeRequest::new(
        Some(TunnelId(1)),
        "k8s-master".into(),
        "Verification code".into(),
    );
    fx.ask(Ask::Code(request), 1);
    fx.type_text("482913");
    fx.shot("ask-code");
    fx.key("enter");
    fx.settle();
    assert!(!fx.dialog_open());
    assert_eq!(answer.try_recv().unwrap().unwrap().as_str(), "482913");
}

#[test]
fn a_changed_key_is_replaced_only_after_a_second_yes() {
    let _port = postgres_port();
    let mut fx = Fixture::new(sample);
    let (_, ask) = questions_of().remove(1);
    fx.ask(ask, 1);
    let known = fx.dir.join("known_hosts");
    let old = "db-02.example.com ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGPJIucPOyGq+Ufeci2Nakz8XYRvUcf/+sxfmV7cxo84\n";
    std::fs::write(&known, old).unwrap();

    fx.click(468., 420.);
    fx.shot("ask-replace-key");
    // Not without the box ticked.
    fx.click(470., 309.);
    assert_eq!(std::fs::read_to_string(&known).unwrap(), old);
    assert!(fx.dialog_open());
    fx.click(401., 273.);
    fx.click(470., 309.);
    fx.settle();
    assert!(!fx.dialog_open());
    let now = std::fs::read_to_string(&known).unwrap();
    assert!(now.contains("IF6Nmp5mp2oNyPDEfEPJNX4htX8WlRG18lq5WH0") && !now.contains("IGPJIuc"));
}
