//! Bring a company's older data (exports, spreadsheets, databases, anything an
//! agent can read from another system) into the shared company database, so
//! every agent can query it. One dataset per source; importing a source again
//! replaces it, and a failed import leaves the old copy untouched. Sources an
//! admin saves are refreshed on a schedule (see `sync_due`).

use crate::auth::Role;
use crate::company_db::{add_company_memory, company_dir, delete_company_memory, load_company_memory};
use crate::records::now_millis;
use crate::tools::{atomic_write_bytes_with_mode, sandbox_path};
use crate::secret_store::{delete_secret, set_secret};
use crate::{import_db, import_mail, import_web, tables, Config};
use serde_json::{json, Map, Value};
use std::io::{BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const MAX_ROWS: usize = 1_000_000;
const MAX_BYTES: u64 = 2 << 30;
const MAX_CELL_CHARS: usize = 20_000;

pub(crate) type Row = Result<Vec<String>, String>;
/// A column list plus rows read one at a time, so a big source never sits in memory.
pub struct Table {
    pub columns: Vec<String>,
    pub rows: Box<dyn Iterator<Item = Row>>,
}

pub(crate) fn dir(root: &Path) -> PathBuf {
    company_dir(root).join("imports")
}

pub(crate) fn clean_source(raw: &str) -> Result<String, String> {
    let s = raw.trim().to_ascii_lowercase();
    let ok = !s.is_empty() && s.len() <= 40 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok { Ok(s) } else { Err("source must be 1-40 letters, digits, - or _ (for example quickbooks-2023)".into()) }
}

// ---------- readers ----------

struct Csv<R: Read> {
    bytes: std::iter::Peekable<std::io::Bytes<BufReader<R>>>,
    delim: u8,
}

impl<R: Read> Iterator for Csv<R> {
    type Item = Row;
    fn next(&mut self) -> Option<Row> {
        let (mut row, mut field, mut quoted, mut seen) = (Vec::new(), Vec::new(), false, false);
        // Old exports are often Windows-1252, not UTF-8: a cell that is not valid UTF-8 is read byte for byte as Latin-1.
        let done = |row: &mut Vec<String>, field: &mut Vec<u8>| row.push(String::from_utf8(std::mem::take(field)).unwrap_or_else(|e| e.into_bytes().into_iter().map(char::from).collect()));
        loop {
            let b = match self.bytes.next() {
                None if !seen => return None,
                None => { done(&mut row, &mut field); return Some(Ok(row)); }
                Some(Err(e)) => return Some(Err(e.to_string())),
                Some(Ok(b)) => b,
            };
            seen = true;
            if quoted {
                match (b, self.bytes.peek()) {
                    (b'"', Some(Ok(b'"'))) => { self.bytes.next(); field.push(b'"'); }
                    (b'"', _) => quoted = false,
                    _ => field.push(b),
                }
            } else if b == b'"' && field.is_empty() {
                quoted = true;
            } else if b == self.delim {
                done(&mut row, &mut field);
            } else if b == b'\n' {
                if row.is_empty() && field.is_empty() { seen = false; continue; } // blank line
                done(&mut row, &mut field);
                return Some(Ok(row));
            } else if b != b'\r' {
                field.push(b);
            }
        }
    }
}

fn outside_quotes(b: &[u8]) -> impl Iterator<Item = &u8> {
    let mut q = false;
    b.iter().filter(move |c| { if **c == b'"' { q = !q; } !q })
}

pub(crate) fn open_csv(path: &Path, delim: u8) -> Result<Table, String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("could not open file: {e}"))?;
    let mut bom = [0u8; 2];
    let n = f.read(&mut bom).map_err(|e| e.to_string())?;
    f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    // shortcut: a UTF-16 file (Excel's "Unicode Text") is read whole into memory, so it must stay under 200 MB.
    let src: Box<dyn Read> = match (n, bom) {
        (2, [0xFF, 0xFE]) | (2, [0xFE, 0xFF]) => {
            let mut raw = Vec::new();
            f.take(200 << 20).read_to_end(&mut raw).map_err(|e| e.to_string())?;
            let le = raw[0] == 0xFF;
            let units: Vec<u16> = raw[2..].chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect();
            Box::new(std::io::Cursor::new(String::from_utf16_lossy(&units).into_bytes()))
        }
        _ => Box::new(f),
    };
    // The separator is whichever of , ; tab | the first 8 KB uses most (a ".csv" from a European system often uses ;).
    let mut sample = vec![0u8; 8192];
    let mut got = 0;
    let mut src = src;
    while got < sample.len() { match src.read(&mut sample[got..]).map_err(|e| e.to_string())? { 0 => break, k => got += k } }
    sample.truncate(got);
    let delim = [b',', b';', b'\t', b'|'].into_iter().max_by_key(|d| (outside_quotes(&sample).filter(|b| *b == d).count(), *d == delim)).unwrap_or(delim);
    let rows = Csv { bytes: BufReader::new(std::io::Cursor::new(sample).chain(src)).bytes().peekable(), delim };
    with_header(rows)
}

/// Which of the first rows is the header: title lines above it hold one cell at most, so it is the first row with two or more.
/// A one-column file has no title block, and a header is never skipped just because later rows run wider (ragged files).
pub(crate) fn header_row(rows: &[Vec<String>]) -> usize {
    let filled = |r: &Vec<String>| r.iter().filter(|c| !c.trim().is_empty()).count();
    if rows.iter().take(20).map(filled).max().unwrap_or(0) < 2 { return 0; }
    rows.iter().take(20).position(|r| filled(r) >= 2).unwrap_or(0)
}

/// Exports often start with title lines above the real header: the header is the first row of two or more cells that is at least half as full as the fullest of the first 20.
fn with_header(mut rows: impl Iterator<Item = Row> + 'static) -> Result<Table, String> {
    let mut head: Vec<Vec<String>> = Vec::new();
    for r in rows.by_ref().take(20) { head.push(r?); }
    if head.is_empty() { return Err("the file is empty".into()); }
    let at = header_row(&head);
    let mut it = head.into_iter().skip(at);
    let columns = it.next().ok_or("the file is empty")?.into_iter().map(|c| c.trim_start_matches('\u{feff}').to_string()).collect();
    Ok(Table { columns, rows: Box::new(it.map(Ok).chain(rows)) })
}

fn text(v: &Value) -> String {
    match v { Value::String(s) => s.clone(), Value::Null => String::new(), o => o.to_string() }
}

fn open_jsonl(path: &Path) -> Result<Table, String> {
    let lines = |p: &Path| -> Result<_, String> {
        Ok(BufReader::new(std::fs::File::open(p).map_err(|e| format!("could not open file: {e}"))?).lines()
            .filter_map(|l| l.ok().and_then(|l| serde_json::from_str::<Map<String, Value>>(&l).ok())))
    };
    let mut columns: Vec<String> = Vec::new();
    for o in lines(path)?.take(500) {
        for k in o.keys() { if !columns.contains(k) { columns.push(k.clone()); } }
    }
    if columns.is_empty() { return Err("no JSON objects found, one per line expected".into()); }
    let cols = columns.clone();
    Ok(Table { columns, rows: Box::new(lines(path)?.map(move |o| Ok(cols.iter().map(|c| o.get(c).map(text).unwrap_or_default()).collect()))) })
}

/// Pulls the usual fields from one mail message (headers + start of the body).
fn mail_row(raw: &str) -> Vec<String> {
    let (head, body) = raw.split_once("\n\n").unwrap_or((raw, ""));
    let head = head.replace("\r\n", "\n").replace("\n ", " ").replace("\n\t", " ");
    let h = |name: &str| head.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string())).unwrap_or_default();
    vec![h("From"), h("To"), h("Date"), h("Subject"), body.trim().chars().take(MAX_CELL_CHARS).collect()]
}

fn mail_table(rows: Box<dyn Iterator<Item = Row>>) -> Table {
    Table { columns: ["from", "to", "date", "subject", "body"].map(String::from).to_vec(), rows }
}

fn open_mbox(path: &Path) -> Result<Table, String> {
    let mut lines = BufReader::new(std::fs::File::open(path).map_err(|e| format!("could not open file: {e}"))?).split(b'\n');
    let (mut cur, mut blank_before) = (String::new(), true);
    Ok(mail_table(Box::new(std::iter::from_fn(move || loop {
        match lines.next() {
            None => return (!cur.trim().is_empty()).then(|| Ok(mail_row(&std::mem::take(&mut cur)))),
            Some(Err(e)) => return Some(Err(e.to_string())),
            Some(Ok(l)) => {
                let l = String::from_utf8_lossy(&l).trim_end_matches('\r').to_string();
                if blank_before && l.starts_with("From ") && !cur.trim().is_empty() {
                    let msg = mail_row(&std::mem::take(&mut cur));
                    blank_before = false;
                    return Some(Ok(msg));
                }
                blank_before = l.is_empty();
                if cur.len() < 100_000 { cur.push_str(&l); cur.push('\n'); }
            }
        }
    }))))
}

fn open_vcf(path: &Path) -> Result<Table, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("could not read file: {e}"))?;
    let rows = raw.replace("\r\n", "\n").split("BEGIN:VCARD").skip(1).map(|card| {
        let f = |names: &[&str]| card.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            names.contains(&k.split(';').next()?.to_ascii_uppercase().as_str()).then(|| v.replace(';', " ").trim().to_string())
        }).unwrap_or_default();
        Ok(vec![f(&["FN"]), f(&["EMAIL"]), f(&["TEL"]), f(&["ORG"]), f(&["ADR"]), f(&["NOTE"])])
    }).collect::<Vec<Row>>();
    Ok(Table { columns: ["name", "email", "phone", "organization", "address", "note"].map(String::from).to_vec(), rows: Box::new(rows.into_iter()) })
}

/// A calendar export (.ics): one row per event, with who is invited and how a series repeats.
fn open_ics(path: &Path) -> Result<Table, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("could not read file: {e}"))?;
    let text = raw.replace("\r\n", "\n").replace("\n ", "").replace("\n\t", "");
    let unescape = |v: &str| v.replace("\\n", " ").replace("\\,", ",").replace("\\;", ";");
    // "ORGANIZER;CN=Ana Brandt:mailto:ana@x.example" -> "Ana Brandt <ana@x.example>"
    let who = |params: &str, v: &str| {
        let name = params.split(';').find_map(|p| p.strip_prefix("CN=")).unwrap_or("").trim_matches('"');
        format!("{name} <{}>", v.trim().trim_start_matches("mailto:").trim_start_matches("MAILTO:"))
    };
    let when = |v: &str| { let d: String = v.chars().filter(char::is_ascii_digit).collect(); if d.len() >= 8 { format!("{}-{}-{}{}", &d[..4], &d[4..6], &d[6..8], if d.len() >= 12 { format!("T{}:{}", &d[8..10], &d[10..12]) } else { String::new() }) } else { v.to_string() } };
    let rows = text.split("BEGIN:VEVENT").skip(1).map(|ev| {
        let ev = ev.split("END:VEVENT").next().unwrap_or("");
        let (mut f, mut guests) = (std::collections::HashMap::<String, String>::new(), Vec::<String>::new());
        for l in ev.lines() {
            let Some((head, v)) = l.split_once(':') else { continue };
            let (key, params) = head.split_once(';').unwrap_or((head, ""));
            match key.to_ascii_uppercase().as_str() {
                "ATTENDEE" => guests.push(who(params, v)),
                "ORGANIZER" => { f.insert("o".into(), who(params, v)); }
                k @ ("UID" | "SUMMARY" | "DTSTART" | "RRULE" | "LOCATION" | "DESCRIPTION") => { f.entry(k.into()).or_insert_with(|| unescape(v.trim())); }
                _ => {}
            }
        }
        let g = |k: &str| f.get(k).cloned().unwrap_or_default();
        Ok(vec![g("UID"), g("SUMMARY"), when(&g("DTSTART")), g("o"), guests.join("; "), g("RRULE"), g("LOCATION"), g("DESCRIPTION")])
    }).collect::<Vec<Row>>();
    Ok(Table { columns: ["id", "subject", "start", "organizer", "attendees", "recurrence", "location", "description"].map(String::from).to_vec(), rows: Box::new(rows.into_iter()) })
}

/// Opens a workspace file by what it is: csv/tsv/jsonl stream, xlsx/json load whole, mail and contacts are parsed.
pub fn open_file(cfg: &Config, rel: &str, sheet: Option<&str>) -> Result<Table, String> {
    let ext = rel.split('#').next().unwrap_or("").rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let full = || -> Result<PathBuf, String> { sandbox_path(&cfg.workspace_dir, &tables::validate_workspace_rel_path(rel)?) };
    match ext.as_str() {
        "csv" if sheet.is_some_and(|s| s.eq_ignore_ascii_case("chat")) => crate::import_chat::open_chat(&full()?),
        "csv" => open_csv(&full()?, b','),
        "tsv" if sheet.is_some_and(|s| s.eq_ignore_ascii_case("chat")) => crate::import_chat::open_chat(&full()?),
        "tsv" => open_csv(&full()?, b'\t'),
        "jsonl" | "ndjson" if sheet.is_some_and(|s| s.eq_ignore_ascii_case("chat")) => crate::import_chat::open_chat(&full()?),
        "jsonl" | "ndjson" => open_jsonl(&full()?),
        "mbox" => open_mbox(&full()?),
        "eml" => { let raw = std::fs::read_to_string(full()?).map_err(|e| e.to_string())?; Ok(mail_table(Box::new(std::iter::once(Ok(mail_row(&raw)))))) }
        "vcf" => open_vcf(&full()?),
        "ics" => open_ics(&full()?),
        "txt" if tabular_text(&full()?) => open_csv(&full()?, b'\t'),
        "txt" | "md" => document(rel, std::fs::read_to_string(full()?).map_err(|e| e.to_string())?.split("\n\n").map(str::to_string).collect()),
        // "sheet": "table" (or "table2") imports a table read off a scan, with its first row as the columns.
        "pdf" | "png" | "jpg" | "jpeg" if sheet.is_some_and(|s| s.starts_with("table")) => {
            let n = sheet.and_then(|s| s[5..].parse::<usize>().ok()).unwrap_or(1);
            let mut found = crate::ocr::document_tables(&full()?)?;
            if n == 0 || n > found.len() { return Err(format!("{rel} has {} table(s)", found.len())); }
            let mut rows = found.swap_remove(n - 1);
            let columns = rows.remove(0);
            rows_from_json(&json!(columns), &json!(rows))
        }
        "pdf" | "png" | "jpg" | "jpeg" => document(rel, crate::ocr::document_pages(&full()?)?),
        "xlsx" | "xlsm" | "json" => {
            if ext == "json" && (sheet.is_some_and(|s| s.eq_ignore_ascii_case("chat")) || crate::import_chat::looks_like_chat_json(&full()?)) {
                return crate::import_chat::open_chat(&full()?);
            }
            let t = tables::load_table(cfg, rel, sheet)?;
            Ok(Table { columns: t.columns, rows: Box::new(t.rows.into_iter().map(Ok)) })
        }
        _ => Err(format!("cannot read .{ext} files. Supported: csv, tsv, xlsx, json, jsonl, mbox, eml, vcf, ics, pdf, txt, md. For anything else (an app, a screen), read it with your other tools and pass columns + rows, or call learn_task")),
    }
}

/// A .txt that is really a table: UTF-16 (Excel's "Unicode Text") or tab-separated lines.
fn tabular_text(p: &Path) -> bool {
    let mut b = [0u8; 4096];
    let n = std::fs::File::open(p).and_then(|mut f| f.read(&mut b)).unwrap_or(0);
    n >= 2 && (b[..2] == [0xFF, 0xFE] || b[..2] == [0xFE, 0xFF] || String::from_utf8_lossy(&b[..n]).lines().take(3).all(|l| l.contains('\t')))
}

/// A document as rows of file, part and text: one row per PDF page, or per run of paragraphs (about 4,000 characters) in plain text.
// A scanned page nothing could read (no add-on installed) becomes a row with a note.
fn document(rel: &str, parts: Vec<String>) -> Result<Table, String> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut run = String::new();
    let low = rel.to_ascii_lowercase();
    let prose = low.ends_with(".txt") || low.ends_with(".md");
    for part in parts {
        let part = part.trim();
        if part.is_empty() { if prose { continue; } else { rows.push(vec![rel.into(), (rows.len() + 1).to_string(), "[no text on this page: a scan that needs reading by OCR]".into()]); continue; } }
        if !prose { rows.push(vec![rel.into(), (rows.len() + 1).to_string(), part.into()]); continue; }
        if !run.is_empty() && run.len() + part.len() > 4000 { rows.push(vec![rel.into(), (rows.len() + 1).to_string(), std::mem::take(&mut run)]); }
        if !run.is_empty() { run.push_str("\n\n"); }
        run.push_str(part);
    }
    if !run.is_empty() { rows.push(vec![rel.into(), (rows.len() + 1).to_string(), run]); }
    Ok(Table { columns: ["file", "part", "text"].map(String::from).to_vec(), rows: Box::new(rows.into_iter().map(Ok)) })
}

/// Rows an agent read from any other system, passed in directly (small amounts only).
fn rows_from_json(columns: &Value, rows: &Value) -> Result<Table, String> {
    let cols: Vec<String> = columns.as_array().ok_or("columns must be a list of names")?
        .iter().map(|c| c.as_str().unwrap_or("").trim().to_string()).collect();
    if cols.is_empty() || cols.iter().any(|c| c.is_empty()) { return Err("columns must be non-empty names".into()); }
    let n = cols.len();
    let data = rows.as_array().ok_or("rows must be a list of lists")?.iter().map(|r| {
        let cells = r.as_array().ok_or("each row must be a list")?;
        Ok((0..n).map(|i| cells.get(i).map(text).unwrap_or_default()).collect())
    }).collect::<Result<Vec<Vec<String>>, &str>>()?;
    Ok(Table { columns: cols, rows: Box::new(data.into_iter().map(Ok)) })
}

// ---------- storing ----------

/// Writes the table as one JSON object per line, then swaps it in. Returns the row count.
/// With a `key` column the new rows are merged into the old copy instead of replacing it: a row
/// with a key already there is updated, the rest are added, and nothing is ever removed.
fn store(root: &Path, source: &str, origin: &str, by: &str, t: Table, key: Option<&str>) -> Result<usize, String> {
    let mut columns: Vec<String> = t.columns.iter().enumerate()
        .map(|(i, c)| if c.trim().is_empty() { format!("column_{}", i + 1) } else { c.trim().to_string() }).collect();
    if let Some(k) = key { if !columns.iter().any(|c| c == k) { return Err(format!("the key column '{k}' is not in the source (columns: {})", columns.join(", "))); } }
    std::fs::create_dir_all(dir(root)).map_err(|e| format!("save import: {e}"))?;
    let (path, tmp) = (dir(root).join(format!("{source}.jsonl")), dir(root).join(format!(".{source}.jsonl.tmp")));
    let written = (|| -> Result<usize, String> {
        let mut w = BufWriter::new(std::fs::File::create(&tmp).map_err(|e| format!("save import: {e}"))?);
        #[cfg(unix)]
        { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)); }
        let (mut n, mut bytes) = (0usize, 0u64);
        let mut fresh = std::collections::HashSet::new();
        for row in t.rows {
            let row = row?;
            if n >= MAX_ROWS { return Err(format!("more than {MAX_ROWS} rows; import it in parts (by year or type)")); }
            let mut o = Map::new();
            for (i, c) in columns.iter().enumerate() {
                o.insert(c.clone(), json!(row.get(i).map_or(String::new(), |v| v.chars().take(MAX_CELL_CHARS).collect())));
            }
            if let Some(v) = key.and_then(|k| o[k].as_str()).filter(|v| !v.is_empty()) { fresh.insert(v.to_string()); }
            let line = Value::Object(o).to_string();
            bytes += line.len() as u64 + 1;
            if bytes > MAX_BYTES { return Err("source is bigger than 2 GB; import it in parts".into()); }
            writeln!(w, "{line}").map_err(|e| format!("save import: {e}"))?;
            n += 1;
        }
        if let (Some(k), Ok(old)) = (key, std::fs::File::open(&path)) {
            for line in BufReader::new(old).lines().map_while(Result::ok) {
                let Ok(Value::Object(o)) = serde_json::from_str(&line) else { continue };
                if o.get(k).and_then(Value::as_str).is_some_and(|v| fresh.contains(v)) { continue; }
                if n >= MAX_ROWS { return Err(format!("more than {MAX_ROWS} rows; import it in parts (by year or type)")); }
                writeln!(w, "{line}").map_err(|e| format!("save import: {e}"))?;
                n += 1;
            }
        }
        w.flush().map_err(|e| format!("save import: {e}"))?;
        w.get_ref().sync_all().map_err(|e| format!("save import: {e}"))?;
        Ok(n)
    })();
    let n = match written {
        Ok(0) => { let _ = std::fs::remove_file(&tmp); return Err("nothing to import: no rows".into()); }
        Ok(n) => n,
        Err(e) => { let _ = std::fs::remove_file(&tmp); return Err(e); }
    };
    std::fs::rename(&tmp, &path).map_err(|e| format!("save import: {e}"))?;
    let old_meta = meta(root, source);
    if key.is_some() { // columns an older copy had stay known
        for c in old_meta.as_ref().and_then(|m| serde_json::from_value::<Vec<String>>(m["columns"].clone()).ok()).unwrap_or_default() {
            if !columns.contains(&c) { columns.push(c); }
        }
    }
    let mut meta = json!({ "source": source, "origin": origin.chars().take(200).collect::<String>(), "columns": columns,
        "rows": n, "imported_ms": now_millis(), "imported_by": by });
    for k in ["category", "cat_by"] { // importing a source again keeps the category it has
        if let Some(v) = old_meta.as_ref().and_then(|m| m.get(k)) { meta[k] = v.clone(); }
    }
    atomic_write_bytes_with_mode(&dir(root).join(format!("{source}.json")), meta.to_string().as_bytes(), Some(0o600))
        .map_err(|e| format!("save import: {e}"))?;
    Ok(n)
}

/// One company-memory line per source so every agent knows the data exists.
fn announce(root: &Path, role: Role, author: &str, source: &str, rows: usize, columns: &[String]) -> Result<(), String> {
    let tag = format!("[import:{source}] ");
    for e in load_company_memory(root).iter().filter(|e| e.content.starts_with(&tag)) {
        let _ = delete_company_memory(root, role, &e.id);
    }
    let shown: Vec<&str> = columns.iter().take(25).map(String::as_str).collect();
    let note = format!("{tag}{rows} rows imported from '{source}'. Columns: {}. Search with query_company_db table=imported query=<words>.", shown.join(", "));
    add_company_memory(root, role, author, "fact", "managers", &note).map(|_| ()).map_err(|(_, m)| m)
}

fn finish(root: &Path, role: Role, author: &str, source: &str, origin: &str, t: Table, key: Option<&str>) -> Result<String, String> {
    let rows = store(root, source, origin, author, t, key)?;
    let columns: Vec<String> = meta(root, source).map(|m| serde_json::from_value(m["columns"].clone()).unwrap_or_default()).unwrap_or_default();
    announce(root, role, author, source, rows, &columns)?;
    Ok(json!({ "ok": true, "source": source, "rows": rows, "columns": columns, "who_can_search_it": "admin, pm, ae and office only, not installers or members" }).to_string())
}

/// True when an import was read from this workspace file: the original an agent must never write over.
pub fn is_import_source(root: &Path, rel: &str) -> bool {
    let rel = rel.trim().trim_start_matches("./");
    all_meta(root).iter().any(|d| d["file"].as_str() == Some(rel))
}

pub(crate) fn meta(root: &Path, source: &str) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(dir(root).join(format!("{source}.json"))).ok()?).ok()
}

/// Imported tables still waiting for a category, new arrivals first; `retry` also takes those the filing clerk filed by
/// name while the model was out of reach or answered badly fewer than three times.
pub(crate) fn unsorted(root: &Path, retry: bool) -> Vec<Value> {
    let mut out: Vec<(bool, Value)> = all_meta(root).into_iter().filter_map(|m| crate::filing::waiting(&m, retry).map(|again| (again, m))).collect();
    out.sort_by_key(|(again, _)| *again);
    out.into_iter().map(|(_, m)| m).collect()
}

/// The first guess by name, only for a table nobody has put anywhere yet.
pub(crate) fn name_if_new(root: &Path, source: &str, category: &str) {
    if meta(root, source).is_some_and(|m| m["category"].is_null()) {
        let _ = set_category(root, source, Some(category), "rules");
    }
}

/// Sets a table's category (`None` gives it back to the filing clerk). The clerk's own choice never replaces a person's.
pub(crate) fn set_category(root: &Path, source: &str, category: Option<&str>, by: &str) -> Result<Value, String> {
    let mut m = meta(root, source).ok_or("no such table in the company database")?;
    if by != "person" && m["cat_by"] == "person" { return Ok(m); }
    match category {
        Some(c) => crate::filing::mark(&mut m, c, by),
        None => { m["category"] = Value::Null; m["cat_by"] = Value::Null; }
    }
    atomic_write_bytes_with_mode(&dir(root).join(format!("{source}.json")), m.to_string().as_bytes(), Some(0o600)).map_err(|e| format!("save import: {e}"))?;
    Ok(m)
}

/// A person's (or their agent's) category for an imported table, for roles that may read imported data.
pub fn categorize(root: &Path, role: Role, source: &str, category: Option<&str>) -> Result<Value, String> {
    if !role.can_manage_clients() {
        return Err(format!("forbidden: role '{}' cannot change imported company data", role.as_str()));
    }
    set_category(root, &clean_source(source)?, category, "person")
}

// ---------- agent tool ----------

/// `import_records`: a workspace `file`, rows the agent supplies (`columns` + `rows`), or `from` a saved source.
/// With `every_hours` (admin only) a file is saved and refreshed on that schedule. What comes in is filed under a category right after.
pub fn import_records(cfg: &Config, root: &Path, role: Role, author: &str, args: &Value) -> Result<String, String> {
    let out = import_one(cfg, root, role, author, args);
    if out.is_ok() {
        crate::filing::kick(cfg, root);
        if crate::signal_triggers::has_enabled_rules(root) {
            let mut rcfg = root_config(root);
            if !cfg.model_base_url.trim().is_empty() {
                rcfg.model_base_url = cfg.model_base_url.clone();
                rcfg.model_id = cfg.model_id.clone();
                rcfg.api_key = cfg.api_key.clone();
            }
            let lib = std::sync::Arc::new(std::sync::Mutex::new(crate::library::Library::load(root)));
            let _ = crate::signal_triggers::scan_imported_tables_for_signals(&rcfg, &lib, true);
        }
    }
    out
}

fn import_one(cfg: &Config, root: &Path, role: Role, author: &str, args: &Value) -> Result<String, String> {
    if !role.can_manage_clients() {
        return Err(format!("forbidden: role '{}' cannot import company data", role.as_str()));
    }
    if let Some(name) = args["from"].as_str() {
        return run_saved(root, role, author, &clean_source(name)?);
    }
    let source = clean_source(args["source"].as_str().unwrap_or(""))?;
    let origin = args["origin"].as_str().unwrap_or("");
    match args["file"].as_str().map(str::trim).filter(|f| !f.is_empty()) {
        Some(f) => {
            let sheet = args["sheet"].as_str().or_else(|| {
                (source == "chat" || source.starts_with("chat-") || source.starts_with("chat_")).then_some("chat")
            });
            let table = open_file(cfg, f, sheet)?;
            let key = args["key"].as_str().map(str::trim).filter(|k| !k.is_empty());
            let mut out = finish(root, role, author, &source, origin, table, key)?;
            if let Some(mut m) = meta(root, &source) {
                m["file"] = json!(f.trim_start_matches("./"));
                let _ = atomic_write_bytes_with_mode(&dir(root).join(format!("{source}.json")), m.to_string().as_bytes(), Some(0o600));
            }
            if args["sheet"].as_str().is_none() && f.to_ascii_lowercase().ends_with(".xlsx") {
                let names: Vec<String> = tables::validate_workspace_rel_path(f).ok().and_then(|r| std::fs::read(cfg.workspace_dir.join(r)).ok())
                    .and_then(|b| crate::docs::xlsx_sheets(&b).ok()).map(|s| s.into_iter().map(|s| s.name).collect()).unwrap_or_default();
                if names.len() > 1 {
                    let mut v: Value = serde_json::from_str(&out).map_err(|e| e.to_string())?;
                    v["note"] = json!(format!("Only the first sheet was imported. The workbook has {} sheets: {}. Check this is the one wanted, or import another with \"sheet\": name (its own source name).", names.len(), names.join(", ")));
                    out = v.to_string();
                }
            }
            if let Some(h) = args["every_hours"].as_u64() {
                if !role.is_admin() { return Err("forbidden: only an administrator can schedule a refresh".into()); }
                save_source(root, &source, json!({ "kind": "file", "file": f, "key": key, "every_hours": h.clamp(1, 24 * 90) }))?;
            }
            Ok(out)
        }
        None => finish(root, role, author, &source, origin, rows_from_json(&args["columns"], &args["rows"])?, args["key"].as_str().map(str::trim).filter(|k| !k.is_empty())),
    }
}

/// When someone hands over a file and asks for it to be brought in, Ergon does the import itself before the agent
/// starts, so the agent never retypes the rows. Returns what to tell the agent, or None when the message asks for no import.
pub fn bring_in_note(cfg: &Config, root: &Path, role: Role, author: &str, message: &str) -> Option<String> {
    let low = message.to_lowercase();
    if !role.can_manage_clients() || !["bring in", "bring it in", "bring that in", "import", "load it", "load that", "load this", "pull in", "into the company database", "into the database"].iter().any(|k| low.contains(k)) {
        return None;
    }
    const EXTS: &[&str] = &["csv", "tsv", "xlsx", "xlsm", "pdf", "txt", "md", "json", "jsonl", "mbox", "eml", "vcf"];
    let mut files: Vec<&str> = Vec::new();
    for tok in message.split_whitespace() {
        let t = tok.trim_matches(|c: char| matches!(c, '"' | '\'' | '(' | ')' | ',' | ':' | ';' | '.' | '`') && c != '/');
        let t = t.trim_end_matches(|c: char| c == '.' || c == ',');
        let ext = t.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        if t.contains('.') && EXTS.contains(&ext.as_str()) && !files.contains(&t) && sandbox_path(&cfg.workspace_dir, t).is_ok_and(|p| p.is_file()) { files.push(t); }
    }
    let mut notes = Vec::new();
    for f in files.into_iter().take(3) {
        let stem = f.rsplit('/').next().unwrap_or(f).rsplit_once('.').map(|x| x.0).unwrap_or(f);
        let mut source: String = stem.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        source = source.trim_matches('-').chars().take(40).collect();
        if source.is_empty() { source = "import".into(); }
        notes.push(match import_records(cfg, root, role, author, &json!({ "source": source, "file": f })) {
            Ok(out) => {
                let v: Value = serde_json::from_str(&out).unwrap_or(Value::Null);
                format!("{f} is now in the company database as source '{source}' ({} rows; columns: {}){}{}", v["rows"], v["columns"].as_array().map(|c| c.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default(),
                    if f.to_ascii_lowercase().ends_with(".pdf") { "; a PDF comes in as page text, one row per page" } else { "" }, v["note"].as_str().map(|n| format!("; {n}")).unwrap_or_default())
            }
            Err(e) => format!("importing {f} did not work: {e}"),
        });
    }
    (!notes.is_empty()).then(|| format!("(Ergon already did the import step: {}. Do not import or retype it again. Count and total with tally_imported or read it with query_company_db.)", notes.join(" | ")))
}

// ---------- saved sources and the schedule ----------

fn sources_path(root: &Path) -> PathBuf {
    company_dir(root).join("import_sources.json")
}

pub fn load_sources(root: &Path) -> Map<String, Value> {
    std::fs::read(sources_path(root)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn write_sources(root: &Path, s: &Map<String, Value>) -> Result<(), String> {
    atomic_write_bytes_with_mode(&sources_path(root), Value::Object(s.clone()).to_string().as_bytes(), Some(0o600)).map_err(|e| format!("save sources: {e}"))
}

/// Remember how to fetch a source again. Keeps the last-run record if there is one.
pub fn save_source(root: &Path, source: &str, def: Value) -> Result<(), String> {
    let mut all = load_sources(root);
    let mut def = def;
    if let (Some(old), Some(new)) = (all.get(source).and_then(Value::as_object), def.as_object_mut()) {
        for k in ["last_ok_ms", "last_error", "last_error_ms"] { if let Some(v) = old.get(k) { new.insert(k.into(), v.clone()); } }
    }
    all.insert(source.to_string(), def);
    write_sources(root, &all)
}

pub fn forget_source(root: &Path, source: &str) -> Result<bool, String> {
    let mut all = load_sources(root);
    let had = all.remove(source).is_some();
    write_sources(root, &all)?;
    Ok(had)
}

/// Proves a source can be reached (opens the file, or connects and lists the tables).
fn check(root: &Path, def: &Value) -> Result<(), String> {
    match def["kind"].as_str().unwrap_or("") {
        "file" => open_file(&root_config(root), def["file"].as_str().unwrap_or(""), None).map(drop),
        "chat" => {
            let rel = def["file"].as_str().unwrap_or("");
            let full = sandbox_path(&root_config(root).workspace_dir, &tables::validate_workspace_rel_path(rel)?)?;
            crate::import_chat::open_chat(&full).map(drop)
        }
        "outlook" | "outlook_calendar" => import_mail::check(root, def),
        "rest" | "googlesheet" => import_web::check(root, def),
        _ => import_db::tables(root, def).map(drop),
    }
}

fn root_config(root: &Path) -> Config {
    let saved = crate::load_saved_model_config(root);
    Config {
        data_dir: root.to_path_buf(),
        workspace_dir: root.join("workspace"),
        memory_path: root.join("memory.md"),
        model_base_url: saved
            .as_ref()
            .map(|s| s.model_base_url.clone())
            .or_else(|| std::env::var("ERGON_MODEL_BASE_URL").ok())
            .unwrap_or_default(),
        model_id: saved
            .as_ref()
            .map(|s| s.model_id.clone())
            .or_else(|| std::env::var("ERGON_MODEL_ID").ok())
            .unwrap_or_default(),
        api_key: saved
            .and_then(|s| s.api_key)
            .or_else(|| std::env::var("ERGON_MODEL_API_KEY").ok()),
    }
}

/// A database table's dataset name: the source, a dash, the table.
fn table_source(source: &str, table: &str) -> String {
    let t: String = table.to_ascii_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    format!("{source}-{t}").chars().take(40).collect()
}

/// Fetches a saved source and stores it. A database without a query brings in every table, one dataset each.
fn pull(root: &Path, role: Role, author: &str, source: &str, def: &Value) -> Result<String, String> {
    let origin = format!("saved source {source}");
    let query = def["query"].as_str().map(str::trim).filter(|q| !q.is_empty());
    let key = def["key"].as_str().map(str::trim).filter(|k| !k.is_empty());
    match (def["kind"].as_str().unwrap_or(""), query) {
        ("rest", _) => finish(root, role, author, source, &origin, import_web::rest(root, def)?, key),
        ("googlesheet", _) => finish(root, role, author, source, &origin, import_web::googlesheet(root, def)?, key),
        // Mail is merged by message id and only asks for what arrived since the last run.
        ("outlook", _) => finish(root, role, author, source, &origin, import_mail::outlook(root, def)?, key.or(Some("id"))),
        ("outlook_calendar", _) => finish(root, role, author, source, &origin, import_mail::calendar(root, def)?, key.or(Some("id"))),
        ("file", _) => finish(root, role, author, source, &origin, open_file(&root_config(root), def["file"].as_str().unwrap_or(""), None)?, key),
        ("chat", _) => {
            let rel = def["file"].as_str().unwrap_or("");
            let full = sandbox_path(&root_config(root).workspace_dir, &tables::validate_workspace_rel_path(rel)?)?;
            finish(root, role, author, source, &origin, crate::import_chat::open_chat(&full)?, key)
        }
        (_, Some(_)) => finish(root, role, author, source, &origin, import_db::fetch(root, def, None)?, key),
        _ => {
            let (mut done, mut failed) = (Vec::new(), Vec::new());
            for t in import_db::tables(root, def)? {
                let name = table_source(source, &t);
                match import_db::fetch(root, def, Some(&t)).and_then(|tb| finish(root, role, author, &name, &origin, tb, None)) {
                    Ok(r) => done.push(json!({ "source": name, "rows": serde_json::from_str::<Value>(&r).map_or(0, |v| v["rows"].as_u64().unwrap_or(0)) })),
                    Err(e) => failed.push(format!("{t}: {e}")),
                }
            }
            if !failed.is_empty() { return Err(format!("{} of {} tables failed. {}", failed.len(), failed.len() + done.len(), failed.join("; "))); }
            let rows: u64 = done.iter().map(|d| d["rows"].as_u64().unwrap_or(0)).sum();
            Ok(json!({ "ok": true, "source": source, "rows": rows, "datasets": done }).to_string())
        }
    }
}

fn run_saved(root: &Path, role: Role, author: &str, source: &str) -> Result<String, String> {
    let def = load_sources(root).get(source).cloned().ok_or_else(|| format!("no saved source named '{source}'"))?;
    let res = pull(root, role, author, source, &def);
    let mut all = load_sources(root);
    if let Some(d) = all.get_mut(source).and_then(Value::as_object_mut) {
        match &res {
            Ok(_) => { d.insert("last_ok_ms".into(), json!(now_millis())); d.remove("last_error"); }
            Err(e) => { d.insert("last_error".into(), json!(e.chars().take(300).collect::<String>())); d.insert("last_error_ms".into(), json!(now_millis())); }
        }
        let _ = write_sources(root, &all);
    }
    res
}

/// Refreshes every saved source that is due. `notify` hears about each failure (once per failure).
pub fn sync_due(root: &Path, now: u64, mut notify: impl FnMut(&str, &str)) -> usize {
    let mut ran = 0;
    for (name, def) in load_sources(root) {
        let every = def["every_hours"].as_u64().unwrap_or(0);
        let last = def["last_ok_ms"].as_u64().unwrap_or(0).max(def["last_error_ms"].as_u64().unwrap_or(0));
        if every == 0 || now.saturating_sub(last) < every * 3_600_000 { continue; }
        ran += 1;
        if let Err(e) = run_saved(root, Role::Admin, "default", &name) {
            notify(&format!("Old data from {name} was not refreshed"), &e);
        }
    }
    ran
}

/// Saved sources with their last result, for the admin screen. Secrets never appear here.
pub fn list(root: &Path) -> Vec<Value> {
    let saved = load_sources(root);
    let mut out: Vec<Value> = all_meta(root).into_iter().map(|mut m| {
        m["saved"] = json!(saved.get(m["source"].as_str().unwrap_or("")));
        m
    }).collect();
    for (name, def) in &saved {
        if !out.iter().any(|m| m["source"] == name.as_str()) { out.push(json!({ "source": name, "rows": 0, "saved": def })); }
    }
    out
}

/// Admin: save a source (`name`, `kind`, `file` or `connection` text, optional `query`, `every_hours`) and fetch it once now.
/// The connection text goes to the encrypted vault and is never shown again.
pub fn save_and_run(root: &Path, admin: &str, body: &Value) -> Result<Value, String> {
    let name = clean_source(body["name"].as_str().unwrap_or(""))?;
    let kind = body["kind"].as_str().unwrap_or("file");
    if !["file", "chat", "outlook", "outlook_calendar", "googlesheet", "rest", "sqlite", "access", "postgres", "mysql", "sqlserver"].contains(&kind) { return Err(format!("unknown source kind '{kind}'")); }
    let mut def = json!({ "kind": kind, "every_hours": body["every_hours"].as_u64().unwrap_or(0).min(24 * 90) });
    if let Some(n) = body["since_days"].as_u64() { def["since_days"] = json!(n); }
    if matches!(kind, "outlook" | "outlook_calendar" | "googlesheet") { def["person"] = json!(admin); } // only the signed-in person's own mailbox, never someone else's
    for k in ["file", "query", "key", "folder", "sheet", "range", "app", "url", "rows_path", "next_path", "next_token_path", "next_token_param"] {
        if let Some(v) = body[k].as_str() { def[k] = json!(v); }
    }
    if let Some(conn) = body["connection"].as_str().filter(|c| !c.trim().is_empty()) {
        let (tmp, key) = (format!("import:{name}:try"), format!("import:{name}"));
        set_secret(root, &tmp, conn.trim())?;
        def["secret"] = json!(tmp);
        let ok = check(root, &def);
        let _ = delete_secret(root, &tmp);
        ok?;
        set_secret(root, &key, conn.trim())?;
        def["secret"] = json!(key);
    } else if let Some(old) = load_sources(root).get(&name).and_then(|d| d["secret"].as_str()) {
        def["secret"] = json!(old); // editing a source without retyping its connection keeps the saved one
        check(root, &def)?;
    } else {
        check(root, &def)?; // a source that cannot be reached is not saved
    }
    save_source(root, &name, def)?;
    run_now(root, admin, &name)
}

pub fn run_now(root: &Path, admin: &str, name: &str) -> Result<Value, String> {
    let out = run_saved(root, Role::Admin, admin, &clean_source(name)?)?;
    let val: Value = serde_json::from_str(&out).map_err(|e| e.to_string())?;
    if crate::signal_triggers::has_enabled_rules(root) {
        let rcfg = root_config(root);
        let lib = std::sync::Arc::new(std::sync::Mutex::new(crate::library::Library::load(root)));
        let _ = crate::signal_triggers::scan_imported_tables_for_signals(&rcfg, &lib, true);
    }
    Ok(val)
}

pub fn forget(root: &Path, name: &str) -> Result<bool, String> {
    let name = clean_source(name)?;
    let had = forget_source(root, &name)?;
    let _ = delete_secret(root, &format!("import:{name}"));
    Ok(had)
}

// ---------- reading it back ----------

fn all_meta(root: &Path) -> Vec<Value> {
    let Ok(d) = std::fs::read_dir(dir(root)) else { return vec![] };
    let mut v: Vec<Value> = d.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok()).collect();
    v.sort_by(|a, b| a["source"].as_str().cmp(&b["source"].as_str()));
    v
}

/// `imports`: one row per source. `imported`: matching rows of every source, each tagged `_source`.
/// Returns (matching rows, the first `limit` of them). Reads a file line by line.
pub fn query(root: &Path, role: Role, table: &str, q: Option<&str>, limit: usize) -> Result<(usize, Vec<Value>), (u16, String)> {
    if !role.can_manage_clients() {
        return Err((403, "forbidden: role cannot read imported company data".into()));
    }
    let sets = all_meta(root);
    if table == "imports" {
        let rows: Vec<Value> = sets.iter().map(|d| {
            let s = d["source"].as_str().unwrap_or("");
            let mut d = d.clone();
            d["saved"] = json!(load_sources(root).get(s));
            d
        }).filter(|d| q.is_none_or(|q| crate::company_db::value_matches_query(d, q))).collect();
        return Ok((rows.len(), rows.into_iter().take(limit).collect()));
    }
    let (mut total, mut out) = (0, Vec::new());
    for d in &sets {
        let source = d["source"].as_str().unwrap_or("");
        let Ok(f) = std::fs::File::open(dir(root).join(format!("{source}.jsonl"))) else { continue };
        for line in BufReader::new(f).lines().map_while(Result::ok) {
            // Cheap text test first; the exact one only runs on lines that pass it.
            if q.is_some_and(|q| !q.chars().any(|c| c == '"' || c == '\\' || c.is_control()) && !line.to_ascii_lowercase().contains(q)) { continue; }
            let Ok(Value::Object(mut o)) = serde_json::from_str(&line) else { continue };
            o.insert("_source".into(), json!(source));
            let v = Value::Object(o);
            if q.is_none_or(|q| crate::company_db::value_matches_query(&v, q)) {
                total += 1;
                if out.len() < limit { out.push(v); }
            }
        }
    }
    Ok((total, out))
}

/// "1,234.50", "1.234,50", "$ 300", "(12)" as a number; None when there are no digits.
pub(crate) fn number(s: &str) -> Option<f64> {
    let neg = s.contains('-') || (s.trim().starts_with('(') && s.trim().ends_with(')'));
    let t: String = s.chars().filter(|c| c.is_ascii_digit() || matches!(c, '.' | ',')).collect();
    if !t.bytes().any(|b| b.is_ascii_digit()) { return None; }
    let dec = match (t.rfind('.'), t.rfind(',')) {
        (Some(d), Some(c)) => Some(d.max(c)),
        (None, Some(c)) if t.len() - c - 1 != 3 || t.matches(',').count() == 1 && t.len() - c - 1 <= 2 => Some(c),
        (Some(d), None) if t.matches('.').count() == 1 => Some(d),
        _ => None,
    };
    let n: f64 = t.char_indices().filter_map(|(i, c)| match c { '0'..='9' => Some(c), _ if Some(i) == dec => Some('.'), _ => None }).collect::<String>().parse().ok()?;
    Some(if neg { -n } else { n })
}

/// Counts, totals or groups the rows of imported data, so an agent never has to add up rows by hand.
/// `where` keeps rows whose column equals the value (ignoring case); `sum` totals a column; `group_by` splits by a column (50 largest).
pub fn tally(root: &Path, role: Role, args: &Value) -> Result<Value, String> {
    if !role.can_manage_clients() { return Err("forbidden: role cannot read imported company data".into()); }
    let source = clean_source(args["source"].as_str().ok_or("tally_imported needs a source")?)?;
    let f = std::fs::File::open(dir(root).join(format!("{source}.jsonl"))).map_err(|_| format!("no imported data called '{source}'"))?;
    let filters: Vec<(String, String)> = args["where"].as_object().into_iter().flatten().map(|(k, v)| (k.clone(), text(v).trim().to_lowercase())).collect();
    let (sum_col, group) = (args["sum"].as_str(), args["group_by"].as_str());
    let have: Vec<String> = meta(root, &source).map(|m| serde_json::from_value(m["columns"].clone()).unwrap_or_default()).unwrap_or_default();
    if let Some(bad) = filters.iter().map(|(k, _)| k.as_str()).chain(sum_col).chain(group).find(|c| !have.iter().any(|h| h == c)) {
        return Err(format!("'{bad}' is not a column of {source}. Columns: {}", have.join(", ")));
    }
    let (mut rows, mut sum, mut groups) = (0u64, 0f64, std::collections::BTreeMap::<String, (u64, f64)>::new());
    for line in BufReader::new(f).lines().map_while(Result::ok) {
        let Ok(Value::Object(o)) = serde_json::from_str(&line) else { continue };
        if filters.iter().any(|(k, v)| o.get(k).map(|x| text(x).trim().to_lowercase()) != Some(v.clone())) { continue; }
        let amount = sum_col.and_then(|c| o.get(c)).and_then(|v| number(&text(v))).unwrap_or(0.0);
        rows += 1;
        sum += amount;
        if let Some(g) = group {
            let e = groups.entry(o.get(g).map(text).unwrap_or_default()).or_default();
            e.0 += 1;
            e.1 += amount;
        }
    }
    let mut out = json!({ "source": source, "rows": rows });
    if sum_col.is_some() { out["sum"] = json!((sum * 100.0).round() / 100.0); }
    if group.is_some() {
        let mut g: Vec<_> = groups.into_iter().collect();
        g.sort_by(|a, b| b.1 .0.cmp(&a.1 .0));
        out["groups"] = json!(g.into_iter().take(50).map(|(k, (n, s))| json!({ "value": k, "rows": n, "sum": (s * 100.0).round() / 100.0 })).collect::<Vec<_>>());
    }
    Ok(out)
}

pub fn count(root: &Path) -> usize {
    all_meta(root).iter().map(|d| d["rows"].as_u64().unwrap_or(0) as usize).sum()
}
