//! The warehouse board: production lines A to S, each holding jobs. People watch it as a company app
//! (Library, "Warehouse board"); agents read and change the same data with the `board` tool, so a change
//! by either shows up for the other. Sample data until the real jobs are connected.

use super::{desk_dir, read, s, with_lock, write};
use crate::{records, Config};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(0);

pub const PAGE: &str = include_str!("board.html");
const LINES: &str = "ABCDEFGHIJKLMNOPQRS";
const STATUSES: [&str; 4] = ["open", "hold", "ready", "done"];

fn path(root: &Config) -> PathBuf {
    desk_dir(root).join("board.json")
}

/// Made-up jobs, so the board is never empty on day one. Replaced by whatever people and agents save.
fn sample() -> Value {
    let rows = [
        ("A", "Harbor Dental, 14 workstations", "Panels short by 2", "open"),
        ("A", "Riverside Library, 40 chairs", "", "ready"),
        ("B", "Maple Street School, 22 desks", "Delivery Friday", "open"),
        ("C", "Northgate Clinic, waiting room", "Fabric on hold", "hold"),
        ("D", "Union Hall, 120 stackable chairs", "", "open"),
        ("F", "City Credit Union, teller line", "Install crew booked", "ready"),
        ("H", "Pine Ridge Offices, 3rd floor", "", "open"),
        ("K", "Lakeview Hotel, lobby seating", "Customer changed 6 chairs", "hold"),
        ("M", "Oakwood Church, pews", "", "done"),
        ("Q", "Eastside Law, conference table", "", "ready"),
    ];
    let jobs: Vec<Value> = rows.iter().enumerate().map(|(i, (line, title, details, status))| {
        json!({"id": format!("sample-{}", i + 1), "line": line, "title": title, "details": details, "initials": (["MR", "KD", "TS", "AL"][i % 4]), "status": status, "revision": 1, "updated_by": "", "updated_ms": 0})
    }).collect();
    // `brand` is optional and only shown by the page: a company's name, logo (data: URIs) and the colour of each person's initials.
    json!({"jobs": jobs, "brand": {"legend": {"MR": "blue", "KD": "pink", "TS": "orange", "AL": "green"}}})
}

fn load(root: &Config) -> Value {
    read(&path(root), sample())
}

fn clean(v: &Value, key: &str, max: usize) -> Result<Option<String>, String> {
    let Some(t) = v[key].as_str() else { return Ok(None) };
    if t.chars().any(char::is_control) || t.chars().count() > max {
        return Err(format!("{key} must be at most {max} characters with no line breaks"));
    }
    Ok(Some(t.trim().to_string()))
}

/// The company's job records (`jobs.json`: ref, title, customer, details, initials, items), filled by
/// whatever system the company has. Photo scanning looks labels up here and nowhere else.
fn records_of(root: &Config) -> Vec<Value> {
    read(&desk_dir(root).join("jobs.json"), json!({}))["jobs"].as_array().cloned().unwrap_or_default()
}

fn key(text: &str) -> String {
    text.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_uppercase()
}

fn record<'a>(db: &'a [Value], reference: &str) -> Option<&'a Value> {
    let k = key(reference);
    db.iter().find(|r| !k.is_empty() && key(s(r, "ref")) == k)
}

/// Each job's box list from the job records, with the quantity of every item already added up (the model should not add).
fn attach_items(root: &Config, jobs: &mut [Value]) {
    let db = records_of(root);
    for j in jobs {
        if let Some(items) = record(&db, s(j, "ref")).map(|r| r["items"].clone()) {
            let mut totals = serde_json::Map::new();
            for i in items.as_array().into_iter().flatten() {
                let t = totals.entry(s(i, "name").to_string()).or_insert(json!(0));
                *t = json!(t.as_u64().unwrap_or(0) + i["qty"].as_u64().unwrap_or(0));
            }
            // Ordered (from the job's own text) against what is boxed, worked out here so nobody does the sum.
            let details = s(j, "details").to_lowercase();
            // All or nothing: one phrase that is not "<number> <maker> <thing>" with something boxed (a name like "9 to 5 Seating", a maker spelled differently) and no verdict is given.
            let boxing: Vec<Value> = details.split(',').map(|part| {
                let part = part.trim();
                let (n, what) = part.split_once(' ')?;
                let ordered: u64 = n.parse().ok().filter(|_| !what.starts_with("to "))?;
                let boxed: u64 = items.as_array().into_iter().flatten()
                    .filter(|i| { let (maker, name) = (s(i, "maker").to_lowercase(), s(i, "name").to_lowercase()); what.contains(&maker) && name.split_whitespace().last().is_some_and(|w| what.contains(w.trim_end_matches('s'))) })
                    .map(|i| i["qty"].as_u64().unwrap_or(0)).sum();
                Some(json!({"ordered": part, "ordered_qty": ordered, "boxed_qty": boxed, "short_by": ordered.saturating_sub(boxed)})).filter(|_| boxed > 0)
            }).collect::<Option<Vec<_>>>().unwrap_or_default();
            if !boxing.is_empty() {
                j["ready_to_ship"] = json!(boxing.iter().all(|b| b["short_by"] == json!(0)));
                j["boxing"] = Value::Array(boxing);
            }
            j["items"] = items;
            j["item_totals"] = Value::Object(totals);
        }
    }
}

fn view(root: &Config, b: &Value) -> Value {
    let mut jobs = b["jobs"].as_array().cloned().unwrap_or_default();
    attach_items(root, &mut jobs);
    let lines: Vec<Value> = LINES.chars().map(|c| {
        let code = c.to_string();
        json!({"line": code, "jobs": jobs.iter().filter(|j| s(j, "line") == code).collect::<Vec<_>>()})
    }).collect();
    json!({"ok": true, "sample_data": jobs.iter().any(|j| s(j, "id").starts_with("sample-")), "job_count": jobs.len(), "by_status": by_status(&jobs), "lines": lines, "brand": b["brand"]})
}

/// How many jobs are in each state, counted here so nobody has to count the cards.
fn by_status<'a>(jobs: impl IntoIterator<Item = &'a Value>) -> Value {
    let mut n = serde_json::Map::new();
    for j in jobs {
        let c = n.entry(s(j, "status").to_string()).or_insert(json!(0));
        *c = json!(c.as_u64().unwrap_or(0) + 1);
    }
    Value::Object(n)
}

/// One board action: get, find, save, set_status or remove. Writes name who made them.
pub fn run(root: &Config, who: &str, args: &Value) -> Result<Value, String> {
    let action = args["action"].as_str().unwrap_or("get");
    if action == "get" {
        return Ok(view(root, &with_lock(root, || load(root))));
    }
    if action == "find" {
        let (text, line, status) = (s(args, "text").to_lowercase(), s(args, "line").to_uppercase(), s(args, "status"));
        let b = with_lock(root, || load(root));
        let hits: Vec<&Value> = b["jobs"].as_array().into_iter().flatten().filter(|j| {
            (text.is_empty() || format!("{} {}", s(j, "title"), s(j, "details")).to_lowercase().contains(&text))
                && (line.is_empty() || s(j, "line") == line)
                && (status.is_empty() || s(j, "status") == status)
        }).collect();
        let mut matches: Vec<Value> = hits.into_iter().cloned().collect();
        attach_items(root, &mut matches);
        return Ok(json!({"ok": true, "count": matches.len(), "by_status": by_status(&matches), "matches": matches}));
    }
    if !["save", "set_status", "remove"].contains(&action) {
        return Err("action must be get, find, save, set_status or remove".to_string());
    }
    let (title, details, initials) = (clean(args, "title", 120)?, clean(args, "details", 240)?, clean(args, "initials", 6)?);
    let reference = clean(args, "ref", 40)?;
    // Box numbers seen on a scan; they add up over several photos.
    let boxes: Vec<u64> = args["boxes"].as_array().into_iter().flatten().filter_map(Value::as_u64).filter(|n| (1..=999).contains(n)).take(200).collect();
    let line = s(args, "line").to_uppercase();
    if !line.is_empty() && !(line.len() == 1 && LINES.contains(&line)) {
        return Err("line must be a letter from A to S".to_string());
    }
    let status = args["status"].as_str();
    if status.is_some_and(|t| !STATUSES.contains(&t)) {
        return Err("status must be open, hold, ready or done".to_string());
    }
    with_lock(root, || {
        let mut b = load(root);
        let jobs = b["jobs"].as_array_mut().ok_or("the board file is damaged")?;
        let at = jobs.iter().position(|j| !s(args, "id").is_empty() && s(j, "id") == s(args, "id"));
        if action == "remove" {
            let at = at.ok_or("not_found: there is no job with that id")?;
            jobs.remove(at);
        } else {
            match at {
                Some(i) => {
                    let j = &mut jobs[i];
                    if args["expected_revision"].as_u64().is_some_and(|r| Some(r) != j["revision"].as_u64()) {
                        return Err(format!("conflict: someone changed this job (now revision {}). Read it again before changing it.", j["revision"]));
                    }
                    if action == "set_status" && status.is_none() {
                        return Err("set_status needs a status".to_string());
                    }
                    for (k, v) in [("title", title), ("details", details), ("initials", initials), ("ref", reference)] {
                        if let Some(v) = v.filter(|v| (action == "save" || (action == "set_status" && k != "title")) && (k != "title" || !v.is_empty())) { j[k] = json!(v) }
                    }
                    if action == "save" && !line.is_empty() { j["line"] = json!(line) }
                    if action == "save" && !boxes.is_empty() { j["boxes"] = json!(union(&j["boxes"], &boxes)) }
                    if let Some(t) = status { j["status"] = json!(t) }
                    j["revision"] = json!(j["revision"].as_u64().unwrap_or(0) + 1);
                    j["updated_by"] = json!(who);
                    j["updated_ms"] = json!(records::now_millis());
                }
                None if action == "save" && args["expected_revision"].is_null() => {
                    let title = title.filter(|t| !t.is_empty()).ok_or("a new job needs a title")?;
                    if line.is_empty() { return Err("a new job needs a line from A to S".to_string()) }
                    let id = if s(args, "id").is_empty() { format!("job-{}-{}", records::now_millis(), SEQ.fetch_add(1, Ordering::Relaxed)) } else { s(args, "id").to_string() };
                    jobs.push(json!({"id": id, "line": line, "title": title, "details": details.unwrap_or_default(), "initials": initials.unwrap_or_default(), "status": status.unwrap_or("open"), "revision": 1, "ref": reference.unwrap_or_default(), "boxes": union(&Value::Null, &boxes), "updated_by": who, "updated_ms": records::now_millis()}));
                }
                None => return Err("not_found: there is no job with that id (nothing was changed)".to_string()),
            }
        }
        write(&path(root), &b)?;
        Ok(view(root, &b))
    })
}

const SCAN_PROMPT: &str = "You are reading a warehouse photo of packages. For every package label, tag or packing list you can see, copy exactly what is printed: the job or PO number, the box number, the customer name, and what is inside. Never guess or complete a character you cannot read; leave that field empty. Respond with a JSON object: {\"labels\": [{\"ref\": \"\", \"box\": \"\", \"customer\": \"\", \"item\": \"\"}]}";

fn union(old: &Value, new: &[u64]) -> Vec<u64> {
    let mut all: Vec<u64> = old.as_array().into_iter().flatten().filter_map(Value::as_u64).chain(new.iter().copied()).collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// The photo's bytes, only when they really are the JPEG or PNG they claim to be. The reader behind
/// `zbarimg` guesses formats from content, so nothing else may reach it.
fn picture(image: &str) -> Option<(&'static str, Vec<u8>)> {
    let (head, body) = image.split_once(',')?;
    let (kind, magic): (&str, &[u8]) = match head {
        "data:image/jpeg;base64" => ("jpeg", &[0xFF, 0xD8, 0xFF]),
        "data:image/png;base64" => ("png", b"\x89PNG\r\n"),
        _ => return None,
    };
    crate::tripwire::base64_decode(body).filter(|b| b.starts_with(magic)).map(|b| (kind, b))
}

/// Barcodes and QR codes in the photo, read on this computer by `zbarimg` when it is installed.
/// A label's code is the job number, then `/` and the box number on a box (`PO-4471/3`).
fn barcodes(root: &Config, kind: &str, bytes: &[u8]) -> Vec<Value> {
    let file = desk_dir(root).join(format!(".scan-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
    if std::fs::create_dir_all(desk_dir(root)).and_then(|_| std::fs::write(&file, bytes)).is_err() {
        return Vec::new();
    }
    // `jpeg:` / `png:` pins the decoder.
    let out = std::process::Command::new("zbarimg").args(["-q", "--raw"]).arg(format!("{kind}:{}", file.display())).output();
    let _ = std::fs::remove_file(&file);
    out.map(|o| String::from_utf8_lossy(&o.stdout).lines().map(|l| {
        let (reference, number) = l.trim().split_once('/').unwrap_or((l.trim(), ""));
        json!({"ref": reference, "box": number, "barcode": true})
    }).collect()).unwrap_or_default()
}

fn read_labels(root: &Config, image: &str) -> Result<Vec<Value>, String> {
    if crate::llm::is_anthropic_url(&root.model_base_url) {
        // shortcut: the Anthropic payload builder keeps text only, same limit as watching videos.
        return Err("Reading printed labels works with the OpenAI-style model service for now.".to_string());
    }
    let messages = [
        json!({"role": "system", "content": SCAN_PROMPT}),
        json!({"role": "user", "content": [{"type": "text", "text": "Read the labels."}, {"type": "image_url", "image_url": {"url": image}}]}),
    ];
    crate::llm::think_next_step(false);
    let (reply, _) = crate::call_model_with_usage(root, "ergon-board-scan", &messages).map_err(|e| format!("The photo could not be read: {e}"))?;
    Ok(reply["labels"].as_array().cloned().unwrap_or_default())
}

/// Finds the jobs in a photo: barcodes are exact, and the model reads the printed labels too, so a box
/// whose barcode is creased or tilted is not lost. The job comes from the company's records by its
/// exact number, never a guess, and nothing on the board changes until a person says so.
pub fn scan(root: &Config, image: &str) -> Result<Value, String> {
    let (kind, bytes) = picture(image).ok_or("send a JPEG or PNG photo")?;
    let db = records_of(root);
    let mut labels = barcodes(root, kind, &bytes);
    let codes = labels.iter().any(|c| record(&db, s(c, "ref")).is_some());
    match read_labels(root, image) {
        Ok(read) => labels.extend(read),
        // The barcodes already name the job; the model being away is not worth an error.
        Err(_) if codes => {}
        Err(e) => return Err(e),
    }
    let b = with_lock(root, || load(root));
    Ok(json!({"ok": true, "read_by": if codes { "barcode" } else { "photo" }, "found": matches(&labels, &db, &b)}))
}

/// One entry per job seen, with the box numbers seen. `sure` means the number came from a barcode,
/// or the printed customer name agrees with the record as well.
fn matches(labels: &[Value], db: &[Value], board: &Value) -> Vec<Value> {
    let words = |t: &str| t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 3).map(str::to_string).collect::<Vec<_>>();
    let mut out: Vec<Value> = Vec::new();
    for l in labels.iter().take(60) {
        let (reference, customer, item) = (s(l, "ref"), s(l, "customer"), s(l, "item"));
        if reference.is_empty() && customer.is_empty() && item.is_empty() {
            continue;
        }
        let number: Vec<u64> = l["box"].as_u64().or_else(|| s(l, "box").split(|c: char| !c.is_ascii_digit()).find(|d| !d.is_empty())?.parse().ok()).into_iter().collect();
        let rec = record(db, reference);
        let k = key(rec.map_or(reference, |r| s(r, "ref")));
        let sure = rec.is_some_and(|r| l["barcode"] == json!(true) || words(customer).iter().any(|w| words(s(r, "customer")).contains(w)));
        if let Some(seen) = out.iter_mut().find(|f| !k.is_empty() && key(s(f, "ref")) == k) {
            seen["boxes"] = json!(union(&seen["boxes"], &number));
            seen["sure"] = json!(sure || seen["sure"] == json!(true));
            continue;
        }
        let on_board = board["jobs"].as_array().into_iter().flatten().find(|j| !k.is_empty() && key(s(j, "ref")) == k);
        out.push(json!({"ref": rec.map_or(reference, |r| s(r, "ref")), "record": rec, "sure": sure, "boxes": union(&Value::Null, &number),
            "read": {"customer": customer, "item": item}, "on_board": on_board}));
    }
    out
}

/// Customer and job names on the board and in the company's job records, for the voice word list.
pub fn names(root: &Config) -> Vec<String> {
    let mut out = Vec::new();
    for j in with_lock(root, || load(root))["jobs"].as_array().into_iter().flatten().chain(records_of(root).iter()) {
        for k in ["customer", "title"] {
            let t = s(j, k).trim();
            // A board title reads "Customer, what it is": the part before the comma is the name people say.
            out.extend([t.split(',').next().unwrap_or("").trim().to_string(), t.to_string()]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_match_by_number_only_and_boxes_of_one_job_add_up() {
        let db = [json!({"ref": "PO-4471", "customer": "Test Town Library", "title": "Chairs"})];
        let board = json!({"jobs": [{"id": "j1", "ref": "po 4471", "line": "C"}]});
        let labels = [
            json!({"ref": "PO 4471", "customer": "TEST TOWN LIBRARY"}),
            json!({"ref": "po-4471", "customer": "Test Town", "box": "2 of 3"}),
            json!({"ref": "PO-4411", "customer": "Test Town Library"}),
        ];
        let found = matches(&labels, &db, &board);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0]["sure"].clone(), found[0]["boxes"].clone(), found[0]["on_board"]["id"].clone()), (json!(true), json!([2]), json!("j1")));
        assert!(found[1]["record"].is_null(), "a different number is never matched by name");
    }

    #[test]
    fn a_barcode_names_the_job_and_box_without_the_model() {
        let dir = std::env::temp_dir().join(format!("ergon-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = Config { memory_path: dir.join("memory.md"), data_dir: dir.join("data"), workspace_dir: dir.join("w"), model_base_url: "http://127.0.0.1:9".into(), model_id: "t".into(), api_key: None };
        write(&desk_dir(&cfg).join("jobs.json"), &json!({"jobs": [{"ref": "PO-4471", "customer": "Test Library", "title": "Chairs"}]})).unwrap();
        let png = dir.join("code.png");
        let made = ["zint", "zbarimg"].iter().all(|p| std::process::Command::new(p).arg("--version").output().is_ok())
            && std::process::Command::new("zint").args(["-b", "58", "--scale=5", "-d", "PO-4471/3", "-o"]).arg(&png).status().is_ok_and(|s| s.success());
        if !made {
            eprintln!("zint or zbarimg not installed; skipping");
            return;
        }
        let image = format!("data:image/png;base64,{}", crate::tripwire::base64_encode(&std::fs::read(&png).unwrap()));
        let got = scan(&cfg, &image).unwrap();
        assert_eq!((got["read_by"].clone(), got["found"][0]["ref"].clone(), got["found"][0]["boxes"].clone()), (json!("barcode"), json!("PO-4471"), json!([3])));
        assert!(scan(&cfg, "data:image/png;base64,PHN2Zy8+").is_err(), "a drawing dressed up as a photo is refused");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_job_says_by_how_much_its_boxes_fall_short_of_the_order() {
        let dir = std::env::temp_dir().join(format!("ergon-boxing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = Config { memory_path: dir.join("memory.md"), data_dir: dir.join("data"), workspace_dir: dir.join("w"), model_base_url: "http://127.0.0.1:9".into(), model_id: "t".into(), api_key: None };
        let items = json!([{"box": 1, "maker": "Agati", "name": "Library chairs", "qty": 4}, {"box": 2, "maker": "Agati", "name": "Library chairs", "qty": 4}, {"box": 3, "maker": "Borroughs", "name": "Shelving bays", "qty": 8}]);
        write(&desk_dir(&cfg).join("jobs.json"), &json!({"jobs": [{"ref": "PO-4425", "customer": "Belmont", "title": "Library", "items": items}]})).unwrap();
        let mut jobs = vec![json!({"ref": "PO-4425", "details": "48 Agati chairs, 8 Borroughs bays"})];
        attach_items(&cfg, &mut jobs);
        assert_eq!((jobs[0]["ready_to_ship"].clone(), jobs[0]["boxing"][0]["short_by"].clone(), jobs[0]["boxing"][1]["short_by"].clone()), (json!(false), json!(40), json!(0)));
        // No verdict beats a wrong one: a maker named "9 to 5 Seating", or a phrase nothing boxed matches.
        let mut jobs = vec![json!({"ref": "PO-4425", "details": "9 to 5 Seating chairs, 8 Borroughs bays"}), json!({"ref": "PO-4425", "details": "48 Yale seats, 8 Borroughs bays"})];
        attach_items(&cfg, &mut jobs);
        assert!(jobs.iter().all(|j| j.get("boxing").is_none() && j.get("ready_to_ship").is_none()), "{jobs:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
