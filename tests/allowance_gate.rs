//! A runaway agent is parked before it burns a person's AI plan, and one yes lets it carry on.

use ergon_rs::{library, model_router, records, tools, Config};
use serde_json::json;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// A model that always says it is done, and counts how often it was asked.
fn mock_model() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let asked = Arc::new(AtomicUsize::new(0));
    let counter = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            // Read the whole request: a long system prompt arrives in several reads, and closing early resets the connection.
            let mut got = Vec::new();
            let mut buf = [0u8; 65536];
            loop {
                let n = stream.read(&mut buf).unwrap_or(0);
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got);
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    if n == 0 { break } else { continue }
                };
                let want = head.to_ascii_lowercase().split("content-length:").nth(1).and_then(|v| v.trim().split_whitespace().next()?.parse::<usize>().ok()).unwrap_or(0);
                if n == 0 || body.len() >= want {
                    break;
                }
            }
            counter.fetch_add(1, Ordering::SeqCst);
            let body = json!({
                "model": "mock-pro",
                "choices": [{"message": {"content": "{\"done\": true, \"summary\": \"All done.\"}"}}],
                "usage": {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15}
            })
            .to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (url, asked)
}

#[test]
fn runaway_is_parked_then_one_yes_lets_it_continue() {
    let root = std::env::temp_dir().join(format!("ergon-allowance-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (url, asked) = mock_model();
    let cfg = Config {
        data_dir: root.join("data"),
        workspace_dir: root.join("workspace"),
        memory_path: root.join("data/memory.md"),
        model_base_url: url,
        model_id: "mock-pro".into(),
        api_key: None,
    };
    cfg.ensure_dirs().unwrap();
    let ctx = tools::ToolCtx {
        library: Arc::new(Mutex::new(library::Library::default())),
        root_data_dir: cfg.data_dir.clone(),
        person_id: "default".into(),
    };
    let store: ergon_rs::SharedStore = Arc::new(Mutex::new(ergon_rs::Store::default()));
    let run = || {
        let tid = store.lock().unwrap().create_thread();
        ergon_rs::run_agent(&cfg, &ctx, &store, &tid, "Tidy the notes", &[]).unwrap()
    };

    // A $5 daily cap, and an agent that has already spent $6 today.
    model_router::update_routing_policy(&cfg.data_dir, &json!({ "daily_cap_usd": 5.0 })).unwrap();
    records::append_usage_ledger(
        &cfg.data_dir,
        &records::UsageLedgerEntry {
            ts_ms: records::now_millis(),
            run_id: "r0".into(),
            thread_id: "t0".into(),
            person_id: "default".into(),
            engagement_id: None,
            client_id: None,
            source: "agent".into(),
            finished: true,
            answered: true,
            usage: records::RunUsage {
                cost_usd: 6.0,
                calls: 1,
                ..records::RunUsage::default()
            },
        },
    );

    let parked = run();
    assert!(parked.budget_gated, "{}", parked.summary);
    assert!(
        parked.summary.contains("daily AI spending cap"),
        "{}",
        parked.summary
    );
    assert_eq!(
        asked.load(Ordering::SeqCst),
        0,
        "a parked run must not call the model"
    );

    let id = parked.decision_id.expect("a card to approve");
    records::resolve_decision(&cfg, &id, true).unwrap();
    let carried_on = run();
    assert!(!carried_on.budget_gated, "{}", carried_on.summary);
    assert!(asked.load(Ordering::SeqCst) > 0);

    // The switch: with no cap set, nothing is ever parked.
    model_router::update_routing_policy(&cfg.data_dir, &json!({ "daily_cap_usd": 0 })).unwrap();
    assert!(!run().budget_gated);
    let _ = std::fs::remove_dir_all(&root);
}
