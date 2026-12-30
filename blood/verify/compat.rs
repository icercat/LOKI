//! Run through blood/verify/compat.ps1 in a disposable v0.3.24 workspace.
use std::{
    env, fs,
    net::{Ipv4Addr, SocketAddr, TcpListener},
    path::Path,
    process::Stdio,
    time::{Duration, Instant},
};

use loki_protocol::{
    ClientEnvelope, ClientMessage as Request, ServerEnvelope, ServerMessage as Reply,
};
use loki_server::{Host, HostConfig, HostOptions};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    net::TcpStream,
    process::{Child, ChildStdout, Command},
    time::{sleep, timeout},
};

const TOKEN: &str = "loki-compat-loopback-fixture";
const LIMIT: Duration = Duration::from_secs(10);
const WARMUP: usize = 5;
const SAMPLES: usize = 31;

async fn reference(home: &Path) -> Host {
    fs::write(
        HostConfig::path(home),
        r#"
[server]
listen = "127.0.0.1:0"
[storage]
kind = "sqlite"
[model]
kind = "scripted"
[context]
kind = "recent_messages"
token_counter = "heuristic"
[memory]
kind = "off"
[tools]
enabled = false
web = false
"#,
    )
    .unwrap();
    Host::start(HostOptions {
        data_dir: home.to_owned(),
        listen: Some(([127, 0, 0, 1], 0).into()),
        owner_token: Some(TOKEN.into()),
        allowed_origins: Vec::new(),
        personality: None,
    })
    .await
    .expect("start embedded Rust host")
}

// Neither executable inherits the user's model, persona, profile or credentials.
fn blood(exe: &str, home: &Path) -> Command {
    let mut cmd = Command::new(env::var_os(exe).expect("run compat.ps1"));
    cmd.kill_on_drop(true)
        .current_dir(home)
        .env_clear()
        .env("SystemRoot", env::var_os("SystemRoot").unwrap())
        .envs(
            [
                "TEMP",
                "TMP",
                "USERPROFILE",
                "APPDATA",
                "LOCALAPPDATA",
                "LOKI_BLOOD_HOME",
            ]
            .map(|key| (key, home)),
        )
        .env("LOKI_BLOOD_TOKEN", TOKEN)
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    cmd
}

async fn serve(home: &Path) -> (Child, SocketAddr) {
    // --serve requires a nonzero port. Release this reservation just before spawn.
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let mut cmd = blood("LOKI_COMPAT_HOST", home);
    cmd.arg("--serve").arg(addr.port().to_string());
    drop(listener);
    let mut child = cmd.spawn().expect("start Blood host");
    let ready = timeout(LIMIT, async {
        loop {
            // A Windows connect started before listen can outlive the entire startup.
            sleep(Duration::from_millis(100)).await;
            if let Some(status) = child.try_wait().unwrap() {
                panic!("Blood host exited during startup: {status}");
            }
            if let Ok(Ok(_)) = timeout(Duration::from_millis(300), TcpStream::connect(addr)).await {
                break;
            }
        }
    })
    .await;
    if ready.is_err() {
        child.kill().await.unwrap();
        panic!("Blood host did not listen on {addr}");
    }
    (child, addr)
}

struct Relay {
    child: Child,
    output: Lines<BufReader<ChildStdout>>,
    serial: usize,
    events: usize,
}

impl Relay {
    fn start(addr: SocketAddr, home: &Path) -> Self {
        assert_eq!(addr.ip(), Ipv4Addr::LOCALHOST);
        let mut child = blood("LOKI_COMPAT_LINK", home)
            .arg("--link")
            .env("LOKI_BLOOD_URL", format!("ws://{addr}/v1/ws"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start Blood relay");
        let output = BufReader::new(child.stdout.take().unwrap()).lines();
        Self {
            child,
            output,
            serial: 0,
            events: 0,
        }
    }

    async fn receive(&mut self, id: &str) -> Reply {
        loop {
            let line = self
                .output
                .next_line()
                .await
                .unwrap()
                .unwrap_or_else(|| panic!("relay closed waiting for {id}"));
            let frame: ServerEnvelope = serde_json::from_str(&line)
                .unwrap_or_else(|e| panic!("invalid v1 reply waiting for {id}: {e}"));
            assert_eq!(frame.v, 1);
            // Rust also broadcasts mutations. They cannot satisfy an outstanding request.
            if frame.request_id.is_none()
                && matches!(
                    frame.message,
                    Reply::ConversationChanged { .. } | Reply::ConversationRemoved { .. }
                )
            {
                self.events += 1;
                continue;
            }
            assert_eq!(frame.request_id.as_deref(), Some(id));
            return frame.message;
        }
    }

    async fn ask(&mut self, message: Request) -> (Reply, Duration) {
        self.serial += 1;
        let id = format!("req-{:03}", self.serial);
        let mut bytes = serde_json::to_vec(&ClientEnvelope {
            v: 1,
            request_id: Some(id.clone()),
            message,
        })
        .unwrap();
        bytes.push(b'\n');
        timeout(LIMIT, async {
            // End-to-end through stdio, relay and loopback, including v1 response decoding.
            let start = Instant::now();
            self.child
                .stdin
                .as_mut()
                .unwrap()
                .write_all(&bytes)
                .await
                .unwrap();
            let reply = self.receive(&id).await;
            (reply, start.elapsed())
        })
        .await
        .unwrap_or_else(|_| panic!("timeout waiting for {id}"))
    }

    async fn empty_list(&mut self) -> Duration {
        let (reply, elapsed) = self.ask(Request::ConversationList).await;
        assert_eq!(reply, Reply::ConversationList { items: vec![] });
        elapsed
    }
}

async fn exercise(label: &str, addr: SocketAddr, owner_expected: bool) {
    let home = tempfile::tempdir().unwrap();
    let mut relay = Relay::start(addr, home.path());
    let welcome = timeout(LIMIT, relay.receive("hello"))
        .await
        .expect("timeout waiting for welcome");
    let Reply::Welcome {
        host_name,
        device_name,
        owner,
        can_configure,
        ..
    } = welcome
    else {
        panic!("{label}: expected welcome");
    };
    assert!(!host_name.is_empty());
    assert_eq!(device_name, "LOKI Blood");
    assert_eq!(owner, owner_expected);
    assert!(!can_configure);

    for _ in 0..WARMUP {
        relay.empty_list().await;
    }
    let mut samples = [Duration::ZERO; SAMPLES];
    for sample in &mut samples {
        *sample = relay.empty_list().await;
    }

    let (created, _) = relay.ask(Request::ConversationCreate).await;
    let Reply::ConversationChanged { conversation } = created else {
        panic!("{label}: expected conversation.changed, got {created:?}");
    };
    let id = conversation.id.clone();
    assert!(!id.is_empty() && conversation.title.is_empty());
    assert_eq!(
        relay.ask(Request::ConversationList).await.0,
        Reply::ConversationList {
            items: vec![conversation.clone()]
        }
    );
    let open = Request::ConversationOpen { id: id.clone() };
    assert_eq!(
        relay.ask(open.clone()).await.0,
        Reply::ConversationSnapshot {
            conversation,
            turns: vec![],
            trusted_ms: None,
            files_ms: None,
        }
    );
    assert_eq!(
        relay.ask(Request::ConversationDelete { id }).await.0,
        Reply::Ok
    );
    relay.empty_list().await;
    let (missing, _) = relay.ask(open).await;
    assert!(
        matches!(&missing, Reply::Error { code, .. } if code == "not_found"),
        "{label}: reopening deleted conversation returned {missing:?}"
    );
    // Child::wait closes stdin, letting the relay send its normal WebSocket close.
    let status = timeout(LIMIT, relay.child.wait())
        .await
        .expect("relay did not exit")
        .unwrap();
    assert!(status.success(), "relay exited with {status}");

    samples.sort_unstable();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    println!(
        "{label} welcome owner={owner}, list/create/open/delete + not_found OK, {} broadcasts, \
         empty conversation.list warmup={WARMUP} n={SAMPLES} ms min={:.3} p50={:.3} p95={:.3} max={:.3}",
        relay.events,
        ms(samples[0]),
        ms(samples[SAMPLES / 2]),
        ms(samples[(95 * SAMPLES).div_ceil(100) - 1]),
        ms(samples[SAMPLES - 1]),
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn compatibility() {
    assert_eq!(env!("CARGO_PKG_VERSION"), "0.3.24");
    let rust_home = tempfile::tempdir().unwrap();
    let host = reference(rust_home.path()).await;
    // The fixed token authenticates the Rust embedded owner and a Blood remote client.
    let task = tokio::spawn(exercise("Rust 0.3.24", host.address(), true)).await;
    host.stop().await;
    task.unwrap();

    let blood_home = tempfile::tempdir().unwrap();
    let (mut host, addr) = serve(blood_home.path()).await;
    let task = tokio::spawn(exercise("Blood", addr, false)).await;
    host.kill().await.unwrap();
    task.unwrap();
}
