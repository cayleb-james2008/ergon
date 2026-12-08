//! Installing a tool into its own folder without running anything of its own, and starting it once with the
//! network cut off to see that it works and lists what it can do.
//!
//! The cut-off is a kernel filter (seccomp) put on the program before it starts: it can no longer open any
//! socket, so it reaches neither a network nor another program that would use one for it. It works for any
//! user, inside a container, with no extra rights. It does not stop the program reading files it can already read; that is
//! why the code is read before it is ever run.

use super::checks::Trial;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const INSTALL_SECS: u64 = 240;
const TRIAL_SECS: u64 = 25;
const MAX_PARTS: usize = 400;
const KEEP_ENV: &[&str] = &["PATH", "LANG", "LC_ALL", "TMPDIR", "TEMP", "TMP", "SYSTEMROOT", "HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY", "http_proxy", "https_proxy", "no_proxy", "SSL_CERT_FILE", "NODE_EXTRA_CA_CERTS"];

pub fn locate(program: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(program)).find(|p| p.is_file())
}

fn clean_env(cmd: &mut Command, home: &Path) {
    cmd.env_clear().env("HOME", home).env("USERPROFILE", home);
    for k in KEEP_ENV {
        if let Some(v) = std::env::var_os(k) {
            cmd.env(k, v);
        }
    }
}

/// Puts `package@version` and what it needs under `dir`, exactly as npm lists them and without running any of
/// their install scripts. Returns every installed package as (name, version).
pub fn install(dir: &Path, package: &str, version: &str, npm_registry: &str) -> Result<Vec<(String, String)>, String> {
    let npm = locate("npm").ok_or("this computer has no Node.js (npm), which npm tools need")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
    let home = dir.join(".home");
    std::fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(npm);
    clean_env(&mut cmd, &home);
    cmd.args(["install", "--ignore-scripts", "--omit=dev", "--omit=optional", "--no-audit", "--no-fund", "--no-update-notifier", "--prefix"])
        .arg(dir)
        .arg(format!("{package}@{version}"))
        .env("npm_config_registry", npm_registry)
        .env("npm_config_cache", home.join("cache"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("could not start npm: {e}"))?;
    let end = Instant::now() + Duration::from_secs(INSTALL_SECS);
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(s) => break s,
            None if Instant::now() > end => {
                let _ = child.kill();
                return Err("installing it took more than four minutes".to_string());
            }
            None => std::thread::sleep(Duration::from_millis(100)),
        }
    };
    if !status.success() {
        let mut err = String::new();
        if let Some(mut s) = child.stderr.take() {
            let _ = std::io::Read::read_to_string(&mut s, &mut err);
        }
        // npm 10 and later write "npm error ...", older ones "npm ERR! ...": the first two lines say what went wrong.
        let why: Vec<&str> = err.lines().filter_map(|l| l.trim().strip_prefix("npm error").or_else(|| l.trim().strip_prefix("npm ERR!"))).map(str::trim).filter(|l| !l.is_empty() && !l.contains("complete log") && !l.contains("log file")).take(2).collect();
        let why: String = why.join("; ").chars().take(200).collect();
        return Err(format!("npm could not install it: {}", if why.is_empty() { "unknown reason" } else { &why }));
    }
    let _ = std::fs::remove_dir_all(&home);
    let parts = parts(dir)?;
    if parts.len() > MAX_PARTS {
        return Err(format!("it needs {} other packages, too many to check", parts.len()));
    }
    Ok(parts)
}

/// Every package the install holds, from the lock file npm wrote.
pub fn parts(dir: &Path) -> Result<Vec<(String, String)>, String> {
    let lock: Value = std::fs::read(dir.join("package-lock.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).ok_or("npm left no record of what it installed")?;
    Ok(lock["packages"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| !k.is_empty())
        .filter_map(|(k, v)| Some((k.rsplit("node_modules/").next()?.to_string(), v["version"].as_str()?.to_string())))
        .collect())
}

/// The program the installed tool starts: its `bin`, inside its own folder.
pub fn program(dir: &Path, package: &str, bin: &str) -> Result<PathBuf, String> {
    let root = dir.join("node_modules").join(package);
    let p = root.join(bin.trim_start_matches("./"));
    let (real_root, real) = (root.canonicalize().map_err(|_| "it installed no files")?, p.canonicalize().map_err(|_| format!("its program ({bin}) is missing"))?);
    real.starts_with(&real_root).then_some(real).ok_or_else(|| "its program points outside its own folder".to_string())
}

/// Starts the program with the network cut off, asks what it can do, and stops it.
/// The second value is the actions it listed, as (name, description).
pub fn trial(program: &Path, work: &Path) -> (Trial, Vec<(String, String)>) {
    let Some(node) = locate("node") else { return (Trial::Unavailable("this computer has no Node.js".into()), vec![]) };
    let mut cmd = Command::new(node);
    clean_env(&mut cmd, work);
    cmd.arg(program).current_dir(work).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Err(why) = cut_off_network(&mut cmd) {
        return (Trial::Unavailable(why), vec![]);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return (Trial::Unavailable(format!("it could not be started in the sandbox: {e}")), vec![]),
    };
    let (Some(mut stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else { return (Trial::Failed("no way to talk to it".into()), vec![]) };
    // Its last words, kept short: they say why a program that closed was unhappy.
    let said = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let said_in = said.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok).take(200) {
            if !line.trim().is_empty() {
                *said_in.lock().unwrap() = line;
            }
        }
    });
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok).take(200) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let end = Instant::now() + Duration::from_secs(TRIAL_SECS);
    let out = (|| {
        ask(&mut stdin, &rx, end, 1, "initialize", json!({"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "ergon-check", "version": "1"}}))?;
        let _ = writeln!(stdin, "{}", json!({"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}}));
        ask(&mut stdin, &rx, end, 2, "tools/list", json!({}))
    })();
    let _ = child.kill();
    let _ = child.wait();
    match out {
        Ok(r) => {
            let tools: Vec<(String, String)> = r["tools"].as_array().into_iter().flatten().filter_map(|t| Some((t["name"].as_str()?.to_string(), t["description"].as_str().unwrap_or("").chars().take(160).collect()))).collect();
            if tools.is_empty() { (Trial::Failed("it started but listed no actions".into()), tools) } else { (Trial::Listed(tools.len()), tools) }
        }
        Err(e) => {
            std::thread::sleep(Duration::from_millis(50));
            let last: String = said.lock().unwrap().chars().filter(|c| !c.is_control()).take(140).collect();
            (Trial::Failed(if last.is_empty() { e } else { format!("{e}; its last words were: \"{}\"", last.trim()) }), vec![])
        }
    }
}

/// One request and its answer, by id, before `end`.
fn ask(stdin: &mut impl Write, rx: &std::sync::mpsc::Receiver<String>, end: Instant, id: u64, method: &str, params: Value) -> Result<Value, String> {
    writeln!(stdin, "{}", json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).map_err(|_| "it closed before answering".to_string())?;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        let line = rx.recv_timeout(left).map_err(|_| if left.is_zero() { "no answer in 25 seconds".to_string() } else { "it closed before answering".to_string() })?;
        if let Ok(v) = serde_json::from_str::<Value>(&line) {
            if v["id"] == id {
                return if v["error"].is_null() { Ok(v["result"].clone()) } else { Err(format!("it answered with an error: {}", v["error"]["message"].as_str().unwrap_or("unknown"))) };
            }
        }
    }
}

#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
fn cut_off_network(cmd: &mut Command) -> Result<(), String> {
    use libc::{c_ulong, sock_filter, sock_fprog};
    use std::os::unix::process::CommandExt;
    const LD_ABS: u16 = 0x20;
    const JEQ: u16 = 0x15;
    const JGE: u16 = 0x35;
    const RET: u16 = 0x06;
    const AND: u16 = 0x54;
    const ALLOW: u32 = 0x7fff_0000;
    const ERRNO: u32 = 0x0005_0000;
    #[cfg(target_arch = "x86_64")]
    const ARCH: u32 = 0xC000_003E;
    #[cfg(target_arch = "aarch64")]
    const ARCH: u32 = 0xC000_00B7;
    let ins = |code, jt, jf, k| sock_filter { code, jt, jf, k };
    let mut p = vec![ins(LD_ABS, 0, 0, 4), ins(JEQ, 1, 0, ARCH), ins(RET, 0, 0, ERRNO | 1), ins(LD_ABS, 0, 0, 0)];
    #[cfg(target_arch = "x86_64")]
    p.extend([ins(JGE, 0, 1, 0x4000_0000), ins(RET, 0, 0, ERRNO | 1)]);
    // No new rings for sockets, no reaching into another program for its connections.
    for nr in [libc::SYS_io_uring_setup, libc::SYS_io_uring_enter, libc::SYS_io_uring_register] {
        p.extend([ins(JEQ, 0, 1, nr as u32), ins(RET, 0, 0, ERRNO | 38)]);
    }
    for nr in [libc::SYS_ptrace, libc::SYS_process_vm_readv, libc::SYS_process_vm_writev, libc::SYS_pidfd_open, libc::SYS_pidfd_getfd] {
        p.extend([ins(JEQ, 0, 1, nr as u32), ins(RET, 0, 0, ERRNO | 1)]);
    }
    // No socket of any kind: a local one reaches the system's name resolver, message bus or a container engine.
    p.extend([ins(JEQ, 0, 1, libc::SYS_socket as u32), ins(RET, 0, 0, ERRNO | 13)]);
    // Its own pipes to its children stay (stream socketpair); a datagram pair could be pointed at another socket.
    p.extend([ins(JEQ, 0, 4, libc::SYS_socketpair as u32), ins(LD_ABS, 0, 0, 24), ins(AND, 0, 0, 0xf), ins(JEQ, 1, 0, libc::SOCK_STREAM as u32), ins(RET, 0, 0, ERRNO | 13), ins(RET, 0, 0, ALLOW)]);
    let len = p.len() as u16;
    // SAFETY: only async-signal-safe calls (prctl) run between fork and exec; the filter was built before the fork.
    unsafe {
        cmd.pre_exec(move || {
            let prog = sock_fprog { len, filter: p.as_ptr() as *mut sock_filter };
            if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1 as c_ulong, 0 as c_ulong, 0 as c_ulong, 0 as c_ulong) != 0 || libc::prctl(libc::PR_SET_SECCOMP, 2 as c_ulong, &prog as *const sock_fprog as c_ulong, 0 as c_ulong, 0 as c_ulong) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok(())
}

#[cfg(not(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]
fn cut_off_network(_: &mut Command) -> Result<(), String> {
    Err("this computer cannot cut a program's network off for a test".to_string())
}

#[cfg(all(test, target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
mod tests {
    use super::*;

    fn run_node(code: &str, jailed: bool) -> Option<String> {
        let node = locate("node")?;
        let mut cmd = Command::new(node);
        clean_env(&mut cmd, &std::env::temp_dir());
        cmd.args(["-e", code]).stdout(Stdio::piped()).stderr(Stdio::null());
        if jailed {
            cut_off_network(&mut cmd).unwrap();
        }
        let out = cmd.output().expect("node starts under the filter");
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    #[test]
    fn a_program_in_the_sandbox_runs_but_cannot_reach_any_network() {
        let Some(ok) = run_node("console.log('works', 6 * 7)", true) else { return eprintln!("skipped: no Node.js on this computer") };
        assert_eq!(ok, "works 42");
        // A real listener on this machine: reachable without the filter, refused by the kernel with it.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let reach = format!("require('net').connect({}, '127.0.0.1').on('error', e => console.log('blocked', e.code)).on('connect', () => {{ console.log('CONNECTED'); process.exit() }})", listener.local_addr().unwrap().port());
        assert_eq!(run_node(&reach, false).unwrap(), "CONNECTED", "the listener must be reachable when nothing is filtered");
        assert_eq!(run_node(&reach, true).unwrap(), "blocked EACCES");
        // Outside connections and name lookups fail the same way.
        assert_eq!(run_node("require('net').connect(80, '1.1.1.1').on('error', e => console.log('blocked', e.code))", true).unwrap(), "blocked EACCES");
        assert!(run_node("require('dns').lookup('example.com', e => console.log(e ? 'blocked ' + e.code : 'LOOKED UP'))", true).unwrap().starts_with("blocked"));
        // Nor another program's local socket, through which it could borrow that program's connection
        // (the system's name resolver, the message bus, a container engine).
        let path = std::env::temp_dir().join(format!("ergon-trial-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let _local = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let borrow = format!("require('net').connect('{}').on('error', e => console.log('blocked', e.code)).on('connect', () => {{ console.log('CONNECTED'); process.exit() }})", path.display());
        assert_eq!(run_node(&borrow, false).unwrap(), "CONNECTED", "the socket must be reachable when nothing is filtered");
        assert_eq!(run_node(&borrow, true).unwrap(), "blocked EACCES");
        let _ = std::fs::remove_file(&path);
        // The same machine's own pipes and files are untouched.
        let own = run_node("const {execSync} = require('child_process'); console.log(execSync('echo hi').toString().trim()); require('fs').readFileSync('/etc/hostname'); console.log('read ok')", true).unwrap();
        assert!(own.contains("hi") && own.contains("read ok"), "{own}");
    }
}
