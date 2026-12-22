//! End-to-end tunnel tests against an in-process SSH server (russh) on
//! 127.0.0.1: each kind of forward carries real bytes to an echo server.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener as StdListener, TcpStream as StdStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use russh::keys::{Algorithm, PrivateKey};
use russh::server::{self, Auth, Msg, Session};
use russh::{Channel, ChannelId, ChannelOpenFailure, MethodKind, MethodSet};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use zish_core::credentials::Credentials;
use zish_core::db::Db;
use zish_core::inspect::InspectError;
use zish_core::model::{AuthType, Server, ServerId, Tunnel, TunnelId, TunnelKind, TurnOn};
use zish_core::ssh::{AuthReason, ConnectError, HostKeyError};
use zish_core::tunnel::{Env, Event, FarEnd, Manager, Problem, State, Status};

const PASSWORD: &str = "secret";
/// The fixture's server: the first one saved in a fresh database.
const SERVER: ServerId = ServerId(1);

struct Fixture {
    dir: PathBuf,
    _rt: tokio::runtime::Runtime,
    ssh_port: u16,
    echo_port: u16,
    host_key: PrivateKey,
}

impl Fixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("zish-it-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let host_key = new_key();

        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let echo_port = rt.block_on(start_echo());
        let ssh_port = rt.block_on(start_ssh(host_key.clone()));
        Self {
            dir,
            _rt: rt,
            ssh_port,
            echo_port,
            host_key,
        }
    }

    fn known_hosts(&self, trusted: bool) -> PathBuf {
        let path = self.dir.join("known_hosts");
        let line = if trusted {
            format!(
                "[127.0.0.1]:{} {}\n",
                self.ssh_port,
                self.host_key.public_key().to_openssh().unwrap()
            )
        } else {
            String::new()
        };
        std::fs::write(&path, line).unwrap();
        path
    }

    fn manager(
        &self,
        known_hosts: &Path,
    ) -> (Manager, futures::channel::mpsc::UnboundedReceiver<Event>) {
        let db = Db::open(&self.dir.join(format!("{}.db", uuid::Uuid::new_v4()))).unwrap();
        let id = db
            .create_server(&Server {
                id: ServerId::NEW,
                name: "test".into(),
                host: "127.0.0.1".into(),
                port: self.ssh_port,
                user: "zish".into(),
                auth_type: AuthType::Password,
                key_path: String::new(),
                jump_id: None,
                icon: Server::DEFAULT_ICON,
                color: Server::DEFAULT_COLOR,
            })
            .unwrap();
        assert_eq!(id, SERVER);
        let env = Env {
            known_hosts: known_hosts.to_path_buf(),
            credentials: Arc::new(|_| Ok(Credentials::with_password(PASSWORD))),
        };
        Manager::new(db, env).unwrap()
    }

    /// An unsaved tunnel of the fixture's server, to the echo server (SOCKS
    /// tunnels pick their target per connection).
    fn tunnel(&self, kind: TunnelKind, bind_port: u16) -> Tunnel {
        let (letter, dest_host, dest_port) = match kind {
            TunnelKind::Local => ("L", "127.0.0.1", self.echo_port),
            TunnelKind::Remote => ("R", "127.0.0.1", self.echo_port),
            TunnelKind::Socks => ("D", "", 0),
        };
        Tunnel {
            id: TunnelId::NEW,
            server_id: SERVER,
            name: format!("test-{letter}"),
            kind,
            bind_addr: "127.0.0.1".into(),
            bind_port,
            dest_host: dest_host.into(),
            dest_port,
            turn_on: TurnOn::Manually,
            reconnect: false,
            group_id: None,
            icon: Tunnel::DEFAULT_ICON,
            color: Tunnel::DEFAULT_COLOR,
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Made in this process on purpose: a child process that is being started
/// holds a copy of every open listener, and the tests here share one process.
/// Only Zish itself may start children (`platform::spawn` knows about this).
fn new_key() -> PrivateKey {
    PrivateKey::random(&mut russh::keys::key::safe_rng(), Algorithm::Ed25519).unwrap()
}

fn free_port() -> u16 {
    StdListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn wait_for(mgr: &Manager, id: TunnelId, want: State) -> Status {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(st) = mgr
            .statuses()
            .into_iter()
            .find(|s| s.tunnel_id == id && s.state == want)
        {
            return st;
        }
        assert!(
            Instant::now() < deadline,
            "tunnel never reached {want:?}: {:?}",
            mgr.statuses()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn echo_through(mut s: StdStream, msg: &[u8]) {
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(msg).unwrap();
    let mut got = vec![0u8; msg.len()];
    s.read_exact(&mut got).unwrap();
    assert_eq!(got, msg);
}

fn connect_retrying(port: u16) -> StdStream {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match StdStream::connect(("127.0.0.1", port)) {
            Ok(s) => return s,
            Err(e) if Instant::now() > deadline => panic!("cannot connect to {port}: {e}"),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

#[test]
fn local_forward_carries_traffic() {
    let fx = Fixture::new();
    let (mgr, _rx) = fx.manager(&fx.known_hosts(true));
    let port = free_port();
    let id = mgr
        .db(|db| db.create_tunnel(&fx.tunnel(TunnelKind::Local, port)))
        .unwrap();
    mgr.start(id).unwrap();
    assert!(wait_for(&mgr, id, State::Running).since.is_some());

    let held = connect_retrying(port);
    echo_through(held.try_clone().unwrap(), b"hello through -L");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let st = &mgr.statuses()[0];
        if st.down + st.up >= 32 && st.connections == 1 {
            break;
        }
        assert!(Instant::now() < deadline, "traffic not counted: {st:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(held);
    let deadline = Instant::now() + Duration::from_secs(5);
    while mgr.statuses()[0].connections != 0 {
        assert!(
            Instant::now() < deadline,
            "a closed connection still counted"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    mgr.stop(id);
    assert_eq!(wait_for(&mgr, id, State::Stopped).since, None);
    // The listener is gone with the tunnel.
    let deadline = Instant::now() + Duration::from_secs(5);
    while StdListener::bind(("127.0.0.1", port)).is_err() {
        assert!(Instant::now() < deadline, "port still held after stop");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn socks_forward_reaches_the_target() {
    let fx = Fixture::new();
    let (mgr, _rx) = fx.manager(&fx.known_hosts(true));
    let port = free_port();
    let id = mgr
        .db(|db| db.create_tunnel(&fx.tunnel(TunnelKind::Socks, port)))
        .unwrap();
    mgr.start(id).unwrap();
    wait_for(&mgr, id, State::Running);

    let mut s = connect_retrying(port);
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(&[5, 1, 0]).unwrap();
    let mut sel = [0u8; 2];
    s.read_exact(&mut sel).unwrap();
    assert_eq!(sel, [5, 0]);
    let mut req = vec![5, 1, 0, 3, 9];
    req.extend_from_slice(b"127.0.0.1");
    req.extend_from_slice(&fx.echo_port.to_be_bytes());
    s.write_all(&req).unwrap();
    let mut rep = [0u8; 10];
    s.read_exact(&mut rep).unwrap();
    assert_eq!(rep[1], 0, "SOCKS reply was not success");
    echo_through(s, b"hello through -D");
}

#[test]
fn remote_forward_carries_traffic() {
    let fx = Fixture::new();
    let (mgr, _rx) = fx.manager(&fx.known_hosts(true));
    let port = free_port();
    let id = mgr
        .db(|db| db.create_tunnel(&fx.tunnel(TunnelKind::Remote, port)))
        .unwrap();
    mgr.start(id).unwrap();
    wait_for(&mgr, id, State::Running);
    echo_through(connect_retrying(port), b"hello through -R");
}

fn wait_for_far_end(mgr: &Manager, id: TunnelId, want: Option<FarEnd>) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let seen = mgr.statuses().into_iter().find(|s| s.tunnel_id == id);
        if seen.as_ref().is_some_and(|s| s.far_end == want) {
            return;
        }
        assert!(Instant::now() < deadline, "never {want:?}: {seen:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_silent_far_end_is_reported_and_noticed_when_it_is_back() {
    let fx = Fixture::new();
    let (mgr, _rx) = fx.manager(&fx.known_hosts(true));
    let (port, dest) = (free_port(), free_port());
    let id = mgr
        .db(|db| {
            db.create_tunnel(&Tunnel {
                dest_port: dest,
                ..fx.tunnel(TunnelKind::Local, port)
            })
        })
        .unwrap();
    mgr.start(id).unwrap();
    wait_for_far_end(&mgr, id, Some(FarEnd::Silent));
    // The tunnel itself is up all the same.
    wait_for(&mgr, id, State::Running);

    let service = StdListener::bind(("127.0.0.1", dest)).unwrap();
    mgr.check_far_end(id);
    wait_for_far_end(&mgr, id, Some(FarEnd::Answers));

    // Gone again: the next real connection says so, without being asked.
    drop(service);
    drop(connect_retrying(port));
    wait_for_far_end(&mgr, id, Some(FarEnd::Silent));

    mgr.stop(id);
    assert_eq!(wait_for(&mgr, id, State::Stopped).far_end, None);
}

#[test]
fn an_answering_service_is_asked_once() {
    let fx = Fixture::new();
    let (mgr, _rx) = fx.manager(&fx.known_hosts(true));
    let service = StdListener::bind("127.0.0.1:0").unwrap();
    let id = mgr
        .db(|db| {
            db.create_tunnel(&Tunnel {
                dest_port: service.local_addr().unwrap().port(),
                ..fx.tunnel(TunnelKind::Local, free_port())
            })
        })
        .unwrap();
    mgr.start(id).unwrap();
    wait_for_far_end(&mgr, id, Some(FarEnd::Answers));
    service.accept().unwrap();
    // Longer than the pause between two questions to a silent one.
    std::thread::sleep(Duration::from_secs(12));
    service.set_nonblocking(true).unwrap();
    assert!(service.accept().is_err(), "an idle tunnel left it alone");
}

#[test]
fn a_far_end_the_server_forbids_or_this_mac_lacks_is_told_apart() {
    let fx = Fixture::new();
    let (mgr, _rx) = fx.manager(&fx.known_hosts(true));
    let forbidden = Tunnel {
        dest_host: FORBIDDEN.into(),
        ..fx.tunnel(TunnelKind::Local, free_port())
    };
    let nobody_here = Tunnel {
        dest_port: free_port(),
        ..fx.tunnel(TunnelKind::Remote, free_port())
    };
    let proxy = fx.tunnel(TunnelKind::Socks, free_port());
    for (tunnel, want) in [
        (forbidden, Some(FarEnd::Forbidden)),
        (nobody_here, Some(FarEnd::Silent)),
        (proxy, None),
    ] {
        let id = mgr.db(|db| db.create_tunnel(&tunnel)).unwrap();
        mgr.start(id).unwrap();
        wait_for(&mgr, id, State::Running);
        wait_for_far_end(&mgr, id, want);
    }
}

#[test]
fn unknown_host_key_waits_for_the_user() {
    let fx = Fixture::new();
    let known = fx.known_hosts(false);
    let (mgr, mut rx) = fx.manager(&known);
    let port = free_port();
    let id = mgr
        .db(|db| db.create_tunnel(&fx.tunnel(TunnelKind::Local, port)))
        .unwrap();
    mgr.start(id).unwrap();
    wait_for(&mgr, id, State::Error);

    let info = futures::executor::block_on(async {
        loop {
            match rx.next().await {
                Some(Event::HostKey {
                    error: HostKeyError::Unknown(info),
                    ..
                }) => break info,
                Some(_) => continue,
                None => panic!("no host-key event"),
            }
        }
    });
    assert_eq!(info.port, fx.ssh_port);
    assert!(info.fingerprint.starts_with("SHA256:"));

    mgr.trust_and_start(id, &info).unwrap();
    wait_for(&mgr, id, State::Running);
    assert!(
        std::fs::read_to_string(&known)
            .unwrap()
            .contains("ssh-ed25519")
    );
    echo_through(connect_retrying(port), b"trusted now");
}

#[test]
fn changed_host_key_is_refused() {
    let fx = Fixture::new();
    let path = fx.dir.join("known_hosts");
    let other = new_key();
    std::fs::write(
        &path,
        format!(
            "[127.0.0.1]:{} {}\n",
            fx.ssh_port,
            other.public_key().to_openssh().unwrap()
        ),
    )
    .unwrap();
    let (mgr, mut rx) = fx.manager(&path);
    let id = mgr
        .db(|db| db.create_tunnel(&fx.tunnel(TunnelKind::Local, free_port())))
        .unwrap();
    mgr.start(id).unwrap();
    let st = wait_for(&mgr, id, State::Error);
    assert_eq!(st.problem, Some(Problem::HostKey));

    // Once the user confirms the new key, it takes the old one's place.
    let Event::HostKey { error, .. } = next_question(&mut rx) else {
        panic!("the change is reported");
    };
    let HostKeyError::Changed { info, .. } = error else {
        panic!("the key changed");
    };
    mgr.replace_host_key(&info).unwrap();
    mgr.start(id).unwrap();
    wait_for(&mgr, id, State::Running);
}

#[test]
fn testing_a_server_logs_in_and_asks_about_unknown_keys() {
    let fx = Fixture::new();
    let known = fx.known_hosts(false);
    let (mgr, _rx) = fx.manager(&known);
    let saved = mgr.db(|db| db.server(SERVER)).unwrap().unwrap();
    let test = |server: Server, entered: Option<&str>| {
        let entered = entered.map(|e| zeroize::Zeroizing::new(e.to_string()));
        futures::executor::block_on(mgr.test_server(server, entered)).unwrap()
    };

    let Err(ConnectError::HostKey(hk)) = test(saved.clone(), None) else {
        panic!("an unknown host key must be asked about");
    };
    let HostKeyError::Unknown(info) = *hk else {
        panic!("not a changed key");
    };
    mgr.trust_host_key(&info).unwrap();
    assert_eq!(mgr.known_host_keys(&saved).len(), 1);

    // The stored secret (the fixture's loader), then one typed in a form.
    assert!(test(saved.clone(), None).is_ok());
    let unsaved = Server {
        id: ServerId::NEW,
        name: "new".into(),
        ..saved
    };
    assert!(test(unsaved.clone(), Some(PASSWORD)).is_ok());
    assert!(matches!(
        test(unsaved, Some("wrong")),
        Err(ConnectError::Auth(_))
    ));
}

/// The next event that is not a status. A tunnel that found its port busy asks
/// nothing, so that fails here instead of waiting for ever.
fn next_question(rx: &mut futures::channel::mpsc::UnboundedReceiver<Event>) -> Event {
    futures::executor::block_on(async {
        loop {
            match rx.next().await.expect("the manager is alive") {
                Event::Status(st) => assert_ne!(st.problem, Some(Problem::PortBusy), "{st:?}"),
                other => return other,
            }
        }
    })
}

fn set_user(mgr: &Manager, user: &str) {
    mgr.db(|db| {
        let mut s = db.server(SERVER).unwrap().unwrap();
        s.user = user.into();
        db.update_server(&s).unwrap();
    });
}

#[test]
fn a_two_factor_server_asks_the_user_for_a_code() {
    let fx = Fixture::new();
    let (mgr, mut rx) = fx.manager(&fx.known_hosts(true));
    set_user(&mgr, TWO_FACTOR);
    let port = free_port();
    let id = mgr
        .db(|db| db.create_tunnel(&fx.tunnel(TunnelKind::Local, port)))
        .unwrap();

    mgr.start(id).unwrap();
    let Event::Code(ask) = next_question(&mut rx) else {
        panic!("a code is asked for");
    };
    assert_eq!(
        (ask.tunnel_id, ask.prompt.as_str()),
        (Some(id), "Verification code")
    );
    ask.answer(zeroize::Zeroizing::new(CODE.into()));
    wait_for(&mgr, id, State::Running);
    echo_through(connect_retrying(port), b"with a code");

    // A wrong code stops the tunnel and says so.
    mgr.start(id).unwrap();
    let Event::Code(ask) = next_question(&mut rx) else {
        panic!("a code is asked for");
    };
    ask.answer(zeroize::Zeroizing::new("000000".into()));
    let Event::SignIn { error, .. } = next_question(&mut rx) else {
        panic!("the login is refused");
    };
    assert_eq!(error.reason, AuthReason::CodeRefused);

    // Turning the tunnel off while it waits ends the question.
    mgr.start(id).unwrap();
    let Event::Code(ask) = next_question(&mut rx) else {
        panic!("a code is asked for");
    };
    assert!(ask.is_waiting());
    mgr.stop(id);
    let deadline = Instant::now() + Duration::from_secs(5);
    while ask.is_waiting() {
        assert!(Instant::now() < deadline, "still waiting for a code");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_server_that_only_asks_gets_the_stored_password() {
    let fx = Fixture::new();
    let (mgr, _rx) = fx.manager(&fx.known_hosts(true));
    set_user(&mgr, ASKS_ONLY);
    let id = mgr
        .db(|db| db.create_tunnel(&fx.tunnel(TunnelKind::Local, free_port())))
        .unwrap();
    mgr.start(id).unwrap();
    wait_for(&mgr, id, State::Running);
}

#[test]
fn a_wrong_password_can_be_typed_again_for_the_session() {
    let fx = Fixture::new();
    let (mgr, mut rx) = fx.manager(&fx.known_hosts(true));
    let id = mgr
        .db(|db| db.create_tunnel(&fx.tunnel(TunnelKind::Local, free_port())))
        .unwrap();
    mgr.set_session_password(SERVER, Some(zeroize::Zeroizing::new("wrong".into())));
    mgr.start(id).unwrap();
    let Event::SignIn { error, .. } = next_question(&mut rx) else {
        panic!("the login is refused");
    };
    assert_eq!(
        (error.server_id, error.reason),
        (SERVER, AuthReason::WrongPassword)
    );
    assert_eq!(
        wait_for(&mgr, id, State::Error).problem,
        Some(Problem::SignIn)
    );
    mgr.set_session_password(SERVER, None);
    mgr.start(id).unwrap();
    wait_for(&mgr, id, State::Running);
}

#[test]
fn a_server_is_looked_at_until_nobody_watches() {
    let fx = Fixture::new();
    let (mgr, _rx) = fx.manager(&fx.known_hosts(true));
    let server = mgr.db(|db| db.server(SERVER)).unwrap().unwrap();
    let mut looks = mgr.inspect(server);
    let first = looks.blocking_recv().unwrap().unwrap();
    assert_eq!((first.system.as_str(), first.cpu), ("Linux", None));
    assert_eq!(first.ports.unwrap()[0].number, 5432);
    // How busy it is shows from the second look on.
    let second = looks.blocking_recv().unwrap().unwrap();
    assert_eq!(second.cpu, Some(0.25));
}

#[test]
fn a_login_without_commands_is_told_from_a_refused_one() {
    let fx = Fixture::new();
    let (mgr, _rx) = fx.manager(&fx.known_hosts(true));
    let look = || {
        let server = mgr.db(|db| db.server(SERVER)).unwrap().unwrap();
        let mut looks = mgr.inspect(server);
        let said = looks.blocking_recv().unwrap();
        assert!(looks.blocking_recv().is_none(), "a failure is the last");
        said.unwrap_err()
    };
    set_user(&mgr, TUNNELS_ONLY);
    assert!(matches!(look(), InspectError::NoShell));
    set_user(&mgr, "zish");
    mgr.set_session_password(SERVER, Some("wrong".to_string().into()));
    assert!(matches!(
        look(),
        InspectError::Connect(ConnectError::Auth(_))
    ));
}

#[test]
fn an_address_this_mac_does_not_have_is_reported() {
    let addr = std::net::Ipv4Addr::new(127, 254, 254, 1);
    if zish_core::loopback::is_set_up(addr) {
        return;
    }
    let fx = Fixture::new();
    let (mgr, _rx) = fx.manager(&fx.known_hosts(true));
    let mut t = fx.tunnel(TunnelKind::Local, free_port());
    t.bind_addr = addr.to_string();
    let id = mgr.db(|db| db.create_tunnel(&t)).unwrap();
    mgr.start(id).unwrap();
    let st = wait_for(&mgr, id, State::Error);
    assert_eq!(st.problem, Some(Problem::NoAddress));
}

#[test]
fn busy_port_is_reported() {
    let fx = Fixture::new();
    let (mgr, _rx) = fx.manager(&fx.known_hosts(true));
    let held = StdListener::bind("127.0.0.1:0").unwrap();
    let port = held.local_addr().unwrap().port();
    let id = mgr
        .db(|db| db.create_tunnel(&fx.tunnel(TunnelKind::Local, port)))
        .unwrap();
    mgr.start(id).unwrap();
    let st = wait_for(&mgr, id, State::Error);
    assert_eq!(st.problem, Some(Problem::PortBusy));
}

// --- the test servers -------------------------------------------------------

async fn start_echo() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                while let Ok(n) = s.read(&mut buf).await {
                    if n == 0 || s.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                }
            });
        }
    });
    port
}

async fn start_ssh(key: PrivateKey) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let config = Arc::new(server::Config {
        keys: vec![key],
        methods: MethodSet::from(&[MethodKind::Password, MethodKind::KeyboardInteractive][..]),
        auth_rejection_time: Duration::from_millis(10),
        ..Default::default()
    });
    tokio::spawn(async move {
        while let Ok((sock, _)) = l.accept().await {
            let config = config.clone();
            tokio::spawn(async move {
                if let Ok(running) = server::run_stream(config, sock, TestServer::default()).await {
                    let _ = running.await;
                }
            });
        }
    });
    port
}

/// Accepts [`PASSWORD`]. The user [`TWO_FACTOR`] also needs [`CODE`]; the
/// user [`ASKS_ONLY`] can give the password only as an answer to a question.
#[derive(Default)]
struct TestServer {
    user: String,
    /// How often this connection was looked at.
    looks: u64,
}

const TWO_FACTOR: &str = "two-factor";
const ASKS_ONLY: &str = "asks-only";
const CODE: &str = "123456";
/// This one may not run commands.
const TUNNELS_ONLY: &str = "tunnels-only";
/// A host the server opens no connection to.
const FORBIDDEN: &str = "forbidden.test";

impl server::Handler for TestServer {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        self.user = user.into();
        let questions = Some(MethodSet::from(&[MethodKind::KeyboardInteractive][..]));
        Ok(match user {
            ASKS_ONLY => Auth::Reject {
                proceed_with_methods: questions,
                partial_success: false,
            },
            _ if password != PASSWORD => Auth::reject(),
            TWO_FACTOR => Auth::Reject {
                proceed_with_methods: questions,
                partial_success: true,
            },
            _ => Auth::Accept,
        })
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        user: &str,
        _submethods: &str,
        response: Option<server::Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        let (question, answer) = match user {
            TWO_FACTOR => ("Verification code: ", CODE),
            _ => ("Password: ", PASSWORD),
        };
        let Some(mut response) = response else {
            return Ok(Auth::Partial {
                name: "".into(),
                instructions: "".into(),
                prompts: vec![(question.into(), false)].into(),
            });
        };
        Ok(match response.next() {
            Some(r) if r.as_ref() == answer.as_bytes() => Auth::Accept,
            _ => Auth::reject(),
        })
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    /// Runs nothing: it answers as a server a quarter busy would, once it has
    /// been handed the script.
    async fn exec_request(
        &mut self,
        channel: ChannelId,
        command: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        assert_eq!(command, b"sh");
        if self.user == TUNNELS_ONLY {
            session.channel_failure(channel)?;
            return session.close(channel);
        }
        session.channel_success(channel)
    }

    async fn channel_eof(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let (busy, idle) = (100 + self.looks * 25, 900 + self.looks * 75);
        self.looks += 1;
        let said = format!(
            "@system\nLinux\n@cpu\ncpu  {busy} 0 0 {idle} 0 0 0 0\n@ports\n\
             LISTEN 0 128 127.0.0.1:5432 0.0.0.0:*\n@end\n"
        );
        session.data(channel, said.into_bytes())?;
        session.eof(channel)?;
        session.close(channel)
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host: &str,
        port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        if host == FORBIDDEN {
            reply
                .reject(ChannelOpenFailure::AdministrativelyProhibited)
                .await;
            return Ok(());
        }
        let target = format!("{host}:{port}");
        // Like sshd, it opens the channel only once the target answered.
        tokio::spawn(async move {
            let Ok(mut tcp) = TcpStream::connect(target).await else {
                return reply.reject(ChannelOpenFailure::ConnectFailed).await;
            };
            reply.accept().await;
            let mut stream = channel.into_stream();
            let _ = tokio::io::copy_bidirectional(&mut tcp, &mut stream).await;
        });
        Ok(())
    }

    async fn tcpip_forward(
        &mut self,
        address: &str,
        port: &mut u32,
        session: &mut Session,
    ) -> Result<bool, Self::Error> {
        let Ok(l) = TcpListener::bind((address, *port as u16)).await else {
            return Ok(false);
        };
        *port = u32::from(l.local_addr().unwrap().port());
        let (addr, bound) = (address.to_string(), *port);
        let handle = session.handle();
        tokio::spawn(async move {
            while let Ok((mut tcp, peer)) = l.accept().await {
                let handle = handle.clone();
                let addr = addr.clone();
                tokio::spawn(async move {
                    let peer: SocketAddr = peer;
                    let Ok(ch) = handle
                        .channel_open_forwarded_tcpip(
                            addr,
                            bound,
                            peer.ip().to_string(),
                            u32::from(peer.port()),
                        )
                        .await
                    else {
                        return;
                    };
                    let mut stream = ch.into_stream();
                    let _ = tokio::io::copy_bidirectional(&mut tcp, &mut stream).await;
                });
            }
        });
        Ok(true)
    }
}

/// Throughput of a `-L` tunnel on loopback. Run with
/// `cargo test --test tunnels throughput -- --ignored --nocapture`.
#[test]
#[ignore = "benchmark"]
fn throughput_local_forward() {
    const TOTAL: usize = 256 * 1024 * 1024;
    let fx = Fixture::new();
    let sink_port = fx._rt.block_on(start_sink());
    let (mgr, _rx) = fx.manager(&fx.known_hosts(true));
    let port = free_port();
    let mut fwd = fx.tunnel(TunnelKind::Local, port);
    fwd.dest_port = sink_port;
    let id = mgr.db(|db| db.create_tunnel(&fwd)).unwrap();
    mgr.start(id).unwrap();
    wait_for(&mgr, id, State::Running);

    let mut s = connect_retrying(port);
    let chunk = vec![0x5au8; 1024 * 1024];
    let start = Instant::now();
    for _ in 0..TOTAL / chunk.len() {
        s.write_all(&chunk).unwrap();
    }
    s.shutdown(std::net::Shutdown::Write).unwrap();
    let mut got = [0u8; 8];
    s.read_exact(&mut got).unwrap();
    let secs = start.elapsed().as_secs_f64();
    assert_eq!(u64::from_be_bytes(got), TOTAL as u64);
    println!(
        "THROUGHPUT {:.0} MiB/s ({} MiB in {secs:.2}s)",
        TOTAL as f64 / 1048576.0 / secs,
        TOTAL >> 20
    );
}

/// Reads until EOF, then answers with the byte count.
async fn start_sink() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            tokio::spawn(async move {
                let mut buf = vec![0u8; 256 * 1024];
                let mut n = 0u64;
                while let Ok(k) = s.read(&mut buf).await {
                    if k == 0 {
                        break;
                    }
                    n += k as u64;
                }
                let _ = s.write_all(&n.to_be_bytes()).await;
            });
        }
    });
    port
}

#[test]
fn restarting_reuses_the_port() {
    let fx = Fixture::new();
    let (mgr, _rx) = fx.manager(&fx.known_hosts(true));
    let port = free_port();
    let id = mgr
        .db(|db| db.create_tunnel(&fx.tunnel(TunnelKind::Local, port)))
        .unwrap();
    mgr.start(id).unwrap();
    wait_for(&mgr, id, State::Running);
    // Each restart must wait for the old listener, never report "port busy".
    for _ in 0..10 {
        mgr.start(id).unwrap();
    }
    let st = wait_for(&mgr, id, State::Running);
    assert_eq!(st.problem, None);
    echo_through(connect_retrying(port), b"after restarts");
}

#[test]
fn stop_wins_over_a_run_in_flight() {
    let fx = Fixture::new();
    let (mgr, _rx) = fx.manager(&fx.known_hosts(true));
    let id = mgr
        .db(|db| db.create_tunnel(&fx.tunnel(TunnelKind::Local, free_port())))
        .unwrap();
    for _ in 0..20 {
        mgr.start(id).unwrap();
        mgr.stop(id);
    }
    std::thread::sleep(Duration::from_millis(300));
    let st = mgr
        .statuses()
        .into_iter()
        .find(|s| s.tunnel_id == id)
        .unwrap();
    assert_eq!(st.state, State::Stopped);
}

#[test]
fn remote_traffic_is_live_and_stop_closes_it() {
    let fx = Fixture::new();
    let (mgr, _rx) = fx.manager(&fx.known_hosts(true));
    let port = free_port();
    let id = mgr
        .db(|db| db.create_tunnel(&fx.tunnel(TunnelKind::Remote, port)))
        .unwrap();
    mgr.start(id).unwrap();
    wait_for(&mgr, id, State::Running);

    let mut s = connect_retrying(port);
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(b"live bytes").unwrap();
    let mut got = [0u8; 10];
    s.read_exact(&mut got).unwrap();
    // Counted while the connection is still open.
    let deadline = Instant::now() + Duration::from_secs(5);
    while mgr.statuses()[0].down < 10 || mgr.statuses()[0].up < 10 {
        assert!(Instant::now() < deadline, "-R traffic not counted live");
        std::thread::sleep(Duration::from_millis(20));
    }

    mgr.stop(id);
    // The open connection ends with the tunnel.
    let mut buf = [0u8; 1];
    match s.read(&mut buf) {
        Ok(0) | Err(_) => {}
        Ok(_) => panic!("the -R connection outlived stop"),
    }
}

#[test]
fn reconnects_after_the_connection_drops() {
    let mut fx = Fixture::new();
    let (proxy_port, cut) = fx._rt.block_on(start_cutter(fx.ssh_port));
    fx.ssh_port = proxy_port;
    let (mgr, _rx) = fx.manager(&fx.known_hosts(true));
    let port = free_port();
    let mut fwd = fx.tunnel(TunnelKind::Local, port);
    fwd.reconnect = false;
    fwd.id = mgr.db(|db| db.create_tunnel(&fwd)).unwrap();
    let id = fwd.id;
    mgr.start(id).unwrap();
    wait_for(&mgr, id, State::Running);

    // Switched on while it runs: that counts when the connection drops.
    fwd.reconnect = true;
    mgr.db(|db| db.update_tunnel(&fwd)).unwrap();
    let _ = cut.send(());
    wait_for(&mgr, id, State::Retrying);
    wait_for(&mgr, id, State::Running);
    echo_through(connect_retrying(port), b"back again");
}

#[test]
fn connects_through_a_jump_host() {
    let fx = Fixture::new();
    let (mgr, _rx) = fx.manager(&fx.known_hosts(true));
    mgr.db(|db| {
        let mut jump = db.server(SERVER).unwrap().unwrap();
        jump.name = "jump".into();
        let jump_id = db.create_server(&jump).unwrap();
        let mut target = db.server(SERVER).unwrap().unwrap();
        target.jump_id = Some(jump_id);
        db.update_server(&target).unwrap();
    });
    let port = free_port();
    let id = mgr
        .db(|db| db.create_tunnel(&fx.tunnel(TunnelKind::Local, port)))
        .unwrap();
    mgr.start(id).unwrap();
    wait_for(&mgr, id, State::Running);
    echo_through(connect_retrying(port), b"via the jump host");
}

/// A TCP proxy whose connections are all cut when the sender fires.
async fn start_cutter(target: u16) -> (u16, tokio::sync::broadcast::Sender<()>) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let (cut, _) = tokio::sync::broadcast::channel::<()>(4);
    let cut_tx = cut.clone();
    tokio::spawn(async move {
        while let Ok((mut a, _)) = l.accept().await {
            let mut stop = cut_tx.subscribe();
            tokio::spawn(async move {
                let Ok(mut b) = TcpStream::connect(("127.0.0.1", target)).await else {
                    return;
                };
                tokio::select! {
                    _ = tokio::io::copy_bidirectional(&mut a, &mut b) => {}
                    _ = stop.recv() => {}
                }
            });
        }
    });
    (port, cut)
}

/// Download speed of a `-L` tunnel behind a link with latency (25 ms each way
/// unless `ZISH_DELAY_MS` says otherwise). The SSH channel window bounds it.
/// Run with
/// `cargo test --release --test tunnels throughput_download -- --ignored --nocapture`.
#[test]
#[ignore = "benchmark"]
fn throughput_download_with_latency() {
    const TOTAL: usize = 64 * 1024 * 1024;
    let mut fx = Fixture::new();
    let source_port = fx._rt.block_on(start_source(TOTAL));
    let one_way = Duration::from_millis(
        std::env::var("ZISH_DELAY_MS")
            .map(|v| v.parse().unwrap())
            .unwrap_or(25),
    );
    fx.ssh_port = fx._rt.block_on(start_delay_proxy(fx.ssh_port, one_way));
    let (mgr, _rx) = fx.manager(&fx.known_hosts(true));
    let port = free_port();
    let mut fwd = fx.tunnel(TunnelKind::Local, port);
    fwd.dest_port = source_port;
    let id = mgr.db(|db| db.create_tunnel(&fwd)).unwrap();
    mgr.start(id).unwrap();
    wait_for(&mgr, id, State::Running);

    let mut s = connect_retrying(port);
    let mut buf = vec![0u8; 1024 * 1024];
    let start = Instant::now();
    let mut n = 0usize;
    loop {
        let k = s.read(&mut buf).unwrap();
        if k == 0 {
            break;
        }
        n += k;
    }
    let secs = start.elapsed().as_secs_f64();
    assert_eq!(n, TOTAL);
    println!(
        "DOWNLOAD rtt={}ms -> {:.1} MiB/s",
        one_way.as_millis() * 2,
        TOTAL as f64 / 1048576.0 / secs
    );
}

/// Writes `total` bytes to each connection, then closes it.
async fn start_source(total: usize) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            tokio::spawn(async move {
                let chunk = vec![0xa5u8; 256 * 1024];
                let mut left = total;
                while left > 0 {
                    let k = left.min(chunk.len());
                    if s.write_all(&chunk[..k]).await.is_err() {
                        return;
                    }
                    left -= k;
                }
            });
        }
    });
    port
}

/// A TCP proxy that delays every chunk by `delay` in each direction.
async fn start_delay_proxy(target: u16, delay: Duration) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((a, _)) = l.accept().await {
            let b = TcpStream::connect(("127.0.0.1", target)).await.unwrap();
            let _ = a.set_nodelay(true);
            let _ = b.set_nodelay(true);
            let (ar, aw) = a.into_split();
            let (br, bw) = b.into_split();
            tokio::spawn(delayed(ar, bw, delay));
            tokio::spawn(delayed(br, aw, delay));
        }
    });
    port
}

async fn delayed(
    mut r: tokio::net::tcp::OwnedReadHalf,
    mut w: tokio::net::tcp::OwnedWriteHalf,
    delay: Duration,
) {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(tokio::time::Instant, Vec<u8>)>();
    let writer = tokio::spawn(async move {
        while let Some((due, data)) = rx.recv().await {
            tokio::time::sleep_until(due).await;
            if w.write_all(&data).await.is_err() {
                break;
            }
        }
        let _ = w.shutdown().await;
    });
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match r.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(k) => {
                let _ = tx.send((tokio::time::Instant::now() + delay, buf[..k].to_vec()));
            }
        }
    }
    drop(tx);
    let _ = writer.await;
}
