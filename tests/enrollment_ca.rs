//! The same explicitly trusted CA must work for both enrollment and the node tunnel.
use ergon_rs::{desktop_control, tls};
use serde_json::Value;
use std::{net::TcpListener, path::PathBuf, process::{Child, Command, Stdio}, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

struct Server(Child);
impl Drop for Server { fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); } }

#[test]
fn enrollment_honors_an_explicit_ca_and_rejects_untrusted_tls() {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"))
        .join("test-data").join(format!("enrollment-ca-{}-{nonce}", std::process::id()));
    let hub = root.join("hub");
    let employee = root.join("employee");
    std::fs::create_dir_all(&hub).unwrap();
    let (cert, key) = tls::ensure_self_signed_cert(&root.join("tls"), &[]).unwrap();
    let token = desktop_control::mint_pair_token(&hub, "worker", "admin", "test", Some(600)).unwrap();
    let token = token["token"].as_str().unwrap();
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let child = Command::new(env!("CARGO_BIN_EXE_ergon"))
        .args(["--mode", "manager", "--host", "127.0.0.1", "--port", &port.to_string(), "--data"])
        .arg(&hub).arg("--tls-cert").arg(&cert).arg("--tls-key").arg(&key)
        .env("ERGON_NO_OPEN", "1").env("ERGON_UPDATE_MODE", "off")
        .env_remove("ERGON_HUB_CA_CERT").env_remove("ERGON_TRUST_PROXY").env_remove("ERGON_PUBLIC_URL")
        .stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    let server = Server(child);
    let deadline = Instant::now() + Duration::from_secs(15);
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(Instant::now() < deadline, "test hub did not start");
        std::thread::sleep(Duration::from_millis(50));
    }
    let url = format!("https://127.0.0.1:{port}");
    let client = |trust: bool| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_ergon"));
        cmd.args(["node-agent", "--enroll", "--hub", &url, "--token", token, "--name", "Test PC", "--data"])
            .arg(&employee).env_remove("ERGON_HUB_CA_CERT");
        if trust { cmd.env("ERGON_HUB_CA_CERT", &cert); }
        cmd.output().unwrap()
    };
    let untrusted = client(false);
    assert!(!untrusted.status.success(), "untrusted certificate must fail");
    assert!(!employee.join("node_identity.json").exists());
    let missing_ca = Command::new(env!("CARGO_BIN_EXE_ergon"))
        .args(["node-agent", "--enroll", "--hub", &url, "--token", token, "--name", "Test PC", "--data"])
        .arg(&employee).env("ERGON_HUB_CA_CERT", root.join("missing-ca.pem")).output().unwrap();
    assert!(!missing_ca.status.success());
    assert!(String::from_utf8_lossy(&missing_ca.stderr).contains("configured hub CA"));
    assert!(!employee.join("node_identity.json").exists());
    let trusted = client(true);
    assert!(trusted.status.success(), "{}", String::from_utf8_lossy(&trusted.stderr));
    let identity: Value = serde_json::from_slice(&std::fs::read(employee.join("node_identity.json")).unwrap()).unwrap();
    assert_eq!(identity["owner_person_id"], "worker");
    assert_eq!(identity["hub_url"], url);
    // A later process, such as a Windows scheduled task, has no inherited
    // setup environment. Its saved public CA must still authenticate the hub.
    let second_employee = root.join("second-employee");
    std::fs::create_dir_all(&second_employee).unwrap();
    std::fs::copy(&cert, second_employee.join("hub-ca.pem")).unwrap();
    let second_token = desktop_control::mint_pair_token(&hub, "worker", "admin", "test", Some(600)).unwrap();
    let saved_ca = Command::new(env!("CARGO_BIN_EXE_ergon"))
        .args(["node-agent", "--enroll", "--hub", &url, "--token", second_token["token"].as_str().unwrap(), "--name", "Second PC", "--data"])
        .arg(&second_employee).env_remove("ERGON_HUB_CA_CERT").output().unwrap();
    assert!(saved_ca.status.success(), "{}", String::from_utf8_lossy(&saved_ca.stderr));
    drop(server);
    std::fs::remove_dir_all(root).unwrap();
}
