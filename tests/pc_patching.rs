//! Proof for "know and patch every company PC": PCs report what is on them, the IT desk finds the ones that
//! are behind, offers one approval, installs after the yes, and checks afterwards that it worked.
//!
//! Everything but the PC's own operating system runs for real: the tunnel between the PC and the box, the
//! hub's handling of reports, the duty that raises cards, the approval, the job and the check. The Debian
//! test also runs the real apt on a real (local) package repository, so it needs root and is switched on
//! with ERGON_PROOF_APT=1; it installs and removes five tiny `ergon-proof-*` packages.

use ergon_rs::auth::{AuthStore, Role};
use ergon_rs::desktop_control::{self, DesktopNode};
use ergon_rs::library::Library;
use ergon_rs::{desktop_driver, it_desk, it_duties, pc_inventory, records, remote_tunnel, sse, Config, PeopleState, Person};
use serde_json::{json, Value};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

const DAY: u64 = 86_400_000;
/// Tests that change the process's environment or use apt take turns.
static ENV: Mutex<()> = Mutex::new(());

struct Company {
    root: PathBuf,
    cfg: Config,
    auth: AuthStore,
    people: RwLock<PeopleState>,
    library: Library,
    admin: Person,
    notes: Mutex<Vec<(String, String)>>,
}

impl Company {
    fn new(tag: &str) -> Company {
        let root = std::env::temp_dir().join(format!("ergon-pcs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cfg = Config {
            data_dir: root.join("data"),
            workspace_dir: root.join("data/workspace"),
            memory_path: root.join("data/memory.md"),
            model_base_url: "http://127.0.0.1:9/v1".into(),
            model_id: "offline".into(),
            api_key: None,
        };
        cfg.ensure_dirs().unwrap();
        let auth = AuthStore::load(&cfg.data_dir);
        let people = RwLock::new(PeopleState::load(&cfg));
        let user = auth.setup_initial_admin("ada", "AdminPassword123", Some("Ada Admin"), Some("ada@pcs.example"), &people, &cfg).unwrap();
        let admin = Person { id: user.person_id, name: "Ada Admin".into(), role: "admin".into() };
        Company { library: Library::load(&cfg.data_dir), root, cfg, auth, people, admin, notes: Mutex::default() }
    }

    fn admin_dir(&self) -> PathBuf {
        self.cfg.person_config(&self.admin).data_dir
    }

    fn it(&self) -> it_desk::Ctx<'_> {
        it_desk::Ctx { root: &self.cfg, auth: &self.auth, people: &self.people, library: &self.library, updater: None, tell: None }
    }

    /// One tick of the IT desk's duties, as the box's watch thread does every few minutes.
    fn tick(&self, now: u64) {
        let ctx = it_duties::Ctx { root: &self.cfg, auth: &self.auth, people: &self.people };
        it_duties::run_due(&ctx, now, |_, title, body| self.notes.lock().unwrap().push((title.to_string(), body.to_string())));
    }

    fn cards(&self, kind: &str, status: &str) -> Vec<Value> {
        records::load_decisions(&self.admin_dir()).into_iter().filter(|d| d["kind"] == kind && d["status"] == status).collect()
    }

    fn said(&self, needle: &str) -> bool {
        self.notes.lock().unwrap().iter().any(|(t, b)| t.contains(needle) || b.contains(needle))
    }

    /// The administrator taps yes or no on a card: the same two steps the server takes.
    fn answer(&self, card: &Value, yes: bool) -> String {
        let cfg = self.cfg.person_config(&self.admin);
        let id = card["id"].as_str().unwrap();
        let (decision, _) = records::resolve_decision(&cfg, id, yes).unwrap();
        let said = it_desk::settle(&self.it(), &self.admin.id, &decision, yes);
        let _ = records::set_decision_outcome(&cfg.data_dir, id, &said);
        said
    }

    fn rows(&self) -> Vec<Value> {
        pc_inventory::rows(&self.cfg.data_dir, records::now_millis(), &[(self.admin.id.clone(), "Ada Admin".to_string())])
    }

    fn row(&self, pc: &str) -> Value {
        self.rows().into_iter().find(|r| r["pc"] == pc).unwrap_or_else(|| panic!("no row for {pc}"))
    }

    fn enroll(&self, name: &str) -> DesktopNode {
        let tok = desktop_control::mint_pair_token(&self.cfg.data_dir, &self.admin.id, &self.admin.id, name, None).unwrap();
        desktop_control::pair_node_with_token(&self.cfg.data_dir, tok["token"].as_str().unwrap(), name, "windows", "x86_64", Some("sim")).unwrap()
    }

    fn report(&self, node: &DesktopNode, scan: Value) {
        pc_inventory::on_report(&self.cfg.data_dir, node, &scan);
    }
}

impl Drop for Company {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn update(id: &str, name: &str, security: bool) -> Value {
    json!({"id": id, "name": name, "from": "1", "to": "2", "security": security})
}

fn windows_scan(os: &str, updates: Vec<Value>, free_gb: f64) -> Value {
    json!({
        "scanned_ms": records::now_millis(), "host": "PC", "os": {"family": "windows", "name": os, "version": "10.0"},
        "uptime_days": 2, "reboot_pending": false, "disks": [{"mount": "C:\\", "free_gb": free_gb, "total_gb": 200.0}],
        "software": [{"name": "7-Zip", "version": "23.01"}], "updates": updates, "certs": [], "updates_note": null
    })
}

#[test]
fn pcs_that_are_behind_are_found_offered_once_and_the_answer_names_why() {
    let c = Company::new("behind");
    let (ray, front, shop) = (c.enroll("RAY-PC"), c.enroll("FRONT-DESK"), c.enroll("SHOP-2"));
    let ups = vec![update("wua:8c6a1b2f-0d3e-4c55-9f10-2b7a6c1d9e44", "Security Update KB5044273", true), update("winget:7zip.7zip", "7-Zip", false)];
    c.report(&ray, windows_scan("Microsoft Windows 10 Pro", ups, 120.0));
    c.report(&front, windows_scan("Microsoft Windows 11 Pro", vec![], 120.0));
    c.report(&shop, windows_scan("Microsoft Windows 11 Pro", vec![], 4.0));

    // The question "which PCs are behind and why?" has its answer in the rows.
    let (r, f, s) = (c.row("RAY-PC"), c.row("FRONT-DESK"), c.row("SHOP-2"));
    assert_eq!((r["status"].as_str(), f["status"].as_str(), s["status"].as_str()), (Some("behind"), Some("up to date"), Some("needs attention")), "{r} {f} {s}");
    let why: String = r["behind_because"].as_array().unwrap().iter().map(|l| l.as_str().unwrap()).collect::<Vec<_>>().join(" | ");
    assert!(why.contains("1 security update waiting: Security Update KB5044273") && why.contains("Windows 10 stopped getting security fixes"), "{why}");
    assert_eq!(r["owner"], "Ada Admin");
    assert!(s["behind_because"][0].as_str().unwrap().contains("4.0 GB free of 200 GB"), "{s}");
    assert_eq!(f["behind_because"], json!([]));

    // One tick: one approval for the PC that is behind, one note for the PCs that need a look. Nothing is installed by asking.
    let now = records::now_millis();
    c.tick(now);
    let offer = c.cards("it_change", "pending");
    assert_eq!(offer.len(), 1, "{offer:?}");
    assert_eq!(offer[0]["title"], "Update 1 PC tonight?");
    assert_eq!(offer[0]["yes"], "Update tonight");
    let steps: String = offer[0]["steps"].as_array().unwrap().iter().map(|s| s["text"].as_str().unwrap()).collect::<Vec<_>>().join(" | ");
    assert!(steps.contains("RAY-PC (2: Security Update KB5044273, 7-Zip)") && steps.contains("never restarts a PC by itself"), "{steps}");
    assert!(!steps.contains("FRONT-DESK"), "a PC that is up to date is left alone");
    let looks = c.cards("it_finding", "pending");
    assert_eq!(looks.len(), 1);
    let lines: String = looks[0]["steps"].as_array().unwrap().iter().map(|s| s["text"].as_str().unwrap()).collect::<Vec<_>>().join(" | ");
    assert!(lines.contains("RAY-PC: Windows 10") && lines.contains("SHOP-2: Disk") && !lines.contains("security update"), "{lines}");
    assert!(c.said("Update 1 PC tonight") || c.said("Install 2 updates"), "{:?}", c.notes.lock().unwrap());
    assert!(pc_inventory::rows(&c.cfg.data_dir, now, &[]).iter().all(|r| r["patching"].is_null()), "no job exists yet");

    // The same thing is not offered again while it waits, even with a fresh report.
    c.report(&ray, windows_scan("Microsoft Windows 10 Pro", vec![update("winget:7zip.7zip", "7-Zip", false), update("wua:8c6a1b2f-0d3e-4c55-9f10-2b7a6c1d9e44", "Security Update KB5044273", true)], 120.0));
    c.tick(now + 1_000);
    assert_eq!((c.cards("it_change", "pending").len(), c.cards("it_finding", "pending").len()), (1, 1));

    // A no is respected for a week: nothing was queued and the same offer is not made again.
    let said = c.answer(&offer[0], false);
    assert!(said.contains("Nothing was changed"), "{said}");
    assert_eq!(c.cards("it_change", "pending").len(), 0);
    c.report(&ray, windows_scan("Microsoft Windows 10 Pro", vec![update("winget:7zip.7zip", "7-Zip", false), update("wua:8c6a1b2f-0d3e-4c55-9f10-2b7a6c1d9e44", "Security Update KB5044273", true)], 120.0));
    c.tick(now + 2_000);
    assert_eq!(c.cards("it_change", "pending").len(), 0, "turned down a moment ago");
}

#[test]
fn an_approved_update_waits_for_the_evening_and_is_reported_when_the_pc_never_comes_on() {
    let c = Company::new("expire");
    let pc = c.enroll("NIGHT-PC");
    c.report(&pc, windows_scan("Microsoft Windows 11 Pro", vec![update("winget:Git.Git", "Git", true)], 100.0));
    let asked = it_desk::request(&c.it(), &c.admin.id, &c.admin_dir(), &json!({"kind": "patch", "pc": "night", "when": "tonight"}), "").unwrap();
    assert!(asked["summary"].as_str().unwrap().contains("Install 1 update on 1 PC tonight"), "{asked}");
    let card = c.cards("it_change", "pending").remove(0);
    let said = c.answer(&card, true);
    assert!(said.starts_with("Done.") && said.contains("tonight after 18:00"), "{said}");
    assert!(c.row("NIGHT-PC")["patching"].as_str().unwrap().contains("waiting for tonight"));
    // The PC is never connected: two days later the job gives up and says so, with a card the admin can act on.
    c.tick(records::now_millis() + 2 * DAY);
    assert!(c.row("NIGHT-PC")["patching"].as_str().unwrap().contains("was not on in the evening"), "{}", c.row("NIGHT-PC"));
    assert!(c.said("NIGHT-PC was not updated"));
    assert_eq!(c.cards("it_finding", "pending").iter().filter(|d| d["title"].as_str().unwrap().contains("Update did not go through")).count(), 1);
}

#[test]
fn an_update_that_did_not_go_in_is_told_to_the_admin_once_with_a_card() {
    let c = Company::new("failed");
    let pc = c.enroll("STUCK-PC");
    c.report(&pc, windows_scan("Microsoft Windows 11 Pro", vec![update("wua:8c6a1b2f-0d3e-4c55-9f10-2b7a6c1d9e44", "Security Update KB1", true)], 100.0));
    // What the hub holds after the PC reported a failed install and a fresh look that still lists the update.
    let path = c.cfg.data_dir.join("company/pc_inventory.json");
    let mut st: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    st["jobs"] = json!([{"id": "pj1", "node_id": pc.id, "node_name": "STUCK-PC", "state": "failed", "told": false, "finished_ms": records::now_millis(),
        "result": "Still waiting after the install: Security Update KB1 (wua:8c6a: Windows Update did not install it (result 4))", "items": [], "when": "now"}]);
    std::fs::write(&path, st.to_string()).unwrap();
    c.tick(records::now_millis());
    assert!(c.said("STUCK-PC was not updated") && c.said("Windows Update did not install it"), "{:?}", c.notes.lock().unwrap());
    let card = c.cards("it_finding", "pending").into_iter().find(|d| d["title"] == "Update did not go through: STUCK-PC").expect("a card");
    assert!(card["steps"][0]["text"].as_str().unwrap().contains("Still waiting after the install"));
    let before = c.notes.lock().unwrap().len();
    c.tick(records::now_millis() + 1_000);
    assert_eq!(c.notes.lock().unwrap().iter().filter(|(t, _)| t.contains("was not updated")).count(), 1, "told once ({before} notes before)");
    assert!(c.row("STUCK-PC")["patching"].as_str().unwrap().contains("last update: Still waiting"));
}

#[test]
fn only_an_administrator_can_see_the_pcs_or_ask_for_updates() {
    let c = Company::new("access");
    let pc = c.enroll("ADA-PC");
    c.report(&pc, windows_scan("Microsoft Windows 11 Pro", vec![update("winget:Git.Git", "Git", false)], 100.0));
    let sam = c.auth.create_user("sam", "Passw0rd-long-1", "member", Some("Sam Member"), Some("sam@pcs.example"), &c.people, &c.cfg).unwrap();
    let people = c.people.read().unwrap().clone();
    let ask = |role: Role, who: &str| ergon_rs::company_db::query_company_db(&c.cfg.data_dir, &c.cfg, &people, &c.library, who, role, "pcs", None, 50);
    let (code, _) = ask(Role::Member, &sam.person_id).unwrap_err();
    assert_eq!(code, 403);
    let ok = ask(Role::Admin, &c.admin.id).unwrap();
    assert_eq!((ok["total"].as_u64(), ok["rows"][0]["pc"].as_str()), (Some(1), Some("ADA-PC")));
    let sam_dir = c.cfg.person_config(&Person { id: sam.person_id.clone(), name: "Sam".into(), role: "member".into() }).data_dir;
    let err = it_desk::request(&c.it(), &sam.person_id, &sam_dir, &json!({"kind": "patch", "pc": "all"}), "").unwrap_err();
    assert!(err.contains("only an administrator"), "{err}");
    // Nobody can slip a command in through an update id.
    let evil = json!({"kind": "patch", "pcs": [{"node_id": pc.id, "items": ["apt:-o"]}], "when": "now"});
    assert!(pc_inventory::describe(&c.cfg.data_dir, &evil).is_err());
}

// --- a real PC over the real tunnel -------------------------------------------------------------------------------

fn sh(cmd: &str, args: &[&str]) -> String {
    let out = Command::new(cmd).args(args).output().unwrap_or_else(|e| panic!("{cmd}: {e}"));
    assert!(out.status.success(), "{cmd} {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn build_deb(dir: &Path, name: &str, version: &str) {
    let pkg = dir.join(format!("{name}-{version}"));
    std::fs::create_dir_all(pkg.join("DEBIAN")).unwrap();
    std::fs::create_dir_all(pkg.join("usr/share/ergon-proof")).unwrap();
    std::fs::write(pkg.join("DEBIAN/control"), format!("Package: {name}\nVersion: {version}\nSection: misc\nPriority: optional\nArchitecture: all\nMaintainer: Ergon test <test@example.invalid>\nDescription: Ergon patch proof package\n")).unwrap();
    std::fs::write(pkg.join("usr/share/ergon-proof").join(name), version).unwrap();
    sh("dpkg-deb", &["--build", "--root-owner-group", pkg.to_str().unwrap(), dir.join(format!("{name}_{version}_all.deb")).to_str().unwrap()]);
}

fn installed(name: &str) -> String {
    Command::new("dpkg-query").args(["-W", "-f=${Version}", name]).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

fn wait<T>(what: &str, secs: u64, mut f: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(250));
    }
}

#[test]
fn a_real_pc_reports_itself_over_the_tunnel() {
    let _g = ENV.lock().unwrap_or_else(|p| p.into_inner());
    std::env::set_var("ERGON_DESKTOP_DRIVER", "sim");
    let c = Company::new("tunnel");
    let node_dir = c.root.join("node");
    std::fs::create_dir_all(&node_dir).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hub_stop = Arc::new(AtomicBool::new(false));
    let _hub = remote_tunnel::start_standalone_tunnel_listener(listener, c.cfg.data_dir.clone(), Some(sse::RunEventBus::new()), hub_stop.clone());
    let tok = desktop_control::mint_pair_token(&c.cfg.data_dir, &c.admin.id, "admin", "REAL-PC", None).unwrap();
    let (pkcs8, public, cert) = remote_tunnel::generate_ed25519_and_cert("REAL-PC").unwrap();
    let node = desktop_control::pair_node_with_keys(&c.cfg.data_dir, tok["token"].as_str().unwrap(), "REAL-PC", std::env::consts::OS, std::env::consts::ARCH, Some("sim"), Some(&public), None).unwrap();
    let ident = remote_tunnel::NodeIdentity { node_id: node.id.clone(), owner_person_id: c.admin.id.clone(), name: "REAL-PC".into(), hub_url: format!("ws://{addr}"), hub_pubkey_hex: None, ed25519_pkcs8_hex: pkcs8, ed25519_pubkey_hex: public, device_cert_pem: cert, created_ms: records::now_millis() };
    let stop = Arc::new(AtomicBool::new(false));
    let (d, s) = (node_dir.clone(), stop.clone());
    let agent = std::thread::spawn(move || remote_tunnel::connect_and_serve_node_once(&d, &ident, true, s, desktop_driver::ActiveChildTracker::new()));

    // The PC looks at itself the moment it connects and tells the box, with no one asking.
    let row = wait("the PC's first report", 120, || Some(c.row("REAL-PC")).filter(|r| r["status"] != "not reported yet"));
    assert!(row["last_report"].as_str().unwrap().ends_with("ago") && row["os"].as_str().unwrap().len() > 3, "{row}");
    #[cfg(target_os = "linux")]
    if Path::new("/usr/bin/dpkg-query").exists() {
        let known = installed("dpkg");
        assert!(row["software_count"].as_u64().unwrap() > 50, "{row}");
        assert!(!known.is_empty());
    }
    // The box can ask again on demand.
    let before = c.row("REAL-PC")["last_report"].clone();
    remote_tunnel::rpc_call(&c.cfg.data_dir, &node.id, "inventory.scan", json!({}), "it-desk", "admin", None, 10_000, None, None).unwrap();
    let _ = before;
    stop.store(true, std::sync::atomic::Ordering::Release);
    hub_stop.store(true, std::sync::atomic::Ordering::Release);
    let _ = agent.join();
}

struct AptProof {
    dir: PathBuf,
}

impl AptProof {
    const NAMES: [&'static str; 5] = ["ergon-proof-a", "ergon-proof-b", "ergon-proof-c", "ergon-proof-d", "ergon-proof-e"];

    /// A local package repository holding version 1.0 and 1.1 of five packages, with 1.0 installed.
    fn new(root: &Path) -> AptProof {
        let dir = root.join("apt");
        let repo = dir.join("repo");
        for sub in ["repo", "lists/partial", "archives/partial", "none"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        for n in Self::NAMES {
            for v in ["1.0", "1.1"] {
                build_deb(&repo, n, v);
            }
        }
        let packages = Command::new("dpkg-scanpackages").args([".", "/dev/null"]).current_dir(&repo).output().unwrap();
        std::fs::write(repo.join("Packages"), packages.stdout).unwrap();
        std::fs::write(dir.join("sources.list"), format!("deb [trusted=yes] file:{} ./\n", repo.display())).unwrap();
        std::fs::write(
            dir.join("apt.conf"),
            format!("Dir::Etc::sourcelist \"{d}/sources.list\";\nDir::Etc::sourceparts \"{d}/none\";\nDir::State::lists \"{d}/lists\";\nDir::Cache::archives \"{d}/archives\";\nAPT::Sandbox::User \"root\";\nAcquire::Languages \"none\";\n", d = dir.display()),
        )
        .unwrap();
        for n in Self::NAMES {
            sh("dpkg", &["-i", repo.join(format!("{n}_1.0_all.deb")).to_str().unwrap()]);
        }
        std::env::set_var("APT_CONFIG", dir.join("apt.conf"));
        AptProof { dir }
    }
}

impl Drop for AptProof {
    fn drop(&mut self) {
        std::env::remove_var("APT_CONFIG");
        let _ = Command::new("dpkg").args(["--purge"]).args(Self::NAMES).output();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_debian_pc_is_patched_after_one_yes_and_checked_afterwards() {
    let _g = ENV.lock().unwrap_or_else(|p| p.into_inner());
    if std::env::var("ERGON_PROOF_APT").as_deref() != Ok("1") || !Path::new("/usr/bin/dpkg-deb").exists() {
        eprintln!("skipped: set ERGON_PROOF_APT=1 as root on a Debian or Ubuntu machine to run the real-apt proof");
        return;
    }
    std::env::set_var("ERGON_DESKTOP_DRIVER", "sim");
    let c = Company::new("debian");
    let apt = AptProof::new(&c.root);
    let node_dir = c.root.join("node");
    std::fs::create_dir_all(&node_dir).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hub_stop = Arc::new(AtomicBool::new(false));
    let _hub = remote_tunnel::start_standalone_tunnel_listener(listener, c.cfg.data_dir.clone(), Some(sse::RunEventBus::new()), hub_stop.clone());
    let tok = desktop_control::mint_pair_token(&c.cfg.data_dir, &c.admin.id, "admin", "DEBIAN-PC", None).unwrap();
    let (pkcs8, public, cert) = remote_tunnel::generate_ed25519_and_cert("DEBIAN-PC").unwrap();
    let node = desktop_control::pair_node_with_keys(&c.cfg.data_dir, tok["token"].as_str().unwrap(), "DEBIAN-PC", "linux", "x86_64", Some("sim"), Some(&public), None).unwrap();
    let ident = remote_tunnel::NodeIdentity { node_id: node.id.clone(), owner_person_id: c.admin.id.clone(), name: "DEBIAN-PC".into(), hub_url: format!("ws://{addr}"), hub_pubkey_hex: None, ed25519_pkcs8_hex: pkcs8, ed25519_pubkey_hex: public, device_cert_pem: cert, created_ms: records::now_millis() };
    let stop = Arc::new(AtomicBool::new(false));
    let (d, s) = (node_dir.clone(), stop.clone());
    let agent = std::thread::spawn(move || remote_tunnel::connect_and_serve_node_once(&d, &ident, true, s, desktop_driver::ActiveChildTracker::new()));

    // The inventory matches the machine's known state: five packages at 1.0 with 1.1 waiting, nothing else waiting.
    let row = wait("the PC's report with the waiting updates", 180, || Some(c.row("DEBIAN-PC")).filter(|r| r["updates_waiting"] == 5));
    assert_eq!(row["status"], "behind", "{row}");
    let waiting: Vec<&str> = row["updates"].as_array().unwrap().iter().map(|u| u["name"].as_str().unwrap()).collect();
    assert_eq!(waiting, AptProof::NAMES, "{row}");
    assert_eq!((row["updates"][0]["from"].as_str(), row["updates"][0]["to"].as_str()), (Some("1.0"), Some("1.1")));
    let osr = std::fs::read_to_string("/etc/os-release").unwrap();
    assert!(row["os"].as_str().unwrap().contains(osr.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).unwrap().trim_matches('"')), "{row}");
    assert_eq!(installed("ergon-proof-a"), "1.0");

    // Five updates waiting: the IT desk offers one approval for the PC, for tonight, and installs nothing yet.
    c.tick(records::now_millis());
    let tonight = c.cards("it_change", "pending");
    assert_eq!(tonight.len(), 1, "{tonight:?}");
    assert_eq!(tonight[0]["title"], "Update 1 PC tonight?");
    assert_eq!(installed("ergon-proof-a"), "1.0");

    // A held package makes the real apt refuse, so the first try fails, the box checks and says plainly that it did not go in.
    sh("apt-mark", &["hold", "ergon-proof-e"]);
    let ask_now = || {
        it_desk::request(&c.it(), &c.admin.id, &c.admin_dir(), &json!({"kind": "patch", "pc": "debian", "when": "now"}), "").unwrap();
        c.cards("it_change", "pending").into_iter().find(|d| d["title"] == "Update 1 PC now?").expect("a card for now")
    };
    let said = c.answer(&ask_now(), true);
    assert!(said.starts_with("Done.") && said.contains("Started on 1 PC"), "{said}");
    let failed = wait("the failed check", 240, || Some(c.row("DEBIAN-PC")["patching"].as_str().unwrap().to_string()).filter(|p| p.contains("Still waiting after the install")));
    assert!(failed.contains("ergon-proof") && failed.contains("held"), "{failed}");
    assert_eq!(installed("ergon-proof-a"), "1.0", "nothing half-installed");
    c.tick(records::now_millis());
    assert!(c.said("DEBIAN-PC was not updated"), "{:?}", c.notes.lock().unwrap());
    assert_eq!(c.cards("it_finding", "pending").iter().filter(|d| d["title"].as_str().unwrap().contains("Update did not go through")).count(), 1);

    // The hold is lifted. The box asks the PC to look again (what a question about the PCs does when a report is old),
    // sees all five waiting, and the administrator asks again: one card, one yes, and this time it goes in.
    sh("apt-mark", &["unhold", "ergon-proof-e"]);
    assert_eq!(pc_inventory::refresh_stale(&c.cfg.data_dir, records::now_millis(), 0), 1);
    wait("all five waiting again", 120, || Some(()).filter(|_| c.row("DEBIAN-PC")["updates_waiting"] == 5));
    let said = c.answer(&ask_now(), true);
    assert!(said.starts_with("Done.") && said.contains("Started on 1 PC"), "{said}");

    // The PC installs, looks at itself again, and the box confirms from that fresh look.
    let after = wait("the check afterwards", 240, || Some(c.row("DEBIAN-PC")).filter(|r| r["patching"].as_str().is_some_and(|p| p.contains("confirms it"))));
    assert!(after["patching"].as_str().unwrap().contains("5 updates installed, and a fresh look at the PC confirms it"), "{after}");
    assert_eq!(after["updates_waiting"], 0, "{after}");
    assert_ne!(after["status"], "behind", "{after}");
    for n in AptProof::NAMES {
        assert_eq!(installed(n), "1.1", "{n} was really installed");
    }
    c.tick(records::now_millis());
    assert!(c.said("DEBIAN-PC is updated"), "{:?}", c.notes.lock().unwrap());

    // The old "tonight" card has nothing left to do, and says so instead of reinstalling.
    let stale = c.answer(&tonight[0], true);
    assert!(stale.contains("nothing is waiting"), "{stale}");
    // The desktop audit trail names who patched what.
    let audit = desktop_control::get_sessions_and_audit(&c.cfg.data_dir);
    assert!(audit["audit"].as_array().unwrap().iter().any(|a| a["action"] == "patch.apply" || a["method"] == "patch.apply"), "{audit}");

    stop.store(true, std::sync::atomic::Ordering::Release);
    hub_stop.store(true, std::sync::atomic::Ordering::Release);
    let _ = agent.join();
    drop(apt);
}
