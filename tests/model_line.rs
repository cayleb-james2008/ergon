//! Under AI rate limits Ergon waits in line and tries again, and a personal key whose plan is
//! used up hands its work to the company's model instead of failing.

use ergon_rs::{llm, model_gate, Config};
use serde_json::json;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// A model that answers the first `refusals` calls with `refuse` (status, body), then a normal reply.
fn model(refusals: usize, refuse: (u16, &'static str)) -> (SocketAddr, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut len = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
            let mut sink = vec![0u8; len];
            let _ = reader.read_exact(&mut sink);
            let (status, body) = if seen.fetch_add(1, Ordering::SeqCst) < refusals {
                (refuse.0, refuse.1.to_string())
            } else {
                let reply = json!({"done": true, "summary": "ok"}).to_string();
                (200, json!({"id": "1", "model": "m", "choices": [{"index": 0, "finish_reason": "stop", "message": {"role": "assistant", "content": reply}}]}).to_string())
            };
            let resp = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nRetry-After: 0\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });
    (addr, calls)
}

fn cfg(addr: SocketAddr, key: &str) -> Config {
    let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-data/model-line");
    Config {
        workspace_dir: data_dir.join("workspace"),
        memory_path: data_dir.join("memory.md"),
        data_dir,
        model_base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
        model_id: "m".into(),
        api_key: Some(key.into()),
    }
}

fn ask(c: &Config) -> Result<serde_json::Value, String> {
    llm::call_model(c, "s", &[json!({"role": "user", "content": "hi"})])
}

/// A service with a rate limit: one answer every fifth of a second, everyone else is told to slow down.
fn narrow_model() -> (SocketAddr, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let refused = Arc::new(AtomicUsize::new(0));
    let (taken, count) = (Arc::new(std::sync::Mutex::new(None::<std::time::Instant>)), refused.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let (taken, count) = (taken.clone(), count.clone());
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut len = 0usize;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                }
                let _ = reader.read_exact(&mut vec![0u8; len]);
                let free = {
                    let mut last = taken.lock().unwrap();
                    let free = last.is_none_or(|t| t.elapsed() >= std::time::Duration::from_millis(200));
                    if free {
                        *last = Some(std::time::Instant::now());
                    }
                    free
                };
                let (status, body) = if !free {
                    count.fetch_add(1, Ordering::SeqCst);
                    (429, "{}".to_string())
                } else {
                    let reply = json!({"done": true, "summary": "ok"}).to_string();
                    (200, json!({"id": "1", "model": "m", "choices": [{"index": 0, "finish_reason": "stop", "message": {"role": "assistant", "content": reply}}]}).to_string())
                };
                let _ = stream.write_all(format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nRetry-After: 0.3\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
            });
        }
    });
    (addr, refused)
}

#[test]
fn a_crowd_waits_its_turn_and_nobody_is_failed() {
    let (addr, refused) = narrow_model();
    let began = std::time::Instant::now();
    let crowd: Vec<_> = (0..30).map(|_| std::thread::spawn(move || ask(&cfg(addr, "crowd-key")))).collect();
    let failed: Vec<String> = crowd.into_iter().filter_map(|t| t.join().unwrap().err()).collect();
    assert!(failed.is_empty(), "{} of 30 were failed instead of waiting: {:?}", failed.len(), failed.first());
    let refused = refused.load(Ordering::SeqCst);
    eprintln!("crowd: {refused} refusals in {:?}", began.elapsed());
    assert!(refused < 150, "the line should slow itself down, not keep knocking: {refused} refusals");
}

#[test]
fn slow_down_answers_are_waited_out_not_failed() {
    let (addr, calls) = model(5, (429, "{}"));
    assert!(ask(&cfg(addr, "busy-key")).is_ok());
    assert_eq!(calls.load(Ordering::SeqCst), 6, "five refusals, then it went through");
}

#[test]
fn a_used_up_plan_never_moves_the_work_to_another_model() {
    let (personal, _) = model(usize::MAX, (429, r#"{"error":"usage limit reached for your plan"}"#));
    let (company, c_calls) = model(0, (500, ""));
    let mine = cfg(personal, "other-model-key");
    let own = model_gate::lane_key(&mine.model_base_url, mine.api_key.as_deref());
    model_gate::note_fallback(&own, &format!("http://127.0.0.1:{}/v1", company.port()), "a-different-model", Some("company-key"));
    assert!(ask(&mine).is_err(), "the person is told, instead of a different model answering");
    assert_eq!(c_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn a_used_up_personal_plan_falls_back_to_the_company_model() {
    let (personal, p_calls) = model(usize::MAX, (429, r#"{"error":"usage limit reached for your plan"}"#));
    let (company, c_calls) = model(0, (500, ""));
    let mine = cfg(personal, "personal-key");
    let own = model_gate::lane_key(&mine.model_base_url, mine.api_key.as_deref());
    model_gate::note_fallback(&own, &format!("http://127.0.0.1:{}/v1", company.port()), "m", Some("company-key"));
    assert!(ask(&mine).is_ok(), "the company's model answered");
    assert_eq!(c_calls.load(Ordering::SeqCst), 1);
    assert!(model_gate::out_of_quota(&own), "the personal key is left alone for a while");
    assert_eq!(p_calls.load(Ordering::SeqCst), 1, "it was not hammered");
}
