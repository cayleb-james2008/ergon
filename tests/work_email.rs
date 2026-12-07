//! Work-only email: a connected personal mailbox keeps mail from the company's domains and nothing else.
//! The mock IMAP server ignores the FROM search on purpose, so the proof is that the connector itself
//! drops outside senders before anything reaches disk.

use ergon_rs::{connectors, tripwire, Config};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const WORK: &str = "From: \"Ray Estimator\" <ray@rhlco.com>\r\nTo: me@gmail.com\r\nSubject: Change request 4471\r\nMessage-ID: <w1@rhlco.com>\r\nContent-Type: text/plain\r\n\r\nPlease move the delivery to Friday.\r\n";
const SUB: &str = "From: it@mail.rhlco.com\r\nTo: me@gmail.com\r\nSubject: Password reminder\r\nMessage-ID: <w2@rhlco.com>\r\nContent-Type: text/plain\r\n\r\nSubdomain mail counts.\r\n";
const OUTSIDE: &str = "From: deals@shop.example\r\nTo: me@gmail.com\r\nSubject: Flash sale\r\nMessage-ID: <o1@shop.example>\r\nContent-Type: text/plain\r\n\r\nSECRET-OUTSIDE-BODY buy now.\r\n";
const SPOOF: &str = "From: \"boss@rhlco.com\" <evil@shop.example>\r\nTo: me@gmail.com\r\nSubject: Wire money\r\nMessage-ID: <o2@shop.example>\r\nContent-Type: text/plain\r\n\r\nSECRET-SPOOF-BODY send funds.\r\n";
const LOOKALIKE: &str = "From: ray@rhlco.com.evil.net\r\nTo: me@gmail.com\r\nSubject: Lookalike\r\nMessage-ID: <o3@evil.net>\r\nContent-Type: text/plain\r\n\r\nSECRET-LOOKALIKE-BODY.\r\n";
const MIXED: &str = "From: ray@rhlco.com, spy@shop.example\r\nTo: me@gmail.com\r\nSubject: Two senders\r\nMessage-ID: <o4@x>\r\nContent-Type: text/plain\r\n\r\nSECRET-MIXED-BODY.\r\n";

/// A tiny IMAP server holding five messages; it answers every SEARCH with all of them.
fn mock_imap() -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let log = Arc::new(Mutex::new(Vec::new()));
    let seen = log.clone();
    std::thread::spawn(move || {
        let mails = [WORK, SUB, OUTSIDE, SPOOF, LOOKALIKE, MIXED];
        for stream in listener.incoming().flatten() {
            let (mut w, mut r) = (stream.try_clone().unwrap(), BufReader::new(stream));
            let _ = w.write_all(b"* OK ready\r\n");
            let mut line = String::new();
            while r.read_line(&mut line).unwrap_or(0) > 0 {
                let cmd = line.trim_end().to_string();
                line.clear();
                let (tag, rest) = cmd.split_once(' ').unwrap_or((&cmd, ""));
                seen.lock().unwrap().push(rest.to_string());
                let up = rest.to_ascii_uppercase();
                if up.starts_with("UID SEARCH") {
                    let ids: Vec<String> = (1..=mails.len()).map(|i| i.to_string()).collect();
                    let _ = write!(w, "* SEARCH {}\r\n{tag} OK done\r\n", ids.join(" "));
                } else if let Some(n) = up.strip_prefix("UID FETCH ").and_then(|t| t.split(' ').next()?.parse::<usize>().ok()) {
                    let m = mails[n - 1];
                    let _ = write!(w, "* {n} FETCH (UID {n} BODY[] {{{}}}\r\n{m})\r\n{tag} OK done\r\n", m.len());
                } else if up == "LOGOUT" {
                    let _ = write!(w, "* BYE\r\n{tag} OK bye\r\n");
                    break;
                } else {
                    let _ = write!(w, "{tag} OK done\r\n");
                }
                let _ = w.flush();
            }
        }
    });
    (port, log)
}

fn test_cfg(name: &str) -> (PathBuf, Config) {
    let root = std::env::temp_dir().join(format!("ergon-work-email-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (data_dir, workspace_dir) = (root.join("data"), root.join("workspace"));
    let cfg = Config { memory_path: data_dir.join("memory.md"), data_dir, workspace_dir, model_base_url: "http://127.0.0.1:9".into(), model_id: "t".into(), api_key: None };
    cfg.ensure_dirs().unwrap();
    (root, cfg)
}

fn everything_on_disk(root: &Path) -> String {
    fn walk(p: &Path, out: &mut String) {
        for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
            let path = e.path();
            if path.is_dir() { walk(&path, out) } else { out.push_str(&String::from_utf8_lossy(&std::fs::read(&path).unwrap_or_default())) }
        }
    }
    let mut s = String::new();
    walk(root, &mut s);
    s
}

#[test]
fn outside_senders_are_never_stored() {
    let (root, cfg) = test_cfg("poll");
    let _policy = tripwire::ScopedLocalPolicy::new(&cfg.data_dir, Some(true), Some(true));
    let (port, log) = mock_imap();
    let made = connectors::create_trigger(
        &cfg.data_dir,
        &cfg.data_dir,
        &json!({"name": "Work email", "kind": "imap_poll", "imap_config": {
            "host": "127.0.0.1", "port": port, "security": "plain_loopback_test", "mark_seen": false,
            "username_secret_key": "u", "password_secret_key": "p", "allowed_domains": ["rhlco.com"]},
            "secrets": {"u": "me@gmail.com", "p": "app-password-1"}}),
    )
    .unwrap();
    let id = made["trigger"]["id"].as_str().unwrap();
    let events = connectors::poll_imap_trigger_now(&cfg, id).unwrap();
    let mut subjects: Vec<_> = events.iter().map(|e| e.subject.as_str()).collect();
    subjects.sort();
    assert_eq!(subjects, ["Change request 4471", "Password reminder"]);

    let disk = everything_on_disk(&root);
    assert!(disk.contains("Please move the delivery to Friday."));
    for outside in ["SECRET-OUTSIDE-BODY", "SECRET-SPOOF-BODY", "SECRET-LOOKALIKE-BODY", "SECRET-MIXED-BODY", "deals@shop.example", "Flash sale", "Wire money"] {
        assert!(!disk.contains(outside), "{outside} was stored");
    }
    // Read-only: nothing was marked read, moved or deleted, and the server was asked for work mail only.
    let cmds = log.lock().unwrap().join("\n").to_ascii_uppercase();
    assert!(!cmds.contains("STORE") && !cmds.contains("EXPUNGE") && !cmds.contains("DELETE") && !cmds.contains("COPY"));
    assert!(cmds.contains("UID SEARCH ALL FROM \"RHLCO.COM\""), "{cmds}");
    // Polling again adds nothing.
    assert!(connectors::poll_imap_trigger_now(&cfg, id).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_filter_with_no_usable_domain_is_refused_not_opened_up() {
    let (root, cfg) = test_cfg("bad");
    let body = json!({"kind": "imap_poll", "imap_config": {"host": "127.0.0.1", "security": "plain_loopback_test", "allowed_domains": ["", "nodomain"]}});
    assert_eq!(connectors::create_trigger(&cfg.data_dir, &cfg.data_dir, &body).unwrap_err().0, 400);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn connect_email_guesses_the_server_and_only_admins_change_domains() {
    let (root, cfg) = test_cfg("connect");
    let d = &cfg.data_dir;
    assert_eq!(connectors::email_status(d, "me@gmail.com")["guess_host"], json!("imap.gmail.com"));
    assert_eq!(connectors::email_status(d, "me@icloud.com")["guess_host"], json!("imap.mail.me.com"));
    assert_eq!(connectors::email_status(d, "me@work.example")["guess_host"], Value::Null);
    assert_eq!(connectors::connect_email(d, d, &json!({"address": "me@work.example", "password": "x"}), true).unwrap_err().0, 400);
    assert_eq!(connectors::connect_email(d, d, &json!({"address": "nonsense", "password": "x"}), true).unwrap_err().0, 400);

    let personal = json!({"address": "Me@Gmail.com", "password": "abcd efgh ijkl mnop", "allowed_domains": "evil.example"});
    assert_eq!(connectors::connect_email(d, d, &personal, false).unwrap_err().0, 400, "a non-admin cannot name the company domain");
    let ok = connectors::connect_email(d, d, &json!({"address": "me@acme.example", "password": "abcd efgh ijkl mnop", "host": "imap.acme.example", "allowed_domains": "evil.example"}), false).unwrap();
    assert_eq!(ok["allowed_domains"], json!(["acme.example"]), "a non-admin cannot widen the filter; it starts as their own domain");
    let st = connectors::email_status(d, "");
    assert_eq!((st["connected"].clone(), st["address"].clone(), st["host"].clone()), (json!(true), json!("me@acme.example"), json!("imap.acme.example")));

    let ok = connectors::connect_email(d, d, &json!({"address": "me@gmail.com", "password": "abcdefghijklmnop", "allowed_domains": "acme.example, @partner.example"}), true).unwrap();
    assert_eq!(ok["allowed_domains"], json!(["acme.example", "partner.example"]));
    let triggers = connectors::list_connectors_json(d, &ergon_rs::load_workspace_policy(d));
    assert_eq!(triggers["triggers"].as_array().unwrap().len(), 1, "reconnecting replaces, never doubles");
    // Known providers also get a send connector, always held for approval.
    assert_eq!(triggers["outbound"][0]["smtp_config"]["host"], json!("smtp.gmail.com"));
    assert_eq!(triggers["outbound"][0]["require_approval"], json!(true));

    connectors::disconnect_email(d).unwrap();
    assert_eq!(connectors::email_status(d, "")["connected"], json!(false));
    assert!(connectors::list_connectors_json(d, &ergon_rs::load_workspace_policy(d))["outbound"].as_array().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

/// A stand-in SMTP server that counts what it is asked to send.
fn mock_smtp() -> (u16, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let got: Arc<Mutex<Vec<String>>> = Arc::default();
    let g = got.clone();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let (g, mut w) = (g.clone(), st.try_clone().unwrap());
            std::thread::spawn(move || {
                let mut r = BufReader::new(st);
                let _ = w.write_all(b"220 mock\r\n");
                let (mut line, mut msg) = (String::new(), String::new());
                loop {
                    line.clear();
                    if r.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    let up = line.trim_end().to_ascii_uppercase();
                    if up.starts_with("EHLO") {
                        let _ = w.write_all(b"250-mock\r\n250 AUTH PLAIN LOGIN\r\n");
                    } else if up.starts_with("AUTH") {
                        let _ = w.write_all(b"235 ok\r\n");
                    } else if up == "DATA" {
                        let _ = w.write_all(b"354 go\r\n");
                        msg.clear();
                        loop {
                            let mut d = String::new();
                            if r.read_line(&mut d).unwrap_or(0) == 0 || d == ".\r\n" {
                                break;
                            }
                            msg.push_str(&d);
                        }
                        g.lock().unwrap().push(msg.clone());
                        let _ = w.write_all(b"250 queued\r\n");
                    } else if up == "QUIT" {
                        let _ = w.write_all(b"221 bye\r\n");
                        break;
                    } else {
                        let _ = w.write_all(b"250 ok\r\n");
                    }
                }
            });
        }
    });
    (port, got)
}

#[test]
fn an_email_the_agent_writes_leaves_only_after_the_yes_button() {
    std::env::set_var("ERGON_MAIL_SEND", "on");
    std::env::set_var("ERGON_ALLOW_LOCAL_CONNECTORS", "1");
    let (root, cfg) = test_cfg("send");
    let d = &cfg.data_dir;
    let (port, sent) = mock_smtp();
    connectors::connect_email(d, d, &json!({"address": "cayleb@work.example", "password": "pw", "host": "imap.work.example", "smtp_host": "127.0.0.1", "smtp_security": "plain_loopback_test"}), true).unwrap();
    // plain_loopback_test uses port 2525 unless told; point the saved connector at the stand-in.
    let mut store: Value = serde_json::from_str(&std::fs::read_to_string(d.join("connectors.json")).unwrap()).unwrap();
    store["outbound"][0]["smtp_config"]["port"] = json!(port);
    std::fs::write(d.join("connectors.json"), store.to_string()).unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let c = cfg.clone();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve(l, c);
    });
    std::thread::sleep(std::time::Duration::from_millis(80));

    let mail = |subject: &str| json!({"to": "rob@rhlco.com", "subject": subject, "body": "Rob, the numbers are attached to the board."});
    let held = |subject: &str| match connectors::invoke_connector_for_agent(&cfg, "work-email-send", &mail(subject), None, "t1").unwrap() {
        connectors::InvokeOutcome::Held { decision_id, .. } => decision_id,
        connectors::InvokeOutcome::Delivered(_) => panic!("an agent email went out without a yes"),
    };
    let (yes, no) = (held("Yes"), held("No"));
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(sent.lock().unwrap().is_empty(), "nothing leaves before a button is pressed");

    let post = |path: String| {
        let mut s = std::net::TcpStream::connect(addr).unwrap();
        write!(s, "POST {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        let mut out = String::new();
        std::io::Read::read_to_string(&mut s, &mut out).unwrap();
        out
    };
    assert!(post(format!("/api/decisions/{no}/deny")).contains(" 200 "));
    assert!(sent.lock().unwrap().is_empty(), "denied means never sent");
    assert!(post(format!("/api/decisions/{yes}/approve")).contains(" 200 "));
    let got = sent.lock().unwrap().join("\n");
    assert!(got.contains("Subject: Yes") && got.contains("rob@rhlco.com") && got.contains("From: <cayleb@work.example>") && !got.contains("Subject: No"), "{got}");
    let _ = std::fs::remove_dir_all(&root);
}
