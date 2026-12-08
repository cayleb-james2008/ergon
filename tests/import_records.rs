//! Wave 2 Step 3a Integration Tests: Shared Company DB & Role-Scoped Company Memory.

use ergon_rs::{
    execute_tool_full, library, serve_with_gate, Config, Person, ToolCtx,
};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

struct TestEnv {
    root: PathBuf,
    cfg: Config,
}

impl TestEnv {
    fn new(label: &str) -> Self {
        let seq = TEST_SEQ.fetch_add(1, Ordering::SeqCst);
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
        let root = base.join("test-data").join(format!(
            "import-records-{}-{}-{label}",
            std::process::id(),
            seq
        ));
        let _ = std::fs::remove_dir_all(&root);
        let data_dir = root.join("data");
        let workspace_dir = data_dir.join("workspace");
        let memory_path = data_dir.join("memory.md");
        let cfg = Config {
            data_dir,
            workspace_dir,
            memory_path,
            model_base_url: "http://127.0.0.1:9/v1".to_string(),
            model_id: "stub".to_string(),
            api_key: None,
        };
        cfg.ensure_dirs().unwrap();
        Self { root, cfg }
    }
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct HttpResp {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl HttpResp {
    fn session_cookie(&self) -> Option<String> {
        for (k, v) in &self.headers {
            if k.eq_ignore_ascii_case("set-cookie") {
                if let Some(first) = v.split(';').next() {
                    if first.trim().starts_with("ergon_session=") {
                        return Some(first.trim().to_string());
                    }
                }
            }
        }
        None
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body)
            .unwrap_or_else(|e| panic!("invalid JSON ({}): {e}\n{}", self.status, self.body))
    }
}

fn spawn_server(cfg: Config) -> SocketAddr {
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let _ = serve_with_gate(listener, cfg, None);
    });
    for _ in 0..50 {
        if TcpStream::connect(addr).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    addr
}

fn http_req(
    addr: SocketAddr,
    method: &str,
    path: &str,
    body: Option<&str>,
    cookie: Option<&str>,
) -> HttpResp {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let bytes = body.unwrap_or("").as_bytes();
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n",
        addr.port()
    );
    if body.is_some() {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", bytes.len()));
    }
    if let Some(c) = cookie {
        req.push_str(&format!("Cookie: {c}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).unwrap();
    if !bytes.is_empty() {
        stream.write_all(bytes).unwrap();
    }
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, resp_body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let mut lines = head.lines();
    let status = lines
        .next()
        .unwrap_or("")
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let headers = lines
        .filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_string(), v.trim().to_string())))
        .collect();
    HttpResp {
        status,
        headers,
        body: resp_body.to_string(),
    }
}

fn login(addr: SocketAddr, username: &str, password: &str) -> String {
    let r = http_req(
        addr,
        "POST",
        "/api/auth/login",
        Some(&json!({ "username": username, "password": password }).to_string()),
        None,
    );
    assert_eq!(r.status, 200, "login failed for {username}: {}", r.body);
    r.session_cookie().expect("session cookie missing")
}

fn setup_multi_user(addr: SocketAddr) -> (String, String, String) {
    let setup = http_req(
        addr,
        "POST",
        "/api/auth/setup",
        Some(
            &json!({
                "username": "alice_admin",
                "password": "AdminPassword!123",
                "display_name": "Alice Admin"
            })
            .to_string(),
        ),
        None,
    );
    assert_eq!(setup.status, 201, "setup failed: {}", setup.body);
    let admin_cookie = setup.session_cookie().unwrap();

    for (u, role, name) in [
        ("carol_pm", "pm", "Carol PM"),
        ("bob_inst", "installer", "Bob Installer"),
    ] {
        let cr = http_req(
            addr,
            "POST",
            "/api/auth/users",
            Some(
                &json!({
                    "username": u,
                    "password": "UserPassword!123",
                    "role": role,
                    "display_name": name
                })
                .to_string(),
            ),
            Some(&admin_cookie),
        );
        assert_eq!(cr.status, 201, "create user {u}: {}", cr.body);
    }

    let pm_cookie = login(addr, "carol_pm", "UserPassword!123");
    let inst_cookie = login(addr, "bob_inst", "UserPassword!123");
    (admin_cookie, pm_cookie, inst_cookie)
}

fn person_id_for(addr: SocketAddr, cookie: &str) -> String {
    let me = http_req(addr, "GET", "/api/auth/me", None, Some(cookie));
    assert_eq!(me.status, 200);
    me.json()["user"]["person_id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn find_person_cfg(root_cfg: &Config, person_id: &str) -> Config {
    if person_id == "default" {
        root_cfg.clone()
    } else {
        root_cfg.person_config(&Person {
            id: person_id.to_string(),
            name: person_id.to_string(),
            role: String::new(),
        })
    }
}

#[test]
fn old_system_data_lands_in_the_shared_database_for_the_right_roles_only() {
    let env = TestEnv::new("import");
    let addr = spawn_server(env.cfg.clone());
    let (admin_cookie, _pm, inst_cookie) = setup_multi_user(addr);
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let ctx_for = |cookie: &str| ToolCtx {
        library: lib.clone(),
        root_data_dir: env.cfg.data_dir.clone(),
        person_id: person_id_for(addr, cookie),
    };
    let (admin_ctx, bob_ctx) = (ctx_for(&admin_cookie), ctx_for(&inst_cookie));
    let admin_cfg = find_person_cfg(&env.cfg, &admin_ctx.person_id);
    let bob_cfg = find_person_cfg(&env.cfg, &bob_ctx.person_id);

    // A spreadsheet export from the old accounting system, with a quoted comma.
    std::fs::write(
        admin_cfg.workspace_dir.join("old-invoices.csv"),
        "Invoice,Customer,Total\nA-1,\"Hartford Public Schools, Dist 4\",1200.50\nA-2,Acme Bleachers,87\n",
    )
    .unwrap();
    let run = |cfg: &Config, ctx: &ToolCtx, args: Value| execute_tool_full(cfg, ctx, "import_records", &args);

    let out: Value = serde_json::from_str(&run(&admin_cfg, &admin_ctx, json!({ "source": "Old-Invoices", "file": "old-invoices.csv" })).unwrap()).unwrap();
    assert_eq!(out["rows"], 2);
    // Rows an agent read from some other system (database, app, mail) go in the same way.
    run(&admin_cfg, &admin_ctx, json!({ "source": "crm", "origin": "legacy CRM via MCP",
        "columns": ["Name", "Phone"], "rows": [["Lena Ortiz", "555-0100"], ["Sam", null]] })).unwrap();

    // Anyone allowed can find it, with the company's own wording.
    let q = http_req(addr, "GET", "/api/company/db?table=imported&query=hartford", None, Some(&admin_cookie));
    assert_eq!(q.status, 200, "{}", q.body);
    assert_eq!(q.json()["total"], 1);
    assert!(q.body.contains("Hartford Public Schools, Dist 4") && q.body.contains("old-invoices"));
    let list = http_req(addr, "GET", "/api/company/db?table=imports", None, Some(&admin_cookie)).json();
    assert_eq!(list["total"], 2);
    let summary = http_req(addr, "GET", "/api/company/db?table=summary", None, Some(&admin_cookie)).json();
    assert_eq!(summary["counts"]["imported_rows"], 4);
    // Agents learn the data exists from shared memory, and re-importing replaces it.
    run(&admin_cfg, &admin_ctx, json!({ "source": "crm", "columns": ["Name"], "rows": [["Only One"]] })).unwrap();
    let mem = http_req(addr, "GET", "/api/company/memory", None, Some(&admin_cookie)).body;
    assert_eq!(mem.matches("[import:crm]").count(), 1);
    assert!(mem.contains("1 rows imported"));
    assert!(http_req(addr, "GET", "/api/company/db?table=imported&query=lena", None, Some(&admin_cookie)).body.contains("\"total\":0"));

    // Installers cannot import or read it, and bad input is refused plainly.
    assert!(run(&bob_cfg, &bob_ctx, json!({ "source": "x", "columns": ["a"], "rows": [["1"]] })).unwrap_err().contains("forbidden"));
    assert_eq!(http_req(addr, "GET", "/api/company/db?table=imported", None, Some(&inst_cookie)).status, 403);
    assert!(run(&admin_cfg, &admin_ctx, json!({ "source": "../evil", "file": "old-invoices.csv" })).is_err());
    assert!(run(&admin_cfg, &admin_ctx, json!({ "source": "a", "file": "../../etc/passwd" })).is_err());
    let unsupported = run(&admin_cfg, &admin_ctx, json!({ "source": "a", "file": "old.mdb" })).unwrap_err();
    assert!(unsupported.contains("learn_task"), "{unsupported}");

    // Survives a restart.
    let addr2 = spawn_server(env.cfg.clone());
    let c2 = login(addr2, "alice_admin", "AdminPassword!123");
    assert_eq!(http_req(addr2, "GET", "/api/company/db?table=imported&query=acme", None, Some(&c2)).json()["total"], 1);
}

#[test]
fn a_key_column_updates_changed_rows_adds_new_ones_and_removes_nothing() {
    let env = TestEnv::new("import-key");
    let addr = spawn_server(env.cfg.clone());
    let (admin_cookie, _pm, _inst) = setup_multi_user(addr);
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let ctx = ToolCtx { library: lib, root_data_dir: env.cfg.data_dir.clone(), person_id: person_id_for(addr, &admin_cookie) };
    let cfg = find_person_cfg(&env.cfg, &ctx.person_id);
    let run = |args: Value| execute_tool_full(&cfg, &ctx, "import_records", &args).map(|s| serde_json::from_str::<Value>(&s).unwrap());
    let total = |q: &str| http_req(addr, "GET", &format!("/api/company/db?table=imported&query={q}"), None, Some(&admin_cookie)).json()["total"].clone();

    run(json!({ "source": "jobs", "key": "id", "columns": ["id", "status"], "rows": [["1", "open"], ["2", "open"]] })).unwrap();
    // Next export: job 1 changed, job 3 is new, job 2 is missing from it.
    let out = run(json!({ "source": "jobs", "key": "id", "columns": ["id", "status"], "rows": [["1", "done"], ["3", "open"]] })).unwrap();
    assert_eq!(out["rows"], 3, "{out}");
    assert_eq!(total("done"), 1);
    assert_eq!(total("open"), 2, "job 1's old line is gone, jobs 2 and 3 remain");
    assert!(run(json!({ "source": "jobs", "key": "nope", "columns": ["id"], "rows": [["1"]] })).is_err(), "unknown key column is refused");
}

#[test]
fn messy_exports_old_encodings_title_lines_and_odd_separators_still_read_right() {
    let env = TestEnv::new("import-messy");
    let addr = spawn_server(env.cfg.clone());
    let (admin_cookie, _pm, _inst) = setup_multi_user(addr);
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let ctx = ToolCtx { library: lib, root_data_dir: env.cfg.data_dir.clone(), person_id: person_id_for(addr, &admin_cookie) };
    let cfg = find_person_cfg(&env.cfg, &ctx.person_id);
    let run = |args: Value| execute_tool_full(&cfg, &ctx, "import_records", &args).map(|s| serde_json::from_str::<Value>(&s).unwrap());
    let found = |q: &str| http_req(addr, "GET", &format!("/api/company/db?table=imported&query={q}"), None, Some(&admin_cookie)).json();
    let ws = &cfg.workspace_dir;

    // Windows-1252 accents, a report title above the header, and ; as the separator.
    let mut a = b"Kundenliste 2024;;\n\nNr;Name;Ort\n1;M".to_vec();
    a.extend_from_slice(&[0xFC]); // u-umlaut in cp1252
    a.extend_from_slice(b"ller, \"Bau, GmbH\";K");
    a.extend_from_slice(&[0xF6]);
    a.extend_from_slice(b"ln\n2;Lee;Bonn\n");
    std::fs::write(ws.join("kunden.csv"), a).unwrap();
    let out = run(json!({ "source": "kunden", "file": "kunden.csv" })).unwrap();
    assert_eq!(out["rows"], 2, "{out}");
    assert_eq!(out["columns"], json!(["Nr", "Name", "Ort"]));
    assert_eq!(found("m%C3%BCller")["total"], 1);

    // The table query skips title lines too, so the agent has no reason to retype a file.
    std::fs::write(ws.join("report.csv"), "Open POs as of today,,\n\nPO,Vendor,Amount\nP1,Dalton,5\nP2,Dalton,7\n").unwrap();
    let q = execute_tool_full(&cfg, &ctx, "query_table", &json!({ "path": "report.csv", "where": [{ "col": "Vendor", "op": "eq", "value": "Dalton" }], "aggregates": [{ "fn": "sum", "col": "Amount" }] })).unwrap();
    assert!(q.contains("12"), "{q}");

    // Excel's "Unicode Text": UTF-16 with a byte-order mark and tabs.
    let mut u: Vec<u8> = vec![0xFF, 0xFE];
    for unit in "id\tnote\n1\tcaf\u{e9} order\n2\tplain\n".encode_utf16() { u.extend_from_slice(&unit.to_le_bytes()); }
    std::fs::write(ws.join("excel.txt"), u).unwrap();
    assert_eq!(run(json!({ "source": "excel", "file": "excel.txt" })).unwrap()["rows"], 2);
    assert_eq!(found("caf%C3%A9")["total"], 1);

    // Counting and totalling is done by the tool, never by hand: European and US number styles both add up.
    run(json!({ "source": "pay", "columns": ["Vendor", "Status", "Paid"], "rows": [["Kessler", "Offen", "1.234,50"], ["kessler ", "Erledigt", "10,25"], ["Kessler", "Offen", "$ 1,000.00"], ["Dalton", "Offen", "99"]] })).unwrap();
    let wrong = execute_tool_full(&cfg, &ctx, "tally_imported", &json!({ "source": "pay", "where": { "vendor": "KESSLER" } })).unwrap_err();
    assert!(wrong.contains("Columns: Vendor, Status, Paid"), "{wrong}");
    let t: Value = serde_json::from_str(&execute_tool_full(&cfg, &ctx, "tally_imported", &json!({ "source": "pay", "where": { "Vendor": "KESSLER" }, "sum": "Paid" })).unwrap()).unwrap();
    assert_eq!((t["rows"].clone(), t["sum"].clone()), (json!(3), json!(2244.75)), "{t}");
    let g: Value = serde_json::from_str(&execute_tool_full(&cfg, &ctx, "tally_imported", &json!({ "source": "pay", "group_by": "Status" })).unwrap()).unwrap();
    assert_eq!(g["groups"][0], json!({ "value": "Offen", "rows": 3, "sum": 0.0 }));
}

#[test]
fn a_file_someone_gave_the_agent_is_never_written_over() {
    let env = TestEnv::new("import-guard");
    let addr = spawn_server(env.cfg.clone());
    let (admin_cookie, _pm, _inst) = setup_multi_user(addr);
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let ctx = ToolCtx { library: lib, root_data_dir: env.cfg.data_dir.clone(), person_id: person_id_for(addr, &admin_cookie) };
    let cfg = find_person_cfg(&env.cfg, &ctx.person_id);
    let ws = &cfg.workspace_dir;
    let tool = |name: &str, args: Value| execute_tool_full(&cfg, &ctx, name, &args);

    // A real document is never overwritten, by writing, patching or exporting.
    std::fs::write(ws.join("given.xlsx"), b"PK-original").unwrap();
    for (name, args) in [("write_file", json!({ "path": "given.xlsx", "content": "mine" })), ("patch_file", json!({ "path": "given.xlsx", "find": "PK", "replace": "XX" }))] {
        assert!(tool(name, args).unwrap_err().contains("never written over"), "{name}");
    }
    std::fs::write(ws.join("given.csv"), "a,b\n1,2\n").unwrap();
    assert_eq!(std::fs::read(ws.join("given.xlsx")).unwrap(), b"PK-original");

    // A plain file is the agent's to edit until an import is read from it; after that it is a source.
    assert!(tool("write_file", json!({ "path": "given.csv", "content": "a,b\n1,2\n3,4\n" })).is_ok());
    tool("import_records", json!({ "source": "given", "file": "given.csv" })).unwrap();
    assert!(tool("write_file", json!({ "path": "given.csv", "content": "x" })).unwrap_err().contains("never written over"));
    assert!(tool("export_file", json!({ "path": "given.csv", "format": "xlsx", "output": "given.csv" })).unwrap_err().contains("never written over"));
    // Reports the agent regenerates are its own: exporting over an earlier export is fine.
    assert!(tool("export_file", json!({ "path": "given.csv", "format": "xlsx", "output": "report.xlsx" })).is_ok());
    assert!(tool("export_file", json!({ "path": "given.csv", "format": "xlsx", "output": "report.xlsx" })).is_ok());
    assert!(tool("write_file", json!({ "path": "given-clean.csv", "content": "x" })).is_ok(), "a new name is fine");
}

#[test]
fn a_file_handed_over_with_bring_it_in_is_imported_before_the_agent_starts() {
    let env = TestEnv::new("import-auto");
    let addr = spawn_server(env.cfg.clone());
    let (admin_cookie, _pm, inst_cookie) = setup_multi_user(addr);
    let admin = person_id_for(addr, &admin_cookie);
    let cfg = find_person_cfg(&env.cfg, &admin);
    let root = &env.cfg.data_dir;
    let role = |c: &str| ergon_rs::auth::resolve_person_role(root, &person_id_for(addr, c));
    std::fs::write(cfg.workspace_dir.join("old-jobs.csv"), "id,who\n1,Pat\n2,Lee\n").unwrap();
    let ask = "old-jobs.csv is our old job list. Please bring it in and tell me how many jobs there are.";

    let note = ergon_rs::import::bring_in_note(&cfg, root, role(&admin_cookie), &admin, ask).expect("an import was asked for");
    assert!(note.contains("source 'old-jobs'") && note.contains("2 rows") && note.contains("Do not import or retype"), "{note}");
    assert_eq!(http_req(addr, "GET", "/api/company/db?table=imported&query=lee", None, Some(&admin_cookie)).json()["total"], 1);

    // No import asked for, no such file, or a role that may not import: nothing happens.
    assert!(ergon_rs::import::bring_in_note(&cfg, root, role(&admin_cookie), &admin, "what is in old-jobs.csv?").is_none());
    assert!(ergon_rs::import::bring_in_note(&cfg, root, role(&admin_cookie), &admin, "please import nothere.csv").is_none());
    assert!(ergon_rs::import::bring_in_note(&cfg, root, role(&inst_cookie), &admin, ask).is_none());
}

#[test]
fn documents_come_in_as_text_a_row_per_pdf_page_or_run_of_paragraphs() {
    let env = TestEnv::new("import-docs");
    let addr = spawn_server(env.cfg.clone());
    let (admin_cookie, _pm, _inst) = setup_multi_user(addr);
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let ctx = ToolCtx { library: lib, root_data_dir: env.cfg.data_dir.clone(), person_id: person_id_for(addr, &admin_cookie) };
    let cfg = find_person_cfg(&env.cfg, &ctx.person_id);
    let run = |args: Value| execute_tool_full(&cfg, &ctx, "import_records", &args).map(|s| serde_json::from_str::<Value>(&s).unwrap());
    let found = |q: &str| http_req(addr, "GET", &format!("/api/company/db?table=imported&query={q}"), None, Some(&admin_cookie)).json()["total"].clone();

    std::fs::write(cfg.workspace_dir.join("policy.md"), "# Returns\n\nBleachers ship in 6 weeks.\n\nCall Pat for rush orders.").unwrap();
    assert_eq!(run(json!({ "source": "policy", "file": "policy.md" })).unwrap()["rows"], 1);
    assert_eq!(found("rush%20orders"), 1);

    // A one-page PDF with a text layer, written by hand.
    let objs = ["<</Type/Catalog/Pages 2 0 R>>", "<</Type/Pages/Kids[3 0 R]/Count 1>>",
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 100]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>",
        "<</Length 56>>\nstream\nBT /F1 12 Tf 10 50 Td (Warranty lasts seven years) Tj ET\nendstream", "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>"];
    let mut pdf = String::from("%PDF-1.4\n");
    let mut offs = vec![];
    for (i, o) in objs.iter().enumerate() { offs.push(pdf.len()); pdf.push_str(&format!("{} 0 obj\n{o}\nendobj\n", i + 1)); }
    let xref = pdf.len();
    pdf.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1));
    for o in offs { pdf.push_str(&format!("{o:010} 00000 n \n")); }
    pdf.push_str(&format!("trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF", objs.len() + 1));
    std::fs::write(cfg.workspace_dir.join("warranty.pdf"), pdf).unwrap();
    assert_eq!(run(json!({ "source": "warranty", "file": "warranty.pdf" })).unwrap()["rows"], 1);
    assert_eq!(found("lasts"), 1, "{}", http_req(addr, "GET", "/api/company/db?table=imported&query=warranty.pdf", None, Some(&admin_cookie)).body);
}

#[test]
fn big_sources_more_file_types_and_scheduled_refresh() {
    let env = TestEnv::new("import-big");
    let addr = spawn_server(env.cfg.clone());
    let (admin_cookie, _pm, inst_cookie) = setup_multi_user(addr);
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let ctx = ToolCtx { library: lib, root_data_dir: env.cfg.data_dir.clone(), person_id: person_id_for(addr, &admin_cookie) };
    let cfg = find_person_cfg(&env.cfg, &ctx.person_id);
    let ws = &cfg.workspace_dir;
    let run = |args: Value| execute_tool_full(&cfg, &ctx, "import_records", &args).map(|s| serde_json::from_str::<Value>(&s).unwrap());

    // 120,000 rows (past the old 50,000 cap) with a quoted newline and quote in one cell.
    let mut big = String::from("id,note\n1,\"line one\nline two, \"\"quoted\"\"\"\n");
    for i in 2..=120_000 { big.push_str(&format!("{i},job {i}\n")); }
    std::fs::write(ws.join("big.csv"), &big).unwrap();
    assert_eq!(run(json!({ "source": "big", "file": "big.csv" })).unwrap()["rows"], 120_000);
    let hit = http_req(addr, "GET", "/api/company/db?table=imported&query=%22quoted%22&limit=5", None, Some(&admin_cookie)).json();
    assert_eq!(hit["total"], 1);
    assert_eq!(hit["rows"][0]["note"], "line one\nline two, \"quoted\"");
    let last = http_req(addr, "GET", "/api/company/db?table=imported&query=job%20119999", None, Some(&admin_cookie)).json();
    assert_eq!(last["total"], 1);

    // jsonl, mail archive, contacts.
    std::fs::write(ws.join("jobs.jsonl"), "{\"job\":\"J1\",\"site\":\"Dist 4 gym\"}\n{\"job\":\"J2\",\"site\":\"Library\",\"crew\":3}\n").unwrap();
    assert_eq!(run(json!({ "source": "jobs", "file": "jobs.jsonl" })).unwrap()["columns"], json!(["job", "site", "crew"]));
    std::fs::write(ws.join("old.mbox"), "From a@x Mon Jan 1 2018\nFrom: Pat <pat@school.edu>\nTo: bids@supplier.test\nSubject: Bleacher quote\n needed by May\nDate: Mon, 1 Jan 2018\n\nPlease quote 12 rows.\n\nFrom b@x Tue Jan 2 2018\nFrom: Lee <lee@town.org>\nSubject: Re: desks\n\nOk, thanks.\n").unwrap();
    assert_eq!(run(json!({ "source": "mail", "file": "old.mbox" })).unwrap()["rows"], 2);
    std::fs::write(ws.join("c.vcf"), "BEGIN:VCARD\nFN:Pat Kim\nEMAIL;TYPE=work:pat@school.edu\nTEL:555-0101\nORG:Dist 4;Facilities\nEND:VCARD\n").unwrap();
    assert_eq!(run(json!({ "source": "contacts", "file": "c.vcf" })).unwrap()["rows"], 1);
    // A calendar export: who is invited, how a series repeats, a folded line and a time zone on the start.
    std::fs::write(ws.join("cal.ics"), "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:e1\r\nSUMMARY:Friday restock \r\n review\r\nDTSTART;TZID=America/New_York:20261204T090000\r\nRRULE:FREQ=WEEKLY;BYDAY=FR\r\nORGANIZER;CN=Ana Brandt:mailto:ana@acme.example\r\nATTENDEE;CN=\"Sam Cole\";ROLE=REQ-PARTICIPANT:mailto:sam@acme.example\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:e2\r\nSUMMARY:Cleaning\\, Elm family\r\nDTSTART:20261207\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n").unwrap();
    assert_eq!(run(json!({ "source": "cal", "file": "cal.ics" })).unwrap()["rows"], 2);
    let q = |t: &str| http_req(addr, "GET", &format!("/api/company/db?table=imported&query={t}"), None, Some(&admin_cookie)).json();
    let ev = q("friday%20restock%20review");
    assert_eq!((ev["total"].as_u64(), ev["rows"][0]["start"].as_str(), ev["rows"][0]["recurrence"].as_str()), (Some(1), Some("2026-12-04T09:00"), Some("FREQ=WEEKLY;BYDAY=FR")), "{ev}");
    assert_eq!((ev["rows"][0]["organizer"].as_str(), ev["rows"][0]["attendees"].as_str()), (Some("Ana Brandt <ana@acme.example>"), Some("Sam Cole <sam@acme.example>")));
    assert_eq!(q("elm%20family")["rows"][0]["subject"], "Cleaning, Elm family");
    assert_eq!(q("bleacher%20quote%20needed")["total"], 1); // folded header joined
    assert_eq!(q("facilities")["total"], 1);
    assert_eq!(q("crew")["total"], 0);

    // A failed re-import leaves the old copy in place.
    assert!(run(json!({ "source": "jobs", "file": "missing.csv" })).is_err());
    assert_eq!(q("dist%204%20gym")["total"], 1);

    // Scheduled refresh: only admins can schedule; a changed file is picked up when due; a broken one is reported and keeps the old data.
    std::fs::write(ws.join("sched.csv"), "ref,total\nS1,10\n").unwrap();
    let root_ws = env.cfg.data_dir.join("workspace");
    std::fs::create_dir_all(&root_ws).unwrap();
    std::fs::write(root_ws.join("sched.csv"), "ref,total\nS1,10\n").unwrap();
    assert_eq!(http_req(addr, "POST", "/api/import/sources", Some(&json!({ "name": "sched", "file": "sched.csv", "every_hours": 6 }).to_string()), Some(&inst_cookie)).status, 403);
    let saved = http_req(addr, "POST", "/api/import/sources", Some(&json!({ "name": "sched", "file": "sched.csv", "every_hours": 6 }).to_string()), Some(&admin_cookie));
    assert_eq!(saved.status, 200, "{}", saved.body);
    assert_eq!(q("s1")["total"], 1);
    std::fs::write(root_ws.join("sched.csv"), "ref,total\nS1,10\nS2,20\n").unwrap();
    let mut told = Vec::new();
    let hours = |h: u64| ergon_rs::records::now_millis() + h * 3_600_000;
    assert_eq!(ergon_rs::import::sync_due(&env.cfg.data_dir, hours(1), |t, _| told.push(t.to_string())), 0, "not due yet");
    assert_eq!(ergon_rs::import::sync_due(&env.cfg.data_dir, hours(7), |t, _| told.push(t.to_string())), 1);
    assert_eq!(q("s2")["total"], 1);
    std::fs::remove_file(root_ws.join("sched.csv")).unwrap();
    ergon_rs::import::sync_due(&env.cfg.data_dir, hours(14), |t, _| told.push(t.to_string()));
    assert_eq!(told, ["Old data from sched was not refreshed"]);
    assert_eq!(q("s2")["total"], 1, "old data kept");
    let listed = http_req(addr, "GET", "/api/import/sources", None, Some(&admin_cookie)).json();
    let row = listed["sources"].as_array().unwrap().iter().find(|s| s["source"] == "sched").unwrap();
    assert!(row["saved"]["last_error"].as_str().unwrap().contains("could not open"));
    assert_eq!(http_req(addr, "DELETE", "/api/import/sources/sched", None, Some(&admin_cookie)).status, 200);
}
