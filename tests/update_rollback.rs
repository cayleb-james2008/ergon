//! A bad update undoes itself: the real program, started the way an update
//! leaves it, with the program it replaced kept beside it.
#![cfg(unix)]

use serde_json::{json, Value};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// An install folder holding the real program as the "new" version, and a small
/// script as the "previous" one, which records that it was run.
struct Install {
    dir: PathBuf,
    port: u16,
    /// Extra environment for the server.
    env: Vec<(&'static str, &'static str)>,
}

impl Install {
    /// `slot` keeps the tests' port ranges apart when they run side by side.
    fn new(name: &str, slot: u16) -> Install {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("rollback-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("home")).unwrap();
        std::fs::copy(env!("CARGO_BIN_EXE_ergon"), dir.join("ergon")).unwrap();
        let previous = format!("#!/bin/sh\necho \"previous program ran: $*\" > '{}/ran.txt'\n", dir.display());
        std::fs::write(dir.join("ergon.prev"), previous).unwrap();
        std::fs::set_permissions(dir.join("ergon.prev"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let record = json!({"trial": {"version": VERSION, "from": "0.0.1", "starts": 0}, "undone": null});
        std::fs::write(dir.join("ergon.update.json"), record.to_string()).unwrap();
        let first = 18400 + slot * 100 + (std::process::id() % 50) as u16;
        let port = (first..first + 50)
            .find(|p| TcpListener::bind(("127.0.0.1", *p)).is_ok() && !taken(*p))
            .expect("a free port");
        Install { dir, port, env: Vec::new() }
    }

    fn command(&self, extra: &[&str]) -> Command {
        let log = std::fs::OpenOptions::new().create(true).append(true).open(self.dir.join("log.txt")).unwrap();
        let mut c = Command::new(self.dir.join("ergon"));
        c.env_clear()
            .envs(self.env.iter().copied())
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.dir.join("home"))
            .env("ERGON_NO_OPEN", "1")
            .env("ERGON_UPDATE_MODE", "off")
            .env("ERGON_DISABLE_SCHEDULER", "1")
            .env("ERGON_MODEL_BASE_URL", "http://127.0.0.1:1")
            .env("ERGON_ALLOW_TEST_CRASH", "1")
            .args(["--no-open", "--port", &self.port.to_string(), "--data"])
            .arg(self.dir.join("data"))
            .args(extra)
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log);
        c
    }

    fn record(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.dir.join("ergon.update.json")).unwrap_or_default()).unwrap_or(Value::Null)
    }

    fn still_the_new_program(&self) -> bool {
        std::fs::metadata(self.dir.join("ergon")).unwrap().len() == std::fs::metadata(env!("CARGO_BIN_EXE_ergon")).unwrap().len()
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("log.txt")).unwrap_or_default()
    }

    /// Starts it and waits for it to end on its own. One that keeps running is
    /// stopped and fails the test, so a missing swap back never hangs the run.
    fn runs_to_the_end(&self, extra: &[&str]) -> std::process::ExitStatus {
        let mut running = Running(start(self.command(extra)));
        wait_for(Duration::from_secs(30), || running.0.try_wait().unwrap().is_some()).unwrap_or_else(|| panic!("still running:\n{}", self.log()));
        running.0.wait().unwrap()
    }

    /// Starts the server and waits until it accepts connections.
    fn serve(&self, extra: &[&str]) -> Running {
        let running = Running(start(self.command(extra)));
        wait_for(Duration::from_secs(30), || taken(self.port)).unwrap_or_else(|| panic!("never listened:\n{}", self.log()));
        running
    }
}

/// A fork elsewhere in this test process can hold the freshly copied program
/// open for a moment ("Text file busy"), so that one error is retried.
fn start(mut command: Command) -> Child {
    for _ in 0..40 {
        match command.spawn() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => std::thread::sleep(Duration::from_millis(25)),
            started => return started.unwrap(),
        }
    }
    command.spawn().unwrap()
}

fn taken(port: u16) -> bool {
    TcpStream::connect(("127.0.0.1", port)).is_ok()
}

fn wait_for(limit: Duration, mut done: impl FnMut() -> bool) -> Option<()> {
    let start = Instant::now();
    while start.elapsed() < limit {
        if done() {
            return Some(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

/// Whether any file under `dir` contains `text`.
fn mentions(dir: &Path, text: &str) -> bool {
    std::fs::read_dir(dir).into_iter().flatten().flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() {
            return mentions(&path, text);
        }
        std::fs::read(&path).is_ok_and(|bytes| bytes.windows(text.len()).any(|w| w == text.as_bytes()))
    })
}

/// A server this test started; it is only ever signalled by its own process id.
struct Running(Child);

impl Running {
    fn stop(&mut self) {
        // SAFETY: signals the child this test spawned and still owns.
        unsafe { libc::kill(self.0.id() as libc::pid_t, libc::SIGTERM) };
        wait_for(Duration::from_secs(30), || self.0.try_wait().unwrap().is_some()).expect("stops when asked");
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn a_new_version_that_crashes_while_starting_is_swapped_back_on_the_next_start() {
    let i = Install::new("crash", 0);
    let first = i.runs_to_the_end(&["--test-crash"]);
    assert!(!first.success(), "the new version crashed");
    assert!(i.still_the_new_program(), "one failed start is not yet enough to know");
    let second = i.runs_to_the_end(&[]);
    let ran = std::fs::read_to_string(i.dir.join("ran.txt")).unwrap_or_else(|_| panic!("the previous program never ran ({second}):\n{}", i.log()));
    assert!(ran.contains(&format!("--port {}", i.port)), "started the same way: {ran}");
    assert!(std::fs::read(i.dir.join("ergon")).unwrap().starts_with(b"#!/bin/sh"), "the previous program is back in place");
    assert_eq!(i.record()["undone"], json!(VERSION));
    assert_eq!(i.record()["trial"], Value::Null);
}

#[test]
fn a_new_version_that_answers_is_kept_with_the_previous_one_beside_it() {
    let i = Install::new("healthy", 1);
    let mut server = i.serve(&[]);
    wait_for(Duration::from_secs(60), || i.record()["trial"].is_null()).unwrap_or_else(|| panic!("never confirmed: {}\n{}", i.record(), i.log()));
    assert!(i.still_the_new_program());
    assert!(i.dir.join("ergon.prev").exists());
    assert_eq!(i.record()["undone"], Value::Null);
    server.stop();
}

#[test]
fn a_hub_with_https_confirms_the_new_version_too() {
    let i = Install::new("tls", 2);
    let mut server = i.serve(&["--tls"]);
    wait_for(Duration::from_secs(60), || i.record()["trial"].is_null()).unwrap_or_else(|| panic!("never confirmed: {}\n{}", i.record(), i.log()));
    server.stop();
}

/// With sign-in off, a gated hub refuses a request that lacks the gate header
/// and records it. The self-check must neither undo the update nor raise that.
#[test]
fn a_gated_hub_confirms_the_new_version_without_raising_an_alarm() {
    let mut i = Install::new("gated", 5);
    i.env.push(("ERGON_GATE_TOKEN", "rollback-test-gate"));
    let mut server = i.serve(&[]);
    wait_for(Duration::from_secs(60), || i.record()["trial"].is_null()).unwrap_or_else(|| panic!("never confirmed: {}\n{}", i.record(), i.log()));
    assert!(i.still_the_new_program());
    server.stop();
    assert!(!mentions(&i.dir.join("data"), "AU1-GATE"), "the self-check was recorded as a refused request");
}

#[test]
fn being_stopped_before_it_was_confirmed_is_not_held_against_it() {
    let i = Install::new("stopped", 3);
    let mut server = i.serve(&[]);
    assert_eq!(i.record()["trial"]["starts"], json!(1), "on trial: {}", i.record());
    server.stop();
    assert_eq!(i.record()["trial"]["starts"], json!(0), "{}", i.log());
    assert!(i.still_the_new_program());
}

/// A hub started before its network is up cannot open its address yet.
#[test]
fn an_address_that_cannot_be_opened_is_not_held_against_the_new_version() {
    let i = Install::new("noaddress", 6);
    for _ in 0..2 {
        // 192.0.2.1 is reserved for documentation, so no machine has it.
        assert!(!i.runs_to_the_end(&["--host", "192.0.2.1"]).success(), "{}", i.log());
    }
    assert!(i.still_the_new_program(), "{}", i.log());
    assert!(!i.dir.join("ran.txt").exists());
    assert_eq!(i.record()["trial"]["starts"], json!(0), "{}", i.log());
}

#[test]
fn opening_ergon_again_while_it_is_on_trial_undoes_nothing() {
    let i = Install::new("twice", 4);
    let mut server = i.serve(&[]);
    let again = i.runs_to_the_end(&[]);
    assert!(!again.success(), "the port is already in use");
    assert!(i.still_the_new_program(), "{}", i.log());
    assert!(!i.dir.join("ran.txt").exists());
    assert_eq!(i.record()["trial"]["starts"], json!(1));
    server.stop();
}
