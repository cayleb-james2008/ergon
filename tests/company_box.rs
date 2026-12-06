//! Proof for the company box: a computer's pairing code carries a one-time key for the private
//! network, a person's phone joins as theirs, a leaver's devices come off the network, and an
//! administrator's agent runs Coolify and the network only after a yes. The real server runs;
//! Headscale and Coolify are stand-ins that keep state and record every call.

use ergon_rs::library::Library;
use ergon_rs::tools::{execute_tool_full, ToolCtx};
use ergon_rs::{Config, Person};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

fn http(port: u16, method: &str, path: &str, body: Option<&Value>, cookie: &str) -> (u16, Value, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).unwrap();
    let mut raw = String::new();
    let _ = s.read_to_string(&mut raw);
    let (head, rest) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let set = head.lines().filter_map(|l| l.split_once("ergon_session=")).map(|(_, v)| format!("ergon_session={}", v.split(';').next().unwrap())).next().unwrap_or_default();
    (status, serde_json::from_str(rest).unwrap_or(Value::Null), set)
}

fn b64url_decode(s: &str) -> Vec<u8> {
    let val = |c: u8| b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_".iter().position(|x| *x == c).unwrap() as u32;
    let mut out = Vec::new();
    for chunk in s.as_bytes().chunks(4) {
        let n = chunk.iter().enumerate().fold(0u32, |a, (i, c)| a | val(*c) << (18 - 6 * i as u32));
        out.extend_from_slice(&[(n >> 16) as u8, (n >> 8) as u8, n as u8][..chunk.len() - 1]);
    }
    out
}

/// Every call a stand-in saw: method, path, authorization header, body.
type Calls = Arc<Mutex<Vec<(String, String, String, Value)>>>;

/// A stand-in HTTP service: `answer` gets each call and returns the JSON to send back.
fn stand_in(answer: impl Fn(&str, &str, &Value) -> Value + Send + 'static) -> (String, Calls) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let calls: Calls = Arc::default();
    let seen = calls.clone();
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut line = String::new();
            r.read_line(&mut line).unwrap();
            let mut parts = line.split_whitespace();
            let (method, path) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
            let (mut len, mut auth) = (0, String::new());
            loop {
                let mut h = String::new();
                r.read_line(&mut h).unwrap();
                if h.trim().is_empty() {
                    break;
                }
                let (k, v) = h.split_once(':').unwrap();
                match k.to_ascii_lowercase().as_str() {
                    "content-length" => len = v.trim().parse().unwrap(),
                    "authorization" => auth = v.trim().to_string(),
                    _ => {}
                }
            }
            let mut buf = vec![0; len];
            r.read_exact(&mut buf).unwrap();
            let body: Value = serde_json::from_slice(&buf).unwrap_or(Value::Null);
            let out = answer(&method, &path, &body).to_string();
            seen.lock().unwrap().push((method, path, auth, body));
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len());
        }
    });
    (base, calls)
}

/// Headscale's users and nodes, as the stand-in keeps them.
#[derive(Default)]
struct Net {
    users: Vec<(String, String)>,
    nodes: Vec<(String, String)>,
    policy: String,
    next: u32,
}

fn headscale(net: Arc<Mutex<Net>>) -> (String, Calls) {
    stand_in(move |method, path, body| {
        let mut n = net.lock().unwrap();
        n.next += 1;
        let id = n.next.to_string();
        let user_json = |(id, name): &(String, String)| json!({"id": id, "name": name});
        match (method, path.split('?').next().unwrap()) {
            ("GET", "/api/v1/user") => {
                let want = path.split("name=").nth(1).unwrap_or("");
                json!({"users": n.users.iter().filter(|u| u.1 == want).map(user_json).collect::<Vec<_>>()})
            }
            ("POST", "/api/v1/user") => {
                let u = (id, body["name"].as_str().unwrap().to_string());
                n.users.push(u.clone());
                json!({"user": user_json(&u)})
            }
            ("POST", "/api/v1/preauthkey") => {
                let owner = n.users.iter().find(|u| json!(u.0) == body["user"]).expect("key for a known user").1.clone();
                n.nodes.push((id.clone(), owner)); // the computer that uses this key, already joined
                json!({"preAuthKey": {"key": format!("hskey-auth-{id}")}})
            }
            ("POST", "/api/v1/auth/register") => {
                n.nodes.push((id, body["user"].as_str().unwrap().to_string()));
                json!({})
            }
            ("GET", "/api/v1/node") => {
                let want = path.split("user=").nth(1).unwrap_or("");
                json!({"nodes": n.nodes.iter().filter(|x| x.1 == want).map(|x| json!({"id": x.0, "user": {"name": x.1}})).collect::<Vec<_>>()})
            }
            ("DELETE", p) if p.starts_with("/api/v1/node/") => {
                n.nodes.retain(|x| x.0 != p["/api/v1/node/".len()..]);
                json!({})
            }
            ("DELETE", p) if p.starts_with("/api/v1/user/") => {
                n.users.retain(|x| x.0 != p["/api/v1/user/".len()..]);
                json!({})
            }
            ("GET", "/api/v1/policy") => json!({"policy": n.policy}),
            ("PUT", "/api/v1/policy") => {
                n.policy = body["policy"].as_str().unwrap().to_string();
                json!({"policy": n.policy})
            }
            _ => json!({}),
        }
    })
}

#[test]
fn the_box_network_follows_people_and_box_changes_wait_for_a_yes() {
    let net: Arc<Mutex<Net>> = Arc::default();
    let (hs_url, hs_calls) = headscale(net.clone());
    let (coolify_url, coolify_calls) = stand_in(|_, path, _| json!({"answered": path}));
    std::env::set_var("ERGON_HEADSCALE_URL", &hs_url);
    std::env::set_var("ERGON_HEADSCALE_KEY", "hs-api-key");
    std::env::set_var("ERGON_HEADSCALE_PUBLIC_URL", "https://hs.box.test");
    std::env::set_var("ERGON_COOLIFY_URL", &coolify_url);
    std::env::set_var("ERGON_COOLIFY_TOKEN", "coolify-token");

    let root = std::env::temp_dir().join(format!("ergon-box-{}", std::process::id()));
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
    let _policy = ergon_rs::tripwire::ScopedLocalPolicy::new(&cfg.data_dir, Some(true), Some(true));
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let c = cfg.clone();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve_with_gate(l, c, None);
    });
    std::thread::sleep(std::time::Duration::from_millis(80));
    let (st, v, admin_cookie) = http(port, "POST", "/api/auth/setup", Some(&json!({"username": "admin", "password": "AdminPassword123", "display_name": "Ada Admin", "email": "ada@demo.example"})), "");
    assert_eq!(st, 201, "{v}");
    let admin = Person { id: v["user"]["person_id"].as_str().unwrap().into(), name: "Ada Admin".into(), role: "admin".into() };
    let mut people = Vec::new();
    for (username, name) in [("jo.lee", "Jo Lee"), ("sam", "Sam Successor")] {
        let (st, v, _) = http(port, "POST", "/api/auth/users", Some(&json!({"username": username, "password": "Passw0rd-long-1", "role": "member", "display_name": name, "email": format!("{username}@demo.example")})), &admin_cookie);
        assert_eq!(st, 201, "{v}");
        people.push(Person { id: v["user"]["person_id"].as_str().unwrap().into(), name: name.into(), role: "member".into() });
    }
    let jo = people[0].clone();
    let lib = Arc::new(Mutex::new(Library::load(&cfg.data_dir)));
    let tool = |who: &Person, name: &str, args: Value| {
        let ctx = ToolCtx { library: lib.clone(), root_data_dir: cfg.data_dir.clone(), person_id: who.id.clone() };
        execute_tool_full(&cfg.person_config(who), &ctx, name, &args)
    };

    // Jo's computer: the one pairing code also carries a one-time key for Jo's own network account.
    let (st, v, _) = http(port, "POST", "/api/management/installer/token", Some(&json!({"owner_person_id": jo.id})), &admin_cookie);
    assert_eq!(st, 200, "{v}");
    let code = v["pairing_code"].as_str().unwrap();
    let inside: Value = serde_json::from_slice(&b64url_decode(code.strip_prefix("ergonpair1.").unwrap())).unwrap();
    let net_user = net.lock().unwrap().users[0].1.clone();
    assert!(net_user.starts_with("jo-lee-"), "{net_user}");
    assert_eq!(inside["net"]["server"], "https://hs.box.test");
    assert!(inside["net"]["key"].as_str().unwrap().starts_with("hskey-auth-"));
    let key_call = hs_calls.lock().unwrap().iter().find(|c| c.1 == "/api/v1/preauthkey").cloned().unwrap();
    assert_eq!(key_call.2, "Bearer hs-api-key");
    assert_eq!((key_call.3["reusable"].clone(), key_call.3["ephemeral"].clone()), (json!(false), json!(false)));
    assert!(key_call.3["expiration"].as_str().unwrap().ends_with('Z'));

    // Jo's phone: Jo pastes the sign-in link the phone shows, and it joins as Jo's.
    let bad = tool(&jo, "add_my_phone", json!({"code": "https://mail.google.com/"})).unwrap_err();
    assert!(bad.contains("not the sign-in code"), "{bad}");
    let ok = tool(&jo, "add_my_phone", json!({"code": "https://hs.box.test/register/AbCdEf123456"})).unwrap();
    assert!(ok.contains("Jo Lee"), "{ok}");
    assert!(hs_calls.lock().unwrap().iter().any(|c| c.1 == "/api/v1/auth/register" && c.3 == json!({"user": net_user, "authId": "AbCdEf123456"})));
    assert_eq!(net.lock().unwrap().nodes.len(), 2);

    // A driver with only a phone cannot reach Ergon yet, so an administrator adds it from the People page.
    let (_, page, _) = http(port, "GET", "/api/management/it/changes", None, &admin_cookie);
    assert_eq!(page["network"], "https://hs.box.test");
    let (_, users, _) = http(port, "GET", "/api/auth/users", None, &admin_cookie);
    let sam_user = users["users"].as_array().unwrap().iter().find(|u| u["person_id"] == people[1].id.as_str()).unwrap()["id"].clone();
    let phone = json!({"user_id": sam_user, "code": "https://hs.box.test/register/SamFirstPhone"});
    let (_, _, sam_cookie) = http(port, "POST", "/api/auth/login", Some(&json!({"username": "sam", "password": "Passw0rd-long-1"})), "");
    assert_eq!(http(port, "POST", "/api/management/people/phone", Some(&phone), &sam_cookie).0, 403, "only an administrator adds someone's phone");
    assert_eq!(net.lock().unwrap().nodes.len(), 2);
    let (st, v, _) = http(port, "POST", "/api/management/people/phone", Some(&phone), &admin_cookie);
    assert_eq!(st, 200, "{v}");
    assert!(v["outcome"].as_str().unwrap().contains("Sam Successor"), "{v}");
    assert_eq!(net.lock().unwrap().nodes.len(), 3);
    assert_eq!(http(port, "POST", "/api/management/people/phone", Some(&json!({"user_id": "nobody", "code": "AbCdEf123456"})), &admin_cookie).0, 400);

    // Jo leaves: the checklist names the network, and a yes takes both devices off it.
    tool(&admin, "request_it_change", json!({"kind": "leaver", "user": "jo.lee@demo.example", "successor": "sam@demo.example"})).unwrap();
    let (_, all, _) = http(port, "GET", "/api/decisions", None, &admin_cookie);
    let card = all["decisions"].as_array().unwrap().iter().find(|d| d["kind"] == "it_change" && d["status"] == "pending").unwrap().clone();
    assert!(card["steps"].as_array().unwrap().iter().any(|s| s["text"].as_str().unwrap().contains("off the company network")), "{card}");
    let (_, done, _) = http(port, "POST", &format!("/api/decisions/{}/approve", card["id"].as_str().unwrap()), None, &admin_cookie);
    assert!(done.to_string().contains("Took 2 of Jo Lee's devices off the company network"), "{done}");
    assert_eq!({ let n = net.lock().unwrap(); (n.nodes.len(), n.users.len()) }, (1, 1), "only Sam's phone stays");

    // Admins' devices land in the admins group (every port on the box); everyone else's do not.
    net.lock().unwrap().policy = r#"{"groups": {"group:admins": ["admin@"]}, "acls": []}"#.into();
    tool(&admin, "add_my_phone", json!({"code": "https://hs.box.test/register/AdminPhone99"})).unwrap();
    let admin_net = net.lock().unwrap().users.last().unwrap().1.clone();
    let groups = |n: &Net| serde_json::from_str::<Value>(&n.policy).unwrap()["groups"]["group:admins"].clone();
    assert_eq!(groups(&net.lock().unwrap()), json!(["admin@", format!("{admin_net}@")]));
    tool(&people[1], "add_my_phone", json!({"code": "https://hs.box.test/register/SamPhone1111"})).unwrap();
    assert_eq!(groups(&net.lock().unwrap()).as_array().unwrap().len(), 2, "a member is never an admin on the network");

    // The box: only an administrator's agent; reading is free; a change waits for a yes.
    let sam = people[1].clone();
    assert!(tool(&sam, "manage_box", json!({"service": "coolify", "path": "/api/v1/applications"})).unwrap_err().contains("only an administrator"));
    assert!(tool(&admin, "manage_box", json!({"service": "coolify", "path": "/etc/passwd"})).unwrap_err().contains("/api/v1/"));
    let read = tool(&admin, "manage_box", json!({"service": "coolify", "path": "/api/v1/applications"})).unwrap();
    assert!(read.contains("/api/v1/applications"), "{read}");
    let body = json!({"name": "crm", "domains": "https://crm.box.test"});
    assert!(tool(&admin, "manage_box", json!({"service": "coolify", "method": "POST", "path": "/api/v1/applications/public", "body": body})).unwrap_err().contains("why"));
    let asked = tool(&admin, "manage_box", json!({"service": "coolify", "method": "POST", "path": "/api/v1/applications/public", "body": body, "why": "Add the CRM app the sales team asked for"})).unwrap();
    assert!(asked.starts_with("waiting"), "{asked}");
    assert_eq!(coolify_calls.lock().unwrap().len(), 1, "asking sends nothing");
    let (_, all, _) = http(port, "GET", "/api/decisions", None, &admin_cookie);
    let card = all["decisions"].as_array().unwrap().iter().find(|d| d["kind"] == "box_change").unwrap().clone();
    assert_eq!(card["summary"], "Add the CRM app the sales team asked for");
    let (_, done, _) = http(port, "POST", &format!("/api/decisions/{}/approve", card["id"].as_str().unwrap()), None, &admin_cookie);
    assert!(done.to_string().contains("Done. The box answered"), "{done}");
    let sent = coolify_calls.lock().unwrap().last().cloned().unwrap();
    assert_eq!((sent.0.as_str(), sent.1.as_str(), sent.2.as_str(), &sent.3), ("POST", "/api/v1/applications/public", "Bearer coolify-token", &body));
    let _ = std::fs::remove_dir_all(&root);
}
