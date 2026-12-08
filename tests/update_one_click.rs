//! The one-click update, end to end with the real program as a separate process: the admin sees "update
//! available", clicks once (the install route), the file is swapped, the restart route starts the new build,
//! and a new build that keeps failing is swapped back. Only GitHub is a stand-in (a local release server).
#![cfg(unix)]

use ergon_rs::update::{asset_name, sha256_hex};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Always as long as this build's version: the new build is this binary with its version text patched.
static NEXT: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| format!("{}.0.0", "9".repeat(VERSION.len().saturating_sub(4))));

/// The real program without debug info (a test build is larger than an update may be).
fn real_build() -> PathBuf {
    let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ergon-stripped-{}", std::process::id()));
    std::fs::copy(env!("CARGO_BIN_EXE_ergon"), &p).unwrap();
    assert!(Command::new("strip").arg(&p).status().unwrap().success(), "strip is needed to shrink the test build");
    p
}

/// The real program with its version text replaced, so it is a genuine newer build of itself.
fn newer_build(real: &Path) -> Vec<u8> {
    assert_eq!(VERSION.len(), NEXT.len(), "patching needs same-length versions; adjust NEXT");
    let mut b = std::fs::read(real).unwrap();
    let (from, to) = (VERSION.as_bytes(), NEXT.as_bytes());
    let mut i = 0;
    while i + from.len() <= b.len() {
        if &b[i..i + from.len()] == from {
            b[i..i + from.len()].copy_from_slice(to);
            i += from.len();
        } else {
            i += 1;
        }
    }
    b
}

fn release_server(payload: Vec<u8>) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let name = asset_name("ergon");
    let sums = format!("{}  {name}\n", sha256_hex(&payload));
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let mut buf = [0u8; 2048];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
            let (ct, body): (&str, Vec<u8>) = if path.ends_with("/releases/latest") {
                let rel = json!({"tag_name": format!("v{}", *NEXT), "body": "Fixes", "html_url": "https://github.com/x/y/releases/tag/v99",
                    "assets": [{"name": name, "browser_download_url": format!("http://127.0.0.1:{port}/dl/bin"), "size": payload.len()},
                               {"name": "SHA256SUMS", "browser_download_url": format!("http://127.0.0.1:{port}/dl/sums")}]});
                ("application/json", rel.to_string().into_bytes())
            } else if path == "/dl/bin" {
                ("application/octet-stream", payload.clone())
            } else if path == "/dl/sums" {
                ("text/plain", sums.clone().into_bytes())
            } else {
                let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                continue;
            };
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
            let _ = s.write_all(&body);
        }
    });
    port
}

fn call(port: u16, method: &str, path: &str) -> (u16, Value) {
    let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) else { return (0, Value::Null) };
    s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    let _ = s.write_all(format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}").as_bytes());
    let mut raw = Vec::new();
    let _ = s.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw).to_string();
    let Some((head, body)) = text.split_once("\r\n\r\n") else { return (0, Value::Null) };
    (head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0), serde_json::from_str(body).unwrap_or(Value::Null))
}

fn wait_for(secs: u64, mut f: impl FnMut() -> bool) -> bool {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(secs) {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    false
}

struct Proc(Child);
impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Box_ {
    dir: PathBuf,
    port: u16,
    api: u16,
}

impl Box_ {
    fn new(tag: &str, api: u16, real: &Path) -> Box_ {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("oneclick-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("home")).unwrap();
        std::fs::copy(real, dir.join("ergon")).unwrap();
        let port = (19300..19900).find(|p| TcpStream::connect(("127.0.0.1", *p)).is_err()).unwrap();
        Box_ { dir, port, api }
    }
    fn start(&self, extra: &[&str]) -> Proc {
        let log = std::fs::OpenOptions::new().create(true).append(true).open(self.dir.join("log.txt")).unwrap();
        let mut c = Command::new(self.dir.join("ergon"));
        c.env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.dir.join("home"))
            .env("ERGON_NO_OPEN", "1")
            .env("ERGON_DISABLE_SCHEDULER", "1")
            .env("ERGON_MODEL_BASE_URL", "http://127.0.0.1:1")
            .env("ERGON_ALLOW_TEST_CRASH", "1")
            .env("ERGON_UPDATE_MODE", "notify")
            .env("ERGON_UPDATE_API", format!("http://127.0.0.1:{}", self.api))
            .env("ERGON_UPDATE_REPO", "test/release")
            .env("ERGON_UPDATE_ALLOW_UNSIGNED", "1")
            .env("ERGON_UPDATE_DEV", "1")
            .args(["--no-open", "--port", &self.port.to_string(), "--data"])
            .arg(self.dir.join("data"))
            .args(extra)
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log);
        for _ in 0..40 {
            match c.spawn() {
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => std::thread::sleep(Duration::from_millis(25)),
                r => return Proc(r.unwrap()),
            }
        }
        Proc(c.spawn().unwrap())
    }
    fn record(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.dir.join("ergon.update.json")).unwrap_or_default()).unwrap_or(Value::Null)
    }
    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("log.txt")).unwrap_or_default()
    }
}

#[test]
fn one_click_update_swaps_restarts_into_the_new_build_confirms_it_and_a_failing_build_is_swapped_back() {
    let real = real_build();
    let new = newer_build(&real);
    let original = std::fs::read(&real).unwrap();
    let b = Box_::new("chain", release_server(new.clone()), &real);
    let first = b.start(&[]);
    assert!(wait_for(30, || call(b.port, "GET", "/api/update").0 == 200), "never listened:\n{}", b.log());

    // The admin sees that an update is available...
    let (st, seen) = call(b.port, "POST", "/api/update/check");
    assert_eq!(st, 200, "{seen}");
    assert_eq!((seen["available"].clone(), seen["latest"].clone()), (json!(true), json!(*NEXT)), "{seen}");
    // ...and clicks once.
    let (st, done) = call(b.port, "POST", "/api/update/install");
    assert_eq!(st, 200, "{done}");
    assert_eq!(done["installed"], json!(*NEXT));
    assert_eq!(std::fs::read(b.dir.join("ergon")).unwrap(), new, "the file was swapped");
    assert_eq!(std::fs::read(b.dir.join("ergon.prev")).unwrap(), original, "the old build is kept beside it");
    assert_eq!(b.record()["trial"]["version"], json!(*NEXT));
    // Still serving the old build until the restart.
    assert_eq!(call(b.port, "GET", "/api/update").0, 200);

    // The restart starts the new build in the same process; it answers and confirms itself.
    assert_eq!(call(b.port, "POST", "/api/update/restart").1["restarting"], json!(true));
    assert!(wait_for(60, || call(b.port, "GET", "/api/update").1["current"] == json!(*NEXT)), "new build never answered:\n{}", b.log());
    assert!(wait_for(90, || b.record()["trial"].is_null()), "never confirmed: {}\n{}", b.record(), b.log());
    assert_eq!(b.record()["undone"], Value::Null);
    drop(first);

    // A build that keeps failing is swapped back to the one kept beside it, and that one serves again.
    // (Stopped, then started the way a service manager would, twice with the fault switched on.)
    let b2 = Box_::new("rollback", release_server(new.clone()), &real);
    let mut old = b2.start(&[]);
    assert!(wait_for(30, || call(b2.port, "GET", "/api/update").0 == 200), "{}", b2.log());
    assert_eq!(call(b2.port, "POST", "/api/update/check").1["available"], json!(true));
    assert_eq!(call(b2.port, "POST", "/api/update/install").0, 200);
    let _ = old.0.kill();
    let _ = old.0.wait();
    assert!(!b2.start(&["--test-crash"]).0.wait().unwrap().success());
    assert_eq!(std::fs::read(b2.dir.join("ergon")).unwrap(), new, "one failed start is not yet enough");
    let _back = b2.start(&[]);
    assert!(wait_for(60, || std::fs::read(b2.dir.join("ergon")).map(|f| f == original).unwrap_or(false)), "never swapped back:\n{}", b2.log());
    assert!(wait_for(60, || call(b2.port, "GET", "/api/update").0 == 200), "the old build does not serve:\n{}", b2.log());
    assert_eq!(b2.record()["undone"], json!(*NEXT), "{}", b2.record());
    let _ = std::fs::remove_file(&real);
    let _ = std::fs::remove_dir_all(&b.dir);
    let _ = std::fs::remove_dir_all(&b2.dir);
}
