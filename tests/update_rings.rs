//! Updating every company PC in safe rings, end to end.
//!
//! Real: the box's duty, its tunnel, five node agents, and five real Ergon programs (one per PC, each its own
//! process with its own data folder and port, restarted by a stand-in service manager the way Windows and
//! systemd do). The update goes through each PC's own install and restart, so the kept copy of the old
//! version, the health check and the swap-back are the real ones. Only GitHub is a stand-in (a local feed).
//!
//! What it shows: the administrator's PC and a named pilot take a version first; the other three wait until
//! the first ring has run it cleanly, then go two at a time; a version that crashes on the first ring is put
//! back by each PC itself, stops everyone else, raises exactly one card, and goes ahead only on a plain yes;
//! pausing holds everything; a newer good version takes over from a stopped one.
#![cfg(unix)]

use ergon_rs::auth::AuthStore;
use ergon_rs::library::Library;
use ergon_rs::update::{asset_name, sha256_hex};
use ergon_rs::{desktop_control, it_desk, it_duties, records, remote_tunnel, sse, update_rings, Config, PeopleState, Person};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Tests here change the process's environment, so they take turns.
static ENV: Mutex<()> = Mutex::new(());

/// A version as long as this build's own (the real program is patched in place to become a newer one).
fn ver(n: u8) -> String {
    format!("99.{n}{}.0", "0".repeat(VERSION.len().saturating_sub(6)))
}

fn patched(real: &Path, version: &str) -> Vec<u8> {
    assert_eq!(VERSION.len(), version.len(), "patching needs same-length versions");
    let mut b = std::fs::read(real).unwrap();
    let (from, to) = (VERSION.as_bytes(), version.as_bytes());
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

fn tmp_root(tag: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("rings-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The real program without debug info (a test build is larger than an update may be).
fn real_build(root: &Path) -> PathBuf {
    let p = root.join("ergon-real");
    std::fs::copy(env!("CARGO_BIN_EXE_ergon"), &p).unwrap();
    assert!(Command::new("strip").arg(&p).status().unwrap().success(), "strip is needed to shrink the test build");
    p
}

// ---------------------------------------------------------------------------------------------- the release feed

/// The newest release: its version and its program.
type Release = Option<(String, Vec<u8>)>;

/// GitHub's stand-in. `publish` changes what is the newest release.
struct Feed {
    port: u16,
    now: Arc<Mutex<Release>>,
}

impl Feed {
    fn new() -> Feed {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let now: Arc<Mutex<Release>> = Arc::default();
        let seen = now.clone();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { continue };
                let release = seen.lock().unwrap().clone();
                let mut buf = [0u8; 2048];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
                let name = asset_name("ergon");
                let Some((version, payload)) = release else {
                    let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    continue;
                };
                let (ct, body): (&str, Vec<u8>) = if path.ends_with("/releases/latest") {
                    let rel = json!({"tag_name": format!("v{version}"), "body": "Fixes", "html_url": "https://github.com/x/y/releases/tag/v99",
                        "assets": [{"name": name, "browser_download_url": format!("http://127.0.0.1:{port}/dl/bin"), "size": payload.len()},
                                   {"name": "SHA256SUMS", "browser_download_url": format!("http://127.0.0.1:{port}/dl/sums")}]});
                    ("application/json", rel.to_string().into_bytes())
                } else if path == "/dl/bin" {
                    ("application/octet-stream", payload)
                } else if path == "/dl/sums" {
                    ("text/plain", format!("{}  {name}\n", sha256_hex(&payload)).into_bytes())
                } else {
                    let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    continue;
                };
                let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
                let _ = s.write_all(&body);
            }
        });
        Feed { port, now }
    }

    fn publish(&self, version: &str, payload: Vec<u8>) {
        *self.now.lock().unwrap() = Some((version.to_string(), payload));
    }
}

fn call(port: u16, method: &str, path: &str) -> (u16, Value) {
    let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) else { return (0, Value::Null) };
    s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    let _ = s.write_all(format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}").as_bytes());
    let mut raw = Vec::new();
    let _ = s.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw).to_string();
    let Some((head, body)) = text.split_once("\r\n\r\n") else { return (0, Value::Null) };
    (head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0), serde_json::from_str(body).unwrap_or(Value::Null))
}

// ----------------------------------------------------------------------------------------------------- one PC

/// Keeps a program running the way a service manager does: starts it again whenever it ends.
/// `stop_now` is a crash: the program is ended when it says so.
fn keep_running(stop: Arc<AtomicBool>, slot: Arc<Mutex<Option<Child>>>, stop_now: impl Fn() -> bool + Send + 'static, make: impl Fn() -> Command + Send + 'static) {
    std::thread::spawn(move || {
        while !stop.load(Ordering::Acquire) {
            let mut cmd = make();
            let started = (0..40).find_map(|_| match cmd.spawn() {
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                    std::thread::sleep(Duration::from_millis(25));
                    None
                }
                r => Some(r),
            });
            let Some(Ok(ch)) = started else { return };
            *slot.lock().unwrap() = Some(ch);
            while !stop.load(Ordering::Acquire) && slot.lock().unwrap().as_mut().is_some_and(|c| c.try_wait().ok().flatten().is_none()) {
                if stop_now() {
                    let _ = slot.lock().unwrap().as_mut().map(|c| c.kill());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    });
}

/// The build named in `crash-on` is a bad release. `None`: it is not on trial in this PC; else whether it has started yet.
fn bad_trial(dir: &Path, crash_on: &Path) -> Option<bool> {
    let bad = std::fs::read_to_string(crash_on).unwrap_or_default();
    let record: Value = serde_json::from_slice(&std::fs::read(dir.join("ergon.update.json")).unwrap_or_default()).unwrap_or(Value::Null);
    let trial = &record["trial"];
    (!bad.trim().is_empty() && trial["version"] == json!(bad.trim())).then(|| trial["starts"].as_u64().unwrap_or(0) > 0)
}

/// A company PC: its own Ergon and its node agent, two real processes sharing one data folder.
struct Pc {
    name: String,
    id: String,
    dir: PathBuf,
    port: u16,
    stop: Arc<AtomicBool>,
    procs: [Arc<Mutex<Option<Child>>>; 2],
}

impl Pc {
    fn start(c: &Company, hub: std::net::SocketAddr, owner: &str, name: &str, real: &Path, feed: &Feed) -> Pc {
        let dir = c.root.join(name);
        std::fs::create_dir_all(dir.join("data")).unwrap();
        std::fs::create_dir_all(dir.join("home")).unwrap();
        std::fs::copy(real, dir.join("ergon")).unwrap();
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        // What the installer writes, and the node agent reads to find this PC's own Ergon.
        std::fs::write(dir.join("data/ergon.env"), format!("ERGON_PORT={port}\n")).unwrap();
        c.logs.lock().unwrap().push(dir.join("log.txt"));
        let stop = Arc::new(AtomicBool::new(false));
        let procs: [Arc<Mutex<Option<Child>>>; 2] = Default::default();
        let log = |dir: &Path| std::fs::OpenOptions::new().create(true).append(true).open(dir.join("log.txt")).unwrap();

        let (d, api, crash_on) = (dir.clone(), feed.port, c.root.join("crash-on"));
        // A bad release: the new build dies once, after it has started and before it answers, like a crash on start.
        let (d2, killed) = (d.clone(), Arc::new(AtomicBool::new(false)));
        keep_running(stop.clone(), procs[0].clone(), move || match bad_trial(&d2, &crash_on) {
            Some(true) => !killed.swap(true, Ordering::AcqRel),
            Some(false) => false,
            None => {
                killed.store(false, Ordering::Release);
                false
            }
        }, move || {
            let mut cmd = Command::new(d.join("ergon"));
            cmd.env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", d.join("home"))
                .env("ERGON_NO_OPEN", "1")
                .env("ERGON_DISABLE_SCHEDULER", "1")
                .env("ERGON_MODEL_BASE_URL", "http://127.0.0.1:1")
                .env("ERGON_UPDATE_MODE", "notify")
                .env("ERGON_UPDATE_API", format!("http://127.0.0.1:{api}"))
                .env("ERGON_UPDATE_REPO", "test/release")
                .env("ERGON_UPDATE_ALLOW_UNSIGNED", "1")
                .env("ERGON_UPDATE_DEV", "1")
                .args(["--no-open", "--port", &port.to_string(), "--data"])
                .arg(d.join("data"))
                .stdin(Stdio::null())
                .stdout(log(&d))
                .stderr(log(&d));
            cmd
        });

        // The node agent: paired to the box, connected over the real tunnel, kept running.
        let tok = desktop_control::mint_pair_token(&c.cfg.data_dir, owner, &c.admin.id, name, None).unwrap();
        let (pkcs8, public, cert) = remote_tunnel::generate_ed25519_and_cert(name).unwrap();
        let node = desktop_control::pair_node_with_keys(&c.cfg.data_dir, tok["token"].as_str().unwrap(), name, "linux", "x86_64", Some("sim"), Some(&public), None).unwrap();
        let ident = remote_tunnel::NodeIdentity { node_id: node.id.clone(), owner_person_id: owner.to_string(), name: name.into(), hub_url: format!("ws://{hub}"), hub_pubkey_hex: None, ed25519_pkcs8_hex: pkcs8, ed25519_pubkey_hex: public, device_cert_pem: cert, created_ms: records::now_millis() };
        ident.save(&dir.join("data")).unwrap();
        let d = dir.clone();
        keep_running(stop.clone(), procs[1].clone(), || false, move || {
            let mut cmd = Command::new(d.join("ergon"));
            cmd.env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", d.join("home"))
                .env("ERGON_DESKTOP_DRIVER", "sim")
                .env("ERGON_RING_POLL_SECS", "1")
                .args(["node-agent", "--hub", &format!("ws://{hub}"), "--e2ee", "--name"])
                .arg(d.file_name().unwrap())
                .arg("--data")
                .arg(d.join("data"))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(log(&d));
            cmd
        });
        Pc { name: name.into(), id: node.id, dir, port, stop, procs }
    }

    fn exe(&self) -> Vec<u8> {
        std::fs::read(self.dir.join("ergon")).unwrap_or_default()
    }

    /// What this PC's own Ergon says it is running, or "" while it restarts.
    fn running(&self) -> String {
        call(self.port, "GET", "/api/update").1["current"].as_str().unwrap_or("").to_string()
    }

    fn record(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.dir.join("ergon.update.json")).unwrap_or_default()).unwrap_or(Value::Null)
    }

    /// Its own six-hourly look at the newest release, now.
    fn look(&self) {
        let (st, _) = call(self.port, "POST", "/api/update/check");
        assert_eq!(st, 200, "{}", self.log());
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("log.txt")).unwrap_or_default()
    }
}

impl Drop for Pc {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for slot in &self.procs {
            if let Some(mut c) = slot.lock().unwrap().take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
    }
}

// ----------------------------------------------------------------------------------------------------- the box

struct Company {
    root: PathBuf,
    cfg: Config,
    auth: AuthStore,
    people: RwLock<PeopleState>,
    library: Library,
    admin: Person,
    notes: Mutex<Vec<(String, String)>>,
    /// Every PC's log file, shown when a wait runs out.
    logs: Mutex<Vec<PathBuf>>,
}

impl Company {
    fn new(root: &Path) -> Company {
        let cfg = Config {
            data_dir: root.join("box"),
            workspace_dir: root.join("box/workspace"),
            memory_path: root.join("box/memory.md"),
            model_base_url: "http://127.0.0.1:9/v1".into(),
            model_id: "offline".into(),
            api_key: None,
        };
        cfg.ensure_dirs().unwrap();
        let auth = AuthStore::load(&cfg.data_dir);
        let people = RwLock::new(PeopleState::load(&cfg));
        let user = auth.setup_initial_admin("ada", "AdminPassword123", Some("Ada Admin"), Some("ada@rings.example"), &people, &cfg).unwrap();
        let admin = Person { id: user.person_id, name: "Ada Admin".into(), role: "admin".into() };
        Company { library: Library::load(&cfg.data_dir), root: root.to_path_buf(), cfg, auth, people, admin, notes: Mutex::default(), logs: Mutex::default() }
    }

    fn admin_dir(&self) -> PathBuf {
        self.cfg.person_config(&self.admin).data_dir
    }

    fn it(&self) -> it_desk::Ctx<'_> {
        it_desk::Ctx { root: &self.cfg, auth: &self.auth, people: &self.people, library: &self.library, updater: None, tell: None }
    }

    /// One tick of the IT desk's duties, as the box's watch thread does every few minutes.
    fn tick(&self) {
        let ctx = it_duties::Ctx { root: &self.cfg, auth: &self.auth, people: &self.people };
        it_duties::run_due(&ctx, records::now_millis(), |_, title, body| self.notes.lock().unwrap().push((title.to_string(), body.to_string())));
    }

    /// Ticks (once a second, the real tick sped up) until `done` says so.
    fn drive(&self, what: &str, secs: u64, mut done: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(secs);
        loop {
            self.tick();
            if done() {
                return;
            }
            if Instant::now() >= end {
                for log in self.logs.lock().unwrap().iter() {
                    let text = std::fs::read_to_string(log).unwrap_or_default();
                    eprintln!("--- {}\n{}", log.display(), text.lines().rev().take(25).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n"));
                    let dir = log.parent().unwrap();
                    eprintln!("files: {:?}; record: {}", std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect::<Vec<_>>(), std::fs::read_to_string(dir.join("ergon.update.json")).unwrap_or_default());
                    for f in std::fs::read_dir(dir.join("data/logs")).into_iter().flatten().flatten() {
                        let t = std::fs::read_to_string(f.path()).unwrap_or_default();
                        eprintln!("  {}: {}", f.file_name().to_string_lossy(), t.lines().rev().take(8).collect::<Vec<_>>().join(" | "));
                    }
                }
                panic!("timed out waiting for {what}\n{}\n{:?}", self.state(), self.rows());
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    /// Ticks once a second for a while, with nothing to wait for.
    fn quiet(&self, secs: u64) {
        for _ in 0..secs {
            self.tick();
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    fn state(&self) -> Value {
        let p = ergon_rs::company_db::company_dir(&self.cfg.data_dir).join("update_rings.json");
        std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null)
    }

    fn rows(&self) -> Vec<Value> {
        update_rings::rows(&self.cfg.data_dir, records::now_millis(), &|id| id == self.admin.id)
    }

    fn row(&self, pc: &str) -> Value {
        self.rows().into_iter().find(|r| r["pc"] == pc).unwrap_or_else(|| panic!("no row for {pc}"))
    }

    fn cards(&self, kind: &str) -> Vec<Value> {
        records::load_decisions(&self.admin_dir()).into_iter().filter(|d| d["kind"] == kind && d["status"] == "pending").collect()
    }

    /// The administrator asks in plain words (the agent turns it into this), reads the card, and says yes.
    fn ask_and_say_yes(&self, input: Value) -> (Value, String) {
        let before = self.cards("it_change").len();
        it_desk::request(&self.it(), &self.admin.id, &self.admin_dir(), &input, "").unwrap();
        let cards = self.cards("it_change");
        assert_eq!(cards.len(), before + 1, "one card per ask");
        let card = cards.last().unwrap().clone();
        let cfg = self.cfg.person_config(&self.admin);
        let (decision, _) = records::resolve_decision(&cfg, card["id"].as_str().unwrap(), true).unwrap();
        let said = it_desk::settle(&self.it(), &self.admin.id, &decision, true);
        let _ = records::set_decision_outcome(&cfg.data_dir, card["id"].as_str().unwrap(), &said);
        (card, said)
    }
}

impl Drop for Company {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn wait(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(secs);
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(300));
    }
}

#[test]
fn five_pcs_update_in_rings_a_bad_version_stops_at_the_first_and_a_newer_good_one_takes_over() {
    let _g = ENV.lock().unwrap_or_else(|p| p.into_inner());
    for (k, v) in [("ERGON_RING_SOAK_SECS", "6"), ("ERGON_RING_BATCH", "2")] {
        std::env::set_var(k, v);
    }
    let root = tmp_root("rings");
    let real = real_build(&root);
    let (v1, v2, v3) = (ver(1), ver(2), ver(3));
    let (good1, good3) = (patched(&real, &v1), patched(&real, &v3));
    // Version 2 is a real build that cannot start: the PCs' service stand-in gives it the crash switch (see `crash-on`).
    let bad2 = patched(&real, &v2);
    let original = std::fs::read(&real).unwrap();

    let c = Company::new(&root);
    let feed = Feed::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hub_stop = Arc::new(AtomicBool::new(false));
    let _hub = remote_tunnel::start_standalone_tunnel_listener(listener, c.cfg.data_dir.clone(), Some(sse::RunEventBus::new()), hub_stop.clone());
    let sam = c.auth.create_user("sam", "Passw0rd-long-1", "member", Some("Sam Member"), Some("sam@rings.example"), &c.people, &c.cfg).unwrap();

    // Ada's own PC, and four people's PCs.
    let mut pcs = vec![Pc::start(&c, addr, &c.admin.id, "PC-A", &real, &feed)];
    for n in ["PC-B", "PC-C", "PC-D", "PC-E"] {
        pcs.push(Pc::start(&c, addr, &sam.person_id, n, &real, &feed));
    }
    let (a, b, rest) = (&pcs[0], &pcs[1], &pcs[2..]);
    wait("every PC to report", 120, || c.rows().iter().filter(|r| r["running"] == VERSION).count() == 5);
    assert!(c.rows().iter().all(|r| r["state"] == format!("up to date on {VERSION}")), "{:?}", c.rows());

    // ---- version 1 comes out ---------------------------------------------------------------------------------
    feed.publish(&v1, good1.clone());
    pcs.iter().for_each(Pc::look);
    wait("the box to hear of the new version", 60, || c.row("PC-C")["newest"] == json!(v1));
    assert_eq!((c.row("PC-A")["ring"].as_str(), c.row("PC-B")["ring"].as_str()), (Some("first"), Some("everyone")), "the administrator's own PC is in the first ring from the start");
    assert!(c.row("PC-C")["state"].as_str().unwrap().starts_with("waiting for the first ring"), "{}", c.row("PC-C"));

    // The administrator names a pilot in plain words. Only an administrator can.
    let err = it_desk::request(&c.it(), &sam.person_id, &c.cfg.person_config(&Person { id: sam.person_id.clone(), name: "Sam".into(), role: "member".into() }).data_dir, &json!({"kind": "rings", "pilots": ["PC-B"]}), "").unwrap_err();
    assert!(err.contains("only an administrator"), "{err}");
    let (card, said) = c.ask_and_say_yes(json!({"kind": "rings", "pilots": ["pc-b"]}));
    assert_eq!(card["title"], "Choose which PCs update first?");
    assert!(card["steps"][0]["text"].as_str().unwrap().contains("PC-B take a new version first"), "{card}");
    assert!(said.starts_with("Done.") && said.contains("PC-B"), "{said}");
    assert_eq!(c.row("PC-B")["ring"], "first");

    // The first ring takes it. Until it has run it cleanly for the soak time, nobody else is touched.
    let kept = |pc: &Pc| !c.state()["versions"][&v1]["kept"][&pc.id].is_null();
    c.drive("the first ring to take version 1", 150, || kept(a) && kept(b));
    for pc in [a, b] {
        assert_eq!(pc.running(), v1, "{}", pc.log());
        assert_eq!(pc.exe(), good1);
        assert_eq!(pc.record()["trial"], Value::Null, "it answered its own health check");
    }
    for pc in rest {
        assert_eq!((pc.exe() == original, c.state()["pcs"][&pc.id]["sent"].is_null()), (true, true), "{} was told too early", pc.name);
    }

    // Then the rest, two at a time: the third waits until the first two have come through their trial.
    let (mut peak, mut third_after_two) = (0, false);
    c.drive("the last ring to take version 1", 240, || {
        let told = sent_to_rest_of(&c, rest, &v1);
        let working = rest.iter().filter(|p| c.state()["pcs"][&p.id]["sent"]["version"] == json!(v1) && !kept(p)).count();
        assert!(working <= 2, "more than two at a time ({working})");
        third_after_two |= peak == 2 && told == 3;
        peak = peak.max(told);
        rest.iter().all(kept)
    });
    assert!(third_after_two, "two went first, then the third");
    for pc in &pcs {
        assert_eq!((pc.running(), pc.exe() == good1, pc.record()["trial"].clone()), (v1.clone(), true, Value::Null), "{}", pc.name);
        assert_eq!(c.row(&pc.name)["state"], format!("up to date on {v1}"));
    }
    // Each PC's node agent saw that its PC's Ergon had moved on and started itself again as the new build.
    wait("every node agent to be the new build", 90, || pcs.iter().all(|p| c.state()["pcs"][&p.id]["node"] == json!(v1)));
    let audit = desktop_control::get_sessions_and_audit(&c.cfg.data_dir);
    assert_eq!(audit["audit"].as_array().unwrap().iter().filter(|e| e["action"] == "update.install" || e["method"] == "update.install").count(), 5, "five installs, all in the audit trail: {audit}");
    let line = update_rings::coverage(&c.cfg.data_dir).unwrap();
    assert!(line.2.contains(&format!("5 of 5 PCs run {v1}")), "{}", line.2);

    // ---- version 2 crashes ----------------------------------------------------------------------------------
    std::fs::write(root.join("crash-on"), &v2).unwrap();
    feed.publish(&v2, bad2);
    pcs.iter().for_each(Pc::look);
    c.drive("version 2 to be put back and stopped", 180, || !c.state()["versions"][&v2]["red"].is_null());
    wait("both first-ring PCs to be back on version 1", 120, || [a, b].iter().all(|p| p.running() == v1 && p.exe() == good1));
    for pc in [a, b] {
        assert_eq!(pc.record()["undone"], json!(v2), "{} put version 2 back by itself", pc.name);
    }
    let stopped = c.cards("it_finding").into_iter().filter(|d| d["fingerprint"] == format!("rings:{v2}")).collect::<Vec<_>>();
    assert_eq!(stopped.len(), 1, "one card: {stopped:?}");
    assert_eq!(stopped[0]["title"], format!("Update {v2} stopped"));
    let said = stopped[0]["steps"][0]["text"].as_str().unwrap();
    assert!(said.contains("went back to") && said.contains("did not work there") && said.contains("have not been told"), "{said}");
    assert_eq!(c.notes.lock().unwrap().iter().filter(|(t, _)| t.contains("stopped at the first ring")).count(), 1);
    // The rest are not told, now or after the soak time has long passed, and no second card comes.
    c.quiet(8);
    for pc in rest {
        assert_eq!((pc.running(), pc.exe() == good1, c.state()["pcs"][&pc.id]["sent"]["version"] == json!(v2)), (v1.clone(), true, false), "{} must not have been touched", pc.name);
        assert!(c.row(&pc.name)["state"].as_str().unwrap().contains(&format!("{v2} is stopped")), "{}", c.row(&pc.name));
    }
    assert_eq!(c.cards("it_finding").iter().filter(|d| d["fingerprint"] == format!("rings:{v2}")).count(), 1);

    // ---- a plain "go ahead anyway" is the only way past a stopped version --------------------------------------
    let (card, said) = c.ask_and_say_yes(json!({"kind": "rings", "go": v2}));
    assert_eq!(card["title"], format!("Update everyone to {v2} anyway?"));
    assert!(card["steps"][0]["text"].as_str().unwrap().contains("went back to"), "{card}");
    assert!(said.starts_with("Done."), "{said}");
    c.drive("the last ring to be told version 2", 60, || sent_to_rest_of(&c, rest, &v2) >= 1);
    assert!(sent_to_rest_of(&c, rest, &v2) <= 2, "still two at a time");

    // ---- a newer good version takes over from the stopped one; a pause holds everything ------------------------------
    // (The three that were just told are going back by themselves; they are not looked at here.)
    c.ask_and_say_yes(json!({"kind": "rings", "pause": true}));
    feed.publish(&v3, good3.clone());
    pcs.iter().for_each(Pc::look);
    wait("the box to hear of version 3", 60, || c.row("PC-A")["newest"] == json!(v3));
    c.quiet(8);
    assert_ne!(a.exe(), good3, "paused: nobody is told");
    assert!(c.row("PC-A")["state"].as_str().unwrap().contains("paused"), "{}", c.row("PC-A"));
    c.ask_and_say_yes(json!({"kind": "rings", "pause": false}));
    let kept3 = |pc: &Pc| !c.state()["versions"][&v3]["kept"][&pc.id].is_null();
    c.drive("the first ring to take version 3", 180, || kept3(a) && kept3(b));
    assert_eq!((a.running(), a.exe() == good3, a.record()["trial"].clone()), (v3.clone(), true, Value::Null));
    assert_eq!(c.cards("it_finding").iter().filter(|d| d["fingerprint"] == format!("rings:{v3}")).count(), 0, "a good version raises nothing");

    hub_stop.store(true, Ordering::Release);
    drop(pcs);
    let _ = std::fs::remove_dir_all(&root);
}

fn sent_to_rest_of(c: &Company, rest: &[Pc], v: &str) -> usize {
    rest.iter().filter(|p| c.state()["pcs"][&p.id]["sent"]["version"] == json!(v)).count()
}

#[test]
fn a_node_agent_older_than_its_pcs_ergon_stops_so_that_it_is_started_again() {
    let _g = ENV.lock().unwrap_or_else(|p| p.into_inner());
    // This PC's own Ergon, answering as one that has moved on to 1.2.0 and is settled.
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut s = s;
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf);
            let body = json!({"current": "1.2.0", "latest": "1.2.0", "available": false, "staged": null, "undone": null, "on_trial": false}).to_string();
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
        }
    });
    for (k, v) in [("ERGON_LOCAL_PORT", port.to_string()), ("ERGON_NODE_VERSION", "1.1.0".to_string()), ("ERGON_RING_POLL_SECS", "1".to_string())] {
        std::env::set_var(k, v);
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let _reporter = update_rings::spawn_reporter(std::env::temp_dir(), stop.clone(), tx);
    let first = rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!((first["method"].as_str(), first["params"]["current"].as_str(), first["params"]["service"].as_str()), (Some("update.report"), Some("1.2.0"), Some("up")));
    wait("the node agent to stop itself", 15, || stop.load(Ordering::Acquire));
    assert!(update_rings::restart_wanted(), "the command line starts it afresh");
    std::env::remove_var("ERGON_LOCAL_PORT");
}
