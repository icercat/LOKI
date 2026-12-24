//! Two processes, as people have them: one is the host, the other asks.

use std::{
    fs,
    path::Path,
    process::{Child, Command, Output, Stdio},
    time::{Duration, Instant},
};

fn server(data_dir: &Path, arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_loki-server"));
    command
        .arg("--data-dir")
        .arg(data_dir)
        .args(arguments)
        .env_remove("LOKI_LISTEN")
        .stdin(Stdio::null());
    command
}

fn ask(data_dir: &Path, arguments: &[&str]) -> Output {
    server(data_dir, arguments).output().unwrap()
}

fn said(output: &Output) -> String {
    let all = [output.stdout.as_slice(), output.stderr.as_slice()].concat();
    String::from_utf8_lossy(&all).into_owned()
}

/// Ends with the test, whatever becomes of it.
struct Host(Child);

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Host {
    fn start(data_dir: &Path) -> Self {
        let log = data_dir.join("server.log").display().to_string();
        let host = Self(
            server(data_dir, &["run", "--log", &log])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let begun = Instant::now();
        while !said(&ask(data_dir, &["status"])).contains("address: ") {
            let log = || fs::read_to_string(data_dir.join("server.log")).unwrap_or_default();
            assert!(
                begun.elapsed() < Duration::from_secs(20),
                "it never started: {}",
                log()
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        host
    }
}

/// A folder whose host takes any free port.
fn folder() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let set = ask(
        folder.path(),
        &["config", "set", "server.listen", "127.0.0.1:0"],
    );
    assert!(set.status.success(), "{}", said(&set));
    folder
}

#[test]
fn a_host_starts_anew_and_ends_when_another_process_asks() {
    let folder = folder();
    let folder = folder.path();
    let mut host = Host::start(folder);
    let status = said(&ask(folder, &["status"]));
    assert!(status.contains("running: yes"), "{status}");
    assert!(status.contains("model: scripted"), "{status}");

    let set = said(&ask(folder, &["config", "set", "memory.kind", "off"]));
    assert!(set.contains("loki-server restart"), "{set}");
    assert!(said(&ask(folder, &["status"])).contains("changed since the start"));
    let restart = ask(folder, &["restart"]);
    assert!(restart.status.success(), "{}", said(&restart));
    let status = said(&ask(folder, &["status"]));
    assert!(status.contains("memory: off"), "{status}");
    assert!(!status.contains("changed since"), "{status}");
    assert!(
        host.0.try_wait().unwrap().is_none(),
        "it is the same process"
    );

    let second = ask(folder, &["run"]);
    assert!(said(&second).contains("another Loki"), "{}", said(&second));

    let stop = ask(folder, &["stop"]);
    assert!(stop.status.success(), "{}", said(&stop));
    assert!(host.0.wait().unwrap().success());
    assert!(said(&ask(folder, &["status"])).contains("running: no"));
    let again = ask(folder, &["restart"]);
    assert!(!again.status.success() && said(&again).contains("not running"));
}

#[test]
fn a_bad_config_does_not_take_the_host_down() {
    let folder = folder();
    let folder = folder.path();
    let _host = Host::start(folder);
    let path = folder.join("config.toml");
    let good = fs::read_to_string(&path).unwrap();
    for bad in [
        good.replace("kind = \"scripted\"", "kind = \"magic\""),
        "[server".into(),
    ] {
        fs::write(&path, bad).unwrap();
        let restart = ask(folder, &["restart"]);
        assert!(!restart.status.success());
        assert!(
            said(&restart).contains("settings from before"),
            "{}",
            said(&restart)
        );
        let status = said(&ask(folder, &["status"]));
        assert!(status.contains("running: yes") && status.contains("problem: "));
    }
    fs::write(&path, &good).unwrap();
    assert!(ask(folder, &["restart"]).status.success());
    let log = fs::read_to_string(folder.join("server.log")).unwrap();
    assert!(log.contains("not started anew"), "{log}");
}

#[test]
fn a_host_that_lost_its_port_waits_for_the_next_request() {
    let folder = folder();
    let folder = folder.path();
    let _host = Host::start(folder);
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = taken.local_addr().unwrap().to_string();
    let set = |address: &str| ask(folder, &["config", "set", "server.listen", address]);
    assert!(set(&address).status.success());
    let restart = said(&ask(folder, &["restart"]));
    assert!(restart.contains("cannot listen"), "{restart}");
    assert!(said(&ask(folder, &["status"])).contains("problem: cannot listen"));
    set("127.0.0.1:0");
    assert!(ask(folder, &["restart"]).status.success());
    assert!(said(&ask(folder, &["status"])).contains("running: yes"));
}

#[test]
fn nobody_is_asked_anything_without_a_terminal() {
    let folder = tempfile::tempdir().unwrap();
    let status = said(&ask(folder.path(), &["status"]));
    assert!(status.contains("Not set up yet"), "{status}");
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    let setup = ask(folder.path(), &["setup"]);
    assert!(!setup.status.success() && said(&setup).contains("needs a terminal"));

    // Without a command it goes straight on to the host.
    let mut host = Host(
        server(folder.path(), &[])
            .env("LOKI_LISTEN", "127.0.0.1:0")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let begun = Instant::now();
    while !folder.path().join("loki.db").exists() {
        assert!(host.0.try_wait().unwrap().is_none(), "it ended");
        assert!(begun.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn keys_stay_out_of_the_config_and_the_answer() {
    let folder = tempfile::tempdir().unwrap();
    let set = ask(
        folder.path(),
        &["config", "set", "model.api_key", "sk-hidden"],
    );
    assert!(!set.status.success());
    let said = said(&set);
    assert!(
        said.contains("LOKI_MODEL_API_KEY") && !said.contains("sk-hidden"),
        "{said}"
    );
}
