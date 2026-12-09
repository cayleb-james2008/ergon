//! Sandboxed workspace filesystem/URL tools, export helpers, and honesty checks.

use crate::*;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------
// Sandboxed workspace paths + small helpers
// ---------------------------------------------------------------------------

/// Lexically normalise an absolute path: drop `.` components and
/// resolve `..` by popping (never above the filesystem root).
fn normalize_absolute(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in p.components() {
        match comp {
            Component::RootDir => out.push("/"),
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Prefix(_) => {}
        }
    }
    out
}

static FILE_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// One lock per file or folder, for load-change-save sequences, so people
/// never queue behind each other's saves.
pub(crate) fn path_lock(path: &Path) -> std::sync::Arc<std::sync::Mutex<()>> {
    static LOCKS: std::sync::Mutex<std::collections::BTreeMap<PathBuf, std::sync::Arc<std::sync::Mutex<()>>>> =
        std::sync::Mutex::new(std::collections::BTreeMap::new());
    LOCKS.lock().unwrap_or_else(|p| p.into_inner()).entry(path.to_path_buf()).or_default().clone()
}

/// Atomically write `bytes` to `full` using a unique temporary file in the same
/// parent directory, cleaning up on failure so concurrent writes never collide.
pub(crate) fn atomic_write_bytes(full: &Path, bytes: &[u8]) -> std::io::Result<()> {
    atomic_write_bytes_with_mode(full, bytes, None)
}

/// Atomically write `bytes` to `full`, applying optional POSIX file mode bits
/// on the temporary file before renaming into place.
pub(crate) fn atomic_write_bytes_with_mode(
    full: &Path,
    bytes: &[u8],
    mode: Option<u32>,
) -> std::io::Result<()> {
    // In a shared space, a write over someone else's newer version is held, never made.
    crate::space_files::guard_write(full, bytes).map_err(std::io::Error::other)?;
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let seq = FILE_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = full
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let tmp = full.with_file_name(format!(".{file_name}.ergon-{seq}.tmp"));
    let write_res = std::fs::File::create(&tmp).and_then(|mut f| {
        use std::io::Write as _;
        f.write_all(bytes)?;
        // Durable before it replaces the old copy: a power cut leaves
        // the old file or the new one, never an empty one.
        f.sync_all()?;
        #[cfg(unix)]
        if let Some(m) = mode {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(m))?;
        }
        #[cfg(not(unix))]
        let _ = mode;
        std::fs::rename(&tmp, full)
    });
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        if e.kind() == std::io::ErrorKind::StorageFull {
            log_disk_full(full);
        }
        return Err(e);
    }
    crate::space_files::wrote(full, bytes);
    Ok(())
}

/// Most saves are best-effort, so a full disk would otherwise go unseen in
/// the log. Said at most once a minute.
fn log_disk_full(path: &Path) {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = crate::records::now_millis();
    let last = LAST.load(Ordering::Relaxed);
    if now.saturating_sub(last) >= 60_000
        && LAST.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_ok()
    {
        let msg = format!("disk full: could not save {}; new changes are not kept until space is freed", path.display());
        // The log file is on the same full disk; stderr reaches the service log.
        eprintln!("[{}] ERROR [storage] {msg}", crate::logging::now_utc_iso());
        crate::logging::error("storage", &msg);
    }
}

/// Resolve `rel` inside `root`, rejecting absolute paths and any escape
/// — including through symlinks. Every file tool goes through here.
///
/// The walk is a queue of components over the canonicalised root.
/// Whenever the component just added is a symlink (checked with
/// `symlink_metadata`, which sees DANGLING links too — `exists()` does
/// not, and that blindness was a proven escape), the link's target
/// components are pushed back onto the FRONT of the queue and walked
/// like any other components — so a target that itself contains links
/// or `..` steps is fully re-resolved, never trusted lexically. (A
/// previous version substituted the target lexically and only checked
/// the final path; a link to `y/secret` with `y` itself a link outside
/// walked straight through it.) At every step the current path must be
/// inside the root or an ancestor of it (the walk may pass through `/`
/// while resolving an absolute target); the finished path must be
/// inside the root. Chains are capped at 16 resolutions.
/// Extra rules for paths the agent writes, moves or deletes: never inside a
/// `.git` directory (a written `.git/config` or hook runs code the next time
/// git touches the workspace), and never a name Windows treats specially
/// (`a:b` is an alternate data stream; `con`, `nul`, `com1`... are devices).
pub(crate) fn check_agent_write_path(rel: &str) -> Result<(), String> {
    const DEVICES: &[&str] = &["con", "prn", "aux", "nul", "conin$", "conout$"];
    for comp in rel.split(['/', '\\']) {
        let low = comp.trim_end_matches(['.', ' ']).to_ascii_lowercase();
        if low == ".git" || low == "git~1" {
            return Err(format!("cannot write inside a .git folder: {rel}"));
        }
        if comp.contains(':') {
            return Err(format!("file names cannot contain ':': {rel}"));
        }
        let stem = low.split('.').next().unwrap_or("").trim_end();
        let numbered = (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit();
        if DEVICES.contains(&stem) || numbered {
            return Err(format!("'{comp}' is a reserved device name on Windows: {rel}"));
        }
    }
    Ok(())
}

/// write_file and patch_file only write text, so over a real document (spreadsheet, PDF, Word, database) they only ever
/// corrupt it; and a file an import was read from is the original. Neither is written over. The agent writes its work under a new name.
fn check_not_a_given_file(cfg: &Config, root_data_dir: &Path, rel: &str) -> Result<(), String> {
    const DOCS: &[&str] = &["xlsx", "xlsm", "xls", "pdf", "docx", "doc", "pptx", "mdb", "accdb", "sqlite", "db"];
    let Ok(full) = sandbox_path(&cfg.workspace_dir, rel) else { return Ok(()) };
    let ext = rel.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    if full.is_file() && (DOCS.contains(&ext.as_str()) || crate::import::is_import_source(root_data_dir, rel)) {
        return Err(format!("{rel} is a file you were given, not one you made, so it is never written over. Save your work under a new name."));
    }
    Ok(())
}

thread_local! {
    /// A window picture waiting to be shown to the model with the next tool result.
    static PICTURE: std::cell::Cell<Option<String>> = const { std::cell::Cell::new(None) };
}

pub fn take_picture() -> Option<String> {
    PICTURE.take()
}

/// A missing file with what really sits in its folder, so the next step names a real file instead of guessing again.
fn missing_file_hint(tool: &str, rel: &str, full: &Path) -> String {
    let mut names: Vec<String> = full.parent().and_then(|d| std::fs::read_dir(d).ok()).map(|rd| rd.filter_map(|e| e.ok()).map(|e| format!("{}{}", e.file_name().to_string_lossy(), if e.path().is_dir() { "/" } else { "" })).collect()).unwrap_or_default();
    names.sort();
    names.truncate(30);
    if names.is_empty() { format!("{tool} {rel}: no such file, and its folder does not exist either: list_dir the parent folders first") } else { format!("{tool} {rel}: no such file. That folder holds: {}", names.join(", ")) }
}

pub fn sandbox_path(root: &Path, rel: &str) -> Result<PathBuf, String> {
    sandbox_path_resolving(root, rel, true)
}

/// Like `sandbox_path`, but the FINAL component is not resolved when
/// `resolve_final` is false — used by move_file's source, where the
/// thing being moved is the link itself, not its target.
pub fn sandbox_path_resolving(
    root: &Path,
    rel: &str,
    resolve_final: bool,
) -> Result<PathBuf, String> {
    let rel = rel.trim();
    if rel.is_empty() {
        return Ok(root.to_path_buf());
    }
    let p = Path::new(rel);
    if p.is_absolute() {
        return Err(format!("absolute paths are not allowed: {rel}"));
    }
    enum Step {
        Push(std::ffi::OsString),
        Pop,
    }
    let mut queue: std::collections::VecDeque<Step> = std::collections::VecDeque::new();
    for comp in p.components() {
        match comp {
            Component::Normal(part) => queue.push_back(Step::Push(part.to_os_string())),
            Component::CurDir => {}
            _ => return Err(format!("path escapes the workspace: {rel}")),
        }
    }
    let canon_root = root
        .canonicalize()
        .unwrap_or_else(|_| normalize_absolute(root));
    let mut cur = canon_root.clone();
    let mut hops = 0usize;
    while let Some(step) = queue.pop_front() {
        match step {
            Step::Pop => {
                cur.pop();
            }
            Step::Push(part) => {
                cur.push(&part);
                let is_final = queue.is_empty();
                if !is_final || resolve_final {
                    if let Ok(md) = cur.symlink_metadata() {
                        if md.file_type().is_symlink() {
                            hops += 1;
                            if hops > 16 {
                                return Err(format!("path escapes the workspace: {rel}"));
                            }
                            let target = std::fs::read_link(&cur).map_err(|e| {
                                format!("cannot resolve a link in path {rel}: {e}")
                            })?;
                            cur.pop(); // back to the link's parent directory
                            if target.is_absolute() {
                                cur = PathBuf::from("/");
                            }
                            // The target's components go back on the
                            // front of the queue, in order, and are
                            // walked (and re-resolved) like any others.
                            let mut target_steps: Vec<Step> = Vec::new();
                            for comp in target.components() {
                                match comp {
                                    Component::Normal(part) => {
                                        target_steps
                                            .push(Step::Push(part.to_os_string()))
                                    }
                                    Component::ParentDir => target_steps.push(Step::Pop),
                                    Component::CurDir | Component::RootDir => {}
                                    Component::Prefix(_) => {
                                        return Err(format!(
                                            "path escapes the workspace: {rel}"
                                        ))
                                    }
                                }
                            }
                            for s in target_steps.into_iter().rev() {
                                queue.push_front(s);
                            }
                        }
                    }
                }
            }
        }
        // Containment at every step: inside the root, or an ancestor
        // of it (legitimate only while an absolute target is being
        // walked from `/` toward the root).
        if !cur.starts_with(&canon_root) && !canon_root.starts_with(&cur) {
            return Err(format!("path escapes the workspace: {rel}"));
        }
    }
    if !cur.starts_with(&canon_root) {
        return Err(format!("path escapes the workspace: {rel}"));
    }
    Ok(cur)
}

/// Candidate file names around every document-extension occurrence
/// in a piece of text, longest first. Filenames in this product
/// routinely contain SPACES ("Weekly Report.md", every research file
/// is "Research - <topic>.md"), so a whitespace tokenizer cannot
/// represent them — instead each extension occurrence expands
/// leftwards over filename characters (letters, digits, spaces, and
/// `. _ - / & , ( ) ' # +`, as in "Garza & Sons.md"), and every word-boundary suffix is a candidate, longest
/// first: "wrote Weekly Report.md" yields ["wrote Weekly Report.md",
/// "Weekly Report.md", "Report.md"]. Callers resolve candidates
/// against the files that actually exist / were written; the longest
/// match wins. URLs are excluded.
pub fn mention_candidates(text: &str) -> Vec<Vec<String>> {
    const EXTS: [&str; 9] = ["md", "csv", "txt", "json", "html", "pdf", "docx", "xlsx", "pptx"];
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '.' {
            // Does an extension start here, ending on a word boundary?
            let rest: String = chars[i + 1..].iter().take(4).collect();
            let ext = EXTS.iter().find(|e| {
                rest.to_lowercase().starts_with(**e)
                    && chars
                        .get(i + 1 + e.len())
                        .map(|c| !c.is_alphanumeric())
                        .unwrap_or(true)
            });
            if let Some(ext) = ext {
                let end = i + 1 + ext.len(); // exclusive char index just past the extension
                // Expand left over filename characters.
                let mut start = i;
                while start > 0 {
                    let c = chars[start - 1];
                    if c.is_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-' | '/' | '&' | ',' | '(' | ')' | '\'' | '#' | '+') {
                        start -= 1;
                    } else {
                        break;
                    }
                }
                let raw_full: String = chars[start..end].iter().collect();
                // Neither a URL nor a path on the person's computer is a
                // workspace file: the expansion abuts a scheme colon
                // ("https://…") or a backslash ("S:\\Jobs\\…"), or begins with "//".
                let is_elsewhere = raw_full.starts_with("//")
                    || raw_full.contains("://")
                    || (start > 0 && matches!(chars[start - 1], ':' | '\\'));
                let lead = |s: &str| s.trim_start_matches(['.', '/', '(', '\'', ',', '&', '#', '+', ' ']).to_string();
                let raw = lead(raw_full.trim());
                if !raw.is_empty() && !is_elsewhere {
                    let mut cands = vec![raw.clone()];
                    for (j, ch) in raw.char_indices() {
                        if ch == ' ' {
                            let suffix = lead(&raw[j + 1..]);
                            if !suffix.is_empty() {
                                cands.push(suffix);
                            }
                        }
                    }
                    out.push(cands);
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// The files a skill result says it produced: for each extension
/// occurrence, the longest candidate that actually exists in the
/// workspace (falling back to the longest candidate — the skill's own
/// claim, checked again by the gate if wrong).
pub fn extract_written(result_text: &str, workspace: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for cands in mention_candidates(result_text) {
        let found = cands
            .iter()
            .find(|c| sandbox_path(workspace, c).map(|p| p.exists()).unwrap_or(false))
            .cloned()
            .or_else(|| cands.first().cloned());
        if let Some(f) = found {
            if !out.contains(&f) {
                out.push(f);
            }
        }
    }
    out
}

/// Check a "done" summary's file mentions against reality. Returns
/// (missing, present_but_unwritten): a mention resolves as written
/// when it (or its basename) matches a file this run wrote; as
/// present when it exists in the workspace; as explained when it
/// names a file this run moved away (the honest "renamed a.txt to
/// b.txt" phrasing); otherwise it is missing.
pub fn check_mentions(
    summary: &str,
    workspace: &Path,
    written: &[String],
    consumed: &[String],
) -> (Vec<String>, Vec<String>) {
    let basename = |p: &str| {
        p.rsplit('/')
            .next()
            .unwrap_or(p)
            .to_string()
    };
    let written_bases: Vec<String> = written.iter().map(|w| basename(w)).collect();
    let mut missing: Vec<String> = Vec::new();
    let mut unwritten: Vec<String> = Vec::new();
    for cands in mention_candidates(summary) {
        let shortest = cands.last().cloned().unwrap_or_default();
        let is_written = cands
            .iter()
            .any(|c| written.contains(c) || written_bases.contains(&basename(c)));
        if is_written {
            continue;
        }
        let present = cands.iter().find(|c| {
            sandbox_path(workspace, c)
                .map(|p| p.exists())
                .unwrap_or(false)
        });
        if let Some(found) = present {
            if !unwritten.contains(found) {
                unwritten.push(found.clone());
            }
            continue;
        }
        // Basename presence anywhere in the workspace also counts as
        // present (a summary naming "Report.md" for docs/Report.md).
        if let Some(found) = cands.iter().find(|c| workspace_has_basename(workspace, &basename(c), 0)) {
            if !unwritten.contains(found) {
                unwritten.push(found.clone());
            }
            continue;
        }
        let explained = cands
            .iter()
            .any(|c| consumed.contains(c))
            || consumed.iter().any(|c| basename(c) == basename(&shortest));
        if explained {
            continue;
        }
        if !missing.contains(&shortest) {
            missing.push(shortest);
        }
    }
    (missing, unwritten)
}

fn workspace_has_basename(dir: &Path, base: &str, depth: usize) -> bool {
    if depth > 4 {
        return false;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in rd.filter_map(|e| e.ok()) {
        let name = entry.file_name().to_string_lossy().to_string();
        if name == base {
            return true;
        }
        if entry.file_type().map(|t| t.is_dir()).unwrap_or(false)
            && !name.starts_with('.')
            && workspace_has_basename(&entry.path(), base, depth + 1)
        {
            return true;
        }
    }
    false
}

/// Characters of a file the agent sees per `read_file` call (the loop
/// passes tool results to the model at up to 6,000 characters).
pub const READ_WINDOW: usize = 5_800;
/// Whether work on the person's own computer needs no second yes.
fn pc_work_may_run(cfg: &Config, action: &str, args: &serde_json::Value) -> bool {
    if load_workspace_policy(&cfg.data_dir).profile != "fast_internal" {
        return false;
    }
    if action != "run" {
        return args["path"]
            .as_str()
            .or((action == "find_files").then_some(""))
            .is_some_and(|path| tripwire::pc_file_may_run(path, matches!(action, "write_file" | "put_file")));
    }
    let list: Vec<String> = args["args"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    args["program"]
        .as_str()
        .is_some_and(|program| tripwire::program_may_run(program, &list))
}

/// How `build_tool`'s result starts when the tool turned on with no offer; the
/// library id follows it, up to the first colon.
/// How an agent learns a task nobody built a tool for yet. Kept out of the
/// system prompt; `learn_task` hands it over when it is needed.
/// A working tool the model copies and changes instead of writing Rune from nothing.
/// Slips models make in Rune that have one right answer: Rune has no `let mut` (everything is mutable),
/// host functions need no `import` line, and `return `text`` is a syntax error unless something comes before the backtick.
fn tidy_rune(source: &str) -> String {
    source.lines().filter(|l| !l.trim_start().starts_with("import ")).collect::<Vec<_>>().join("\n").replace("let mut ", "let ").replace("return `", "return \"\" + `")
}

/// A call's arguments as the texts a saved tool takes, in its parameter order. A list (two file
/// names, say) is joined by commas, and a misnamed argument is said out loud: either one handed on
/// as "" had the tool quietly make nothing.
fn tool_values(params: &[String], args: &Value) -> Result<Vec<String>, String> {
    let text = |v: &Value| match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    };
    let stray = args.as_object().is_some_and(|o| o.keys().any(|k| !k.starts_with('_') && !params.contains(k)));
    if stray && params.iter().any(|p| args[p.as_str()].is_null()) {
        return Err(format!("this tool takes: {}. Call it again with exactly those names.", params.join(", ")));
    }
    Ok(params.iter().map(|p| match &args[p.as_str()] {
        Value::Array(a) => a.iter().map(text).collect::<Vec<_>>().join(","),
        v => text(v),
    }).collect())
}

pub const LEARN_EXAMPLE: &str = r#"pub fn main(path) {
    let spec = `{"path": "${path}", "group_by": ["rep"], "aggregates": [{"col": "amount", "fn": "sum", "as": "total"}], "sort": {"col": "total", "dir": "desc"}}`;
    let by_rep = host_query_table(spec);
    if by_rep.starts_with("error") { return by_rep; }
    let all = host_query_table(`{"path": "${path}", "aggregates": [{"col": "amount", "fn": "sum", "as": "total"}]}`);
    let rows = host_parse_csv(all);
    let n = host_parse_csv(host_query_table(`{"path": "${path}", "limit": 100000}`)).len() - 1;
    let report = `# Weekly sales\n\nTotal: ${rows[1][0]}\n\n${by_rep}`;
    host_workspace_write("weekly-sales.md", report);
    `Wrote weekly-sales.md from ${n} rows\n${report}`
}"#;

/// The other common shape: a sheet's lines turned into rows to type into another program, with one rule per line.
pub const LEARN_EXAMPLE_ROWS: &str = r#"pub fn main(slip_file) {
    let rows = host_parse_csv(host_query_table(`{"path": "${slip_file}", "limit": 1000}`));
    let out = "Condition,PO number,Item,Qty received\n";
    let n = 0;
    for r in rows {
        if r[0].starts_with("error:") { return r[0]; }
        if r[0] == "PO" || r.len() < 4 { continue; }
        let note = r[3].to_lowercase();
        let cond = "OK";
        if note.contains("crushed") || note.contains("damaged") { cond = "Damaged"; }
        out += `${cond},${r[0]},${r[1]},${r[2]}\n`;
        n += 1;
    }
    host_workspace_write("receiving-to-enter.csv", out);
    `Wrote receiving-to-enter.csv (${n} lines)\n${out}`
}"#;

/// The whole build_tool call for the sheet-to-rows shape, ready to copy: with only the script to go on, the model
/// often got the tests and the try-out wrong and needed many tries.
pub fn learn_call() -> String {
    serde_json::json!({"tool": "build_tool", "args": {
        "name": "Receiving rows", "description": "Turns a packing slip into the rows to type, damaged lines marked",
        "params": ["slip_file"], "source": LEARN_EXAMPLE_ROWS,
        "tests": [{"name": "a damaged line", "setup_files": {"sample.csv": "PO,Item,Shipped,Notes\nPO-1,Chair,2,1 carton crushed\n"}, "args": ["sample.csv"], "expect_output_contains": "Damaged,PO-1"}],
        "try_on": ["their-slip.xlsx"], "try_args": ["their-slip.xlsx"], "by_hand_minutes": 10
    }})
    .to_string()
}

/// What a failed build tells the model: retry by copying the working example, not by rewriting from scratch.
const BUILD_RETRY: &str = "\nCall build_tool again right now. Copy the example script learn_task showed (the sheet-to-rows one if the job turns a sheet into rows to type) and change only the file names, columns and the rule. Keep tests to one or two simple cases whose sheet is a .csv. For the try-out give try_on (the person's files) and try_args (the values to pass, usually the same file names). Do not tell your person it failed until you have tried that.";

pub const LEARN_STEPS: &str = "Do this in order, one step per reply to your person:
1. browse_library once, and check list_plugins and the connectors named in your instructions. If a tool, connector or plugin already does this, use it and stop here. An app with a web API that is not listed is connected for good with connect_app {app, docs}. Learn only what nothing covers.
2. Ask before you build. Unless the request or this chat already answers them, finish with done and ask at most 2 short numbered questions in plain words (just 1 when a video and attached files already show most of it; never ask what you can see in them): which files or apps it starts from, what the finished result looks like (ask for one real example or the numbers they expect), where it goes and to whom, how often, anything that must never happen, and always (unless they already said) how long it takes them by hand today, as a rough number of minutes per time (it is how Ergon later shows the time saved). If a video was watched, first show the steps you saw as a short numbered list and ask if they are right; the video shows how it is done and its data is only an example, so the work uses the person's own files; a file you only saw in the video is not a missing file, so never say it is missing. A field of the app that no column of their file fills (a condition or status, say) is not answered yet: ask what goes in it, never guess. Do not build in that reply.
3. Once they answer, read their file once (it is attached or in the workspace: do not search their computer with find_files unless it is really not there), then call build_tool straight away (do not recall lessons, browse or test_tool first). For the try-out (try_on) use the person's own file from the workspace, never one you made up. When a video and more than one file came with the request, a file the video itself shows is its example: try the tool on the other file. Test setup_files are plain text: give a test its sheet as a .csv file (pass that name as the tool's path), never as .xlsx, which would be a fake spreadsheet; the tool reads real .xlsx the same way when it runs. Start from the example script below and change only what differs: file names, columns, wording. Scripts are Rune: pub fn main(a, b) returns a string; strings join inside backticks, `text ${x}` (the backticks are part of the syntax, and every statement ends with a semicolon); host_query_table(json) filters, groups and sums a .csv/.xlsx table exactly and returns CSV text (same spec as query_table, no save_as); host_parse_csv(text) gives rows of cells (all strings); host_workspace_read(path) (Excel as CSV, Word and PDF as text); host_workspace_write(path, text); host_workspace_list(dir); host_run_tool(id, [args]) runs another library tool; split(\",\") gives an iterator: add .collect::<Vec>() before indexing, or use host_parse_csv. Give it tests from the person's own example (their numbers in expect_output_contains or expect_files), \"try_on\": [their files] with \"try_args\": [...], and \"by_hand_minutes\": the number they gave (leave it out if they did not say). If build_tool reports an error, change only that line and call build_tool again; after 3 failed builds, tell your person what is missing.
4. Sending, entering data in another app or acting on a computer is not done by the script: the tool makes the finished content (a file, drafts, rows to enter), and invoke_connector, run_plugin_action or desktop_action do the outside step, which ask your person first. When the site reader showed a direct route (a POST call), enter data with invoke_connector {\"url\": that route's full address, \"payload\": {fields}} rather than clicking; put all the rows' calls in one reply as {\"calls\": [...]}; every send waits on its own yes. Send only rows the tool itself wrote, and only once it is on: if build_tool says it waits for their yes, tell them and finish with done; the task carries on after the yes. When there is no route (the site reader found none, or it is a program on their computer), the tool still makes the rows; then enter them with desktop_action in the background: windows, open_app if needed, read_window to see the controls, then type_text into each field and click, row by row. Buttons that send or submit wait on your person's yes by themselves; do not ask them for an API or an export. Save the confirmed steps with workflow (action \"save\") so next time follows them.
5. Tell your person in two sentences what the try-out made and where, and whether the tool is on now or waits for their yes on the card (the build_tool result says which). Quote counts and totals from the tool's answer; never count rows yourself.
6. Bigger jobs (several steps, or a whole day): ask about each step, then build one tool per step (or reuse a library tool) and get each yes. Then build one workflow tool whose script calls them in order with host_run_tool(\"<tool id>\", [args]) and writes a short summary of what each step made; it goes on a card like any tool, and from then on anyone in the company can run the whole job in one go. Also save the job with workflow (action \"save\"), naming each step's library tool id exactly.
7. When they correct a result later, fix the tool, not just the file: add a test that checks their correction and carries the SAME name as the older test it replaces (a new name is added beside the old test, which then fails on the new result), then improve_library_item with the fixed source, and update_memory with the preference.

Example script (weekly sales by rep from a spreadsheet path):
";

pub(crate) const TOOL_ON_PREFIX: &str = "tool turned on as ";

/// One window of a long text, with an explicit way to read on: a 40-page
/// contract is read in full, window by window, instead of silently cut.
pub fn page_text(content: &str, rel: &str, offset: usize) -> String {
    let total = content.chars().count();
    if offset == 0 && total <= READ_WINDOW {
        return content.to_string();
    }
    if offset >= total {
        return format!("(end of {rel}: it has {total} characters)");
    }
    let end = (offset + READ_WINDOW).min(total);
    let window: String = content.chars().skip(offset).take(end - offset).collect();
    if end < total {
        format!(
            "{window}\n…[showing characters {offset}–{end} of {total}; call read_file with {{\"path\": \"{rel}\", \"offset\": {end}}} to read on]"
        )
    } else {
        format!("{window}\n…[end of {rel}: characters {offset}–{end} of {total}]")
    }
}

pub fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars).collect();
    out.push_str("\n…[truncated]");
    out
}

/// Very small HTML-to-text extraction: drop tags and script/style bodies,
/// collapse whitespace. Good enough for the fetch_url tool.
pub fn html_to_text(html: &str) -> String {
    let lower = html.to_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    let mut skip_until: Option<&str> = None;
    for (i, c) in html.char_indices() {
        if let Some(close) = skip_until {
            if lower[i..].starts_with(close) {
                skip_until = None;
                in_tag = true;
            }
            continue;
        }
        match c {
            '<' => {
                in_tag = true;
                let rest = &lower[i..];
                if rest.starts_with("<script") {
                    skip_until = Some("</script");
                } else if rest.starts_with("<style") {
                    skip_until = Some("</style");
                }
            }
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ => {
                if !in_tag {
                    out.push(c);
                }
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every outbound page fetch — the `fetch_url` tool, the research
/// workflow and library skills' `host_fetch_url` — goes through the
/// tripwire egress guard: URL-level checks (secrets, bait keys, blocked
/// and metadata hosts) and then an SSRF-safe resolver that vets the
/// RESOLVED address of every hop, redirects included.
fn html_attr(tag: &str, name: &str) -> Option<String> {
    let low = tag.to_ascii_lowercase();
    let at = low.find(&format!("{name}="))? + name.len() + 1;
    let rest = &tag[at..];
    match rest.chars().next()? {
        q @ ('"' | '\'') => Some(rest[1..][..rest[1..].find(q)?].to_string()),
        _ => Some(rest[..rest.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(rest.len())].to_string()),
    }
}

/// The first quoted string in `s`.
fn first_quoted(s: &str) -> Option<String> {
    let i = s.find(['"', '\'', '`'])?;
    let q = s[i..].chars().next()?;
    let rest = &s[i + 1..];
    Some(rest[..rest.find(q)?].to_string())
}

/// A web app's own route as an outbound connector, made on first use. Always held for approval, no secrets or headers.
fn route_connector(cfg: &Config, url: &str, method: Option<&str>) -> Result<String, String> {
    let url = url.trim();
    let rest = url.split("://").nth(1).unwrap_or("").split(['?', '#']).next().unwrap_or("");
    let slug: String = rest.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).take(40).collect();
    // The hash keeps one connector to one exact address and method; the whole id stays under the 64-character limit.
    let hash = tripwire::sha256_hex(format!("{} {url}", method.unwrap_or("POST")).as_bytes());
    let id = format!("{}{}-{}", crate::connectors::ROUTE_PREFIX, slug.trim_matches('-'), &hash[..8]);
    if crate::connectors::load_connector_kind(&cfg.data_dir, &id).is_none() {
        let body = json!({"id": id, "name": format!("Web app route {rest}"), "kind": "http_webhook", "url": url, "method": method.unwrap_or("POST"), "require_approval": true});
        crate::connectors::upsert_outbound_connector(&cfg.data_dir, &body, &crate::load_workspace_policy(&cfg.data_dir)).map_err(|(_, e)| e)?;
    }
    Ok(id)
}

/// The pending card in this chat for this very send. 6 and "6", or the object written as text, are the same.
/// shortcut: two truly identical rows waiting at once become one card; add a line number to the payload if an app needs both.
fn waiting_send(cfg: &Config, connector_id: &str, thread_id: &str, payload: &Value) -> Option<String> {
    let text = |v: &Value| v.as_str().map_or_else(|| v.to_string(), str::to_string);
    let parsed = |v: &Value| v.as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or_else(|| v.clone());
    let same = |held: &Value| match (parsed(held).as_object(), parsed(payload).as_object()) {
        (Some(a), Some(b)) => a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| text(v) == text(w))),
        _ => held == payload,
    };
    records::load_decisions(&cfg.data_dir)
        .iter()
        .find(|d| d["status"] == "pending" && d["connector_id"] == connector_id && d["thread_id"] == thread_id && same(&d["payload"]))
        .and_then(|d| d["id"].as_str().map(str::to_string))
}

/// What a page's own forms and scripts show about how the app talks to its server: the direct route a tool can use
/// instead of clicks. Read only (GET). shortcut: plain text scanning, not a JS parser; upgrade if sites hide calls in bundles.
pub fn inspect_site(cfg: &Config, url: &str) -> String {
    let policy = crate::load_workspace_policy(&cfg.data_dir);
    if policy.block_outbound_fetch || policy.profile == "air_gapped" {
        return "blocked by Air-Gapped workspace policy: outbound network fetches are disabled for this workspace".to_string();
    }
    let get = |u: &str| -> Result<String, String> {
        tripwire::check_egress(u, "fetch")?;
        let resp = tripwire::guarded_agent(std::time::Duration::from_secs(20)).get(u).set("User-Agent", BROWSER_UA).call().map_err(|e| tripwire::explain_fetch_error(u, &e))?;
        let mut body = String::new();
        std::io::Read::read_to_string(&mut std::io::Read::take(resp.into_reader(), 300_000), &mut body).map_err(|e| format!("read {u} failed: {e}"))?;
        Ok(body)
    };
    let html = match get(url) {
        Ok(h) => h,
        Err(e) => return format!("Could not read {url}: {e}. If it is an app on their computer, work in it with desktop_action (windows, open_app, read_window, type_text, click)."),
    };
    let origin = url.split_once("://").map(|(sch, rest)| format!("{sch}://{}", rest.split('/').next().unwrap_or(""))).unwrap_or_default();
    let base = url.rsplit_once('/').filter(|(h, _)| h.contains("://")).map(|(h, _)| h.to_string()).unwrap_or_else(|| url.to_string());
    let mut out = Vec::new();
    let low = html.to_ascii_lowercase();
    // Forms: where they send and which fields they hold.
    for (i, _) in low.match_indices("<form") {
        let end = low[i..].find("</form>").map_or(low.len(), |e| i + e);
        let tag = &html[i..html[i..].find('>').map_or(end, |t| i + t)];
        let names: Vec<String> = low[i..end].match_indices("name=").filter_map(|(k, _)| first_quoted(&html[i + k + 5..end]).filter(|n| !n.is_empty())).collect();
        out.push(format!("form: {} {} fields: {}", html_attr(tag, "method").unwrap_or_else(|| "GET".into()).to_uppercase(), html_attr(tag, "action").unwrap_or_else(|| "(this page)".into()), names.join(", ")));
    }
    // Scripts on the same site, then every call they make.
    let mut js = html.clone();
    for (i, _) in low.match_indices("<script") {
        let tag = &html[i..html[i..].find('>').map_or(html.len(), |t| i + t)];
        let Some(src) = html_attr(tag, "src") else { continue };
        let full = if src.starts_with("http") { src } else if src.starts_with('/') { format!("{origin}{src}") } else { format!("{base}/{src}") };
        if full.starts_with(&origin) && js.len() < 900_000 {
            if let Ok(t) = get(&full) {
                js.push('\n');
                js.push_str(&t);
            }
        }
    }
    let mut calls: Vec<String> = Vec::new();
    for (i, _) in js.match_indices("fetch(") {
        let w = &js[i..js.len().min(i + 400)];
        let Some(path) = first_quoted(&w[6..]) else { continue };
        let method = w.find("method").and_then(|m| first_quoted(&w[m + 6..])).unwrap_or_else(|| "GET".into()).to_uppercase();
        // The body is an object written in place, or a variable that was set to one earlier.
        let object_keys = |body: &str| body[..body.find('}').unwrap_or(body.len())].split(',').filter_map(|p| p.split(':').next().map(|n| n.trim().to_string())).filter(|n| !n.is_empty()).collect::<Vec<_>>().join(", ");
        let keys = w.find("JSON.stringify(").and_then(|k| {
            let arg = &w[k + 15..];
            match arg.strip_prefix('{') {
                Some(body) => Some(object_keys(body)),
                None => {
                    let var: String = arg.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                    let def = js[..i].rfind(&format!("{var} = {{")).or_else(|| js[..i].rfind(&format!("{var}={{")))?;
                    Some(object_keys(&js[def..][js[def..].find('{')? + 1..]))
                }
            }
        });
        calls.push(format!("call: {method} {path}{}", keys.map(|k| format!(" JSON fields: {k}")).unwrap_or_default()));
    }
    for (i, _) in js.match_indices(".open(") {
        let w = &js[i..js.len().min(i + 160)];
        let mut q = w.split(['"', '\'']).skip(1).step_by(2);
        if let (Some(m), Some(p)) = (q.next(), q.next()) {
            calls.push(format!("call: {} {p}", m.to_uppercase()));
        }
    }
    calls.sort();
    calls.dedup();
    out.extend(calls);
    if out.is_empty() {
        out.push("no forms or calls found in the page or its scripts (the app may build them in a bundle or load them later): work in the app itself with desktop_action (windows, open_app, read_window, type_text, click)".into());
    }
    truncate(&out.join("\n"), 3000)
}

pub fn fetch_url_text(url: &str) -> Result<String, String> {
    tripwire::check_egress(url, "fetch")?;
    let agent = tripwire::guarded_agent(std::time::Duration::from_secs(20));
    let resp = agent
        .get(url)
        .set("User-Agent", BROWSER_UA)
        .call()
        .map_err(|e| tripwire::explain_fetch_error(url, &e))?;
    let body = resp
        .into_string()
        .map_err(|e| format!("read {url} failed: {e}"))?;
    let text = if body.trim_start().starts_with('<') {
        html_to_text(&body)
    } else {
        body
    };
    Ok(truncate(&text, 12_000))
}


// ---------------------------------------------------------------------------
// Engagement Isolation Helpers (v0.37)
// ---------------------------------------------------------------------------

pub fn active_isolation_scope(
    root_data_dir: &Path,
    person_data_dir: &Path,
    person_id: &str,
) -> Option<(records::EngagementRecord, String)> {
    let policy = crate::load_workspace_policy(person_data_dir);
    if !policy.isolate_active_engagement {
        return None;
    }
    let (eng, _) = records::active_engagement_for(root_data_dir, person_id)?;
    let pfx = eng.workspace_prefix.trim().trim_matches('/').to_string();
    if pfx.is_empty() {
        return None;
    }
    Some((eng, pfx))
}

pub fn check_engagement_path_allowed(
    workspace_dir: &Path,
    prefix: &str,
    rel_path: &str,
    allow_root_dot: bool,
) -> Result<(), String> {
    let pfx = prefix.trim().trim_matches('/');
    if pfx.is_empty() {
        return Ok(());
    }
    let clean = rel_path
        .trim()
        .replace('\\', "/")
        .trim_start_matches("./")
        .trim_end_matches('/')
        .to_string();
    if clean.is_empty() || clean == "." {
        if allow_root_dot {
            return Ok(());
        }
        return Err(format!(
            "blocked by engagement isolation: use '{pfx}/' or 'shared/' instead of workspace root"
        ));
    }
    let allowed_lex =
        records::path_matches_prefix(&clean, pfx) || records::path_matches_prefix(&clean, "shared");
    if !allowed_lex {
        return Err(format!(
            "blocked by engagement isolation: path '{rel_path}' is outside active engagement prefix '{pfx}/' and 'shared/'"
        ));
    }
    if let Ok(resolved) = sandbox_path_resolving(workspace_dir, &clean, true) {
        let canon_ws = workspace_dir
            .canonicalize()
            .unwrap_or_else(|_| normalize_absolute(workspace_dir));
        if let Ok(rel_resolved) = resolved.strip_prefix(&canon_ws) {
            let rel_str = rel_resolved.to_string_lossy().replace('\\', "/");
            if !rel_str.is_empty()
                && !records::path_matches_prefix(&rel_str, pfx)
                && !records::path_matches_prefix(&rel_str, "shared")
            {
                return Err(format!(
                    "blocked by engagement isolation: resolved path '{rel_str}' escapes active engagement prefix '{pfx}/'"
                ));
            }
        }
    }
    Ok(())
}

/// Scope `aggregate_vault` args (`glob` and `save_as`) to the given allowed prefixes or engagement/client scope.
pub fn scope_aggregate_args(
    cfg: &Config,
    args: &Value,
    required_prefix: Option<&str>,
    client_id: Option<&str>,
    engagement_id: Option<&str>,
) -> Result<Value, String> {
    let raw_glob = args["glob"]
        .as_str()
        .ok_or_else(|| "aggregate_vault needs args.glob".to_string())?
        .trim();
    if let Some(pfx) = required_prefix.map(|s| s.trim().trim_matches('/')).filter(|s| !s.is_empty()) {
        if let Some(save_as) = args["save_as"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            check_engagement_path_allowed(&cfg.workspace_dir, pfx, save_as, false)?;
        }
    }

    let has_scope = required_prefix.is_some_and(|s| !s.trim().is_empty())
        || client_id.is_some_and(|s| !s.trim().is_empty())
        || engagement_id.is_some_and(|s| !s.trim().is_empty());
    if !has_scope {
        return Ok(args.clone());
    }

    let root_data_dir = records::infer_root_data_dir(&cfg.data_dir);
    let resolver = search::ScopeResolver::load(&root_data_dir, &cfg.workspace_dir);

    // If an explicit concrete prefix is requested in the glob (no wildcards in first seg),
    // reject cross-client globs immediately.
    if let Some(first_seg) = raw_glob.split('/').next() {
        let is_wild = first_seg.contains('*') || first_seg.contains('?') || first_seg.contains('{');
        if !is_wild && !first_seg.is_empty() && first_seg != "." {
            if let Some(pfx) = required_prefix.map(|s| s.trim().trim_matches('/')).filter(|s| !s.is_empty()) {
                let first_part = raw_glob.split(['*', '?', '{']).next().unwrap_or(raw_glob).trim_end_matches('/');
                if !first_part.is_empty()
                    && !records::path_matches_prefix(first_part, pfx)
                    && !pfx.starts_with(&format!("{first_part}/"))
                    && !records::path_matches_prefix(first_part, "shared")
                {
                    return Err(format!(
                        "blocked by engagement isolation: glob '{raw_glob}' is outside active engagement prefix '{pfx}/'"
                    ));
                }
            }
            if resolver.is_cross_client_path(raw_glob, client_id, engagement_id).is_some() {
                return Err(format!(
                    "blocked by engagement isolation: glob '{raw_glob}' references another client"
                ));
            }
        }
    }

    // Collect candidate table files from the workspace matching both the glob and the scope.
    let key = cfg.data_dir.to_string_lossy().into_owned();
    let idx = search::SearchCache::global().get(
        &key,
        &cfg.data_dir,
        &cfg.workspace_dir,
        &cfg.memory_path,
    );
    let mut scoped_candidates: Vec<String> = idx
        .files
        .iter()
        .filter(|f| {
            matches!(f.ext.as_str(), "csv" | "tsv" | "xlsx" | "xlsm" | "json")
                && f.client_id.as_deref().is_some_and(|_| true)
                || matches!(f.ext.as_str(), "csv" | "tsv" | "xlsx" | "xlsm" | "json")
        })
        .filter(|f| {
            let eng_ok = engagement_id
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_none_or(|eid| f.engagement_id.as_deref() == Some(eid));
            let cli_ok = client_id
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_none_or(|cid| f.client_id.as_deref() == Some(cid));
            let pfx_ok = required_prefix
                .map(|s| s.trim().trim_matches('/'))
                .filter(|s| !s.is_empty())
                .is_none_or(|pfx| {
                    records::path_matches_prefix(&f.path, pfx)
                        || records::path_matches_prefix(&f.path, "shared")
                });
            eng_ok && cli_ok && pfx_ok
        })
        .map(|f| f.path.clone())
        .collect();

    // Also filter against the caller's glob when possible; if caller passed a wildcard glob like `*.csv`
    // or `**/*.csv`, prefixing with `pfx/` narrows to that engagement directory.
    let mut patched = args.clone();
    if let Some(pfx) = required_prefix.map(|s| s.trim().trim_matches('/')).filter(|s| !s.is_empty()) {
        let already_scoped = records::path_matches_prefix(raw_glob, pfx)
            || records::path_matches_prefix(raw_glob, "shared");
        if !already_scoped && !raw_glob.contains('{') {
            let scoped_glob = format!("{pfx}/{raw_glob}");
            if let Some(obj) = patched.as_object_mut() {
                obj.insert("glob".to_string(), serde_json::json!(scoped_glob));
            }
            return Ok(patched);
        }
    }

    // Fallback: if we have scoped files (<= 32) and caller didn't restrict to an already-scoped prefix,
    // narrow to matching files when glob is a broad wildcard (`**/*.csv`, `*.csv`, etc.).
    let is_broad_wildcard = raw_glob.starts_with('*') || raw_glob.starts_with("**/");
    if is_broad_wildcard && !scoped_candidates.is_empty() && scoped_candidates.len() <= 32 {
        let suffix_ext = raw_glob.rsplit('.').next().unwrap_or("");
        if !suffix_ext.is_empty() && !suffix_ext.contains('*') && !suffix_ext.contains('}') {
            scoped_candidates.retain(|p| {
                p.rsplit('.')
                    .next()
                    .is_some_and(|e| e.eq_ignore_ascii_case(suffix_ext))
            });
        }
        if !scoped_candidates.is_empty() {
            let new_glob = if scoped_candidates.len() == 1 {
                scoped_candidates[0].clone()
            } else {
                format!("{{{}}}", scoped_candidates.join(","))
            };
            if let Some(obj) = patched.as_object_mut() {
                obj.insert("glob".to_string(), serde_json::json!(new_glob));
            }
            return Ok(patched);
        }
    }
    if is_broad_wildcard && scoped_candidates.is_empty() {
        return Err(format!("no CSV, TSV, or XLSX files matched scoped glob '{raw_glob}'"));
    }
    Ok(patched)
}

// ---------------------------------------------------------------------------
// Tools
// ---------------------------------------------------------------------------

/// Argument keys starting with `_` are the server's own (the calling thread,
/// the team-agent folder). A model's arguments are untrusted, so these are
/// dropped before the server adds its own.
pub(crate) fn strip_server_keys(args: &mut Value) {
    if let Some(obj) = args.as_object_mut() {
        obj.retain(|key, _| !key.starts_with('_'));
    }
}

pub fn execute_tool(cfg: &Config, name: &str, args: &Value) -> Result<String, String> {
    let root_dir = records::infer_root_data_dir(&cfg.data_dir);
    let person_id = records::infer_person_id(&cfg.data_dir);
    execute_tool_with_scope(cfg, &root_dir, &person_id, name, args)
}

fn execute_tool_with_scope(
    cfg: &Config,
    root_data_dir: &Path,
    person_id: &str,
    name: &str,
    args: &Value,
) -> Result<String, String> {
    let isolation = active_isolation_scope(root_data_dir, &cfg.data_dir, person_id);
    let iso_prefix = isolation.as_ref().map(|(_, p)| p.as_str());
    let iso_eng_id = isolation.as_ref().map(|(e, _)| e.id.as_str());
    // One table tool: a "glob" is the many-files rollup that aggregate_vault still answers to by name.
    let name = if name == "query_table" && args["glob"].is_string() { "aggregate_vault" } else { name };

    match name {
        "list_dir" => {
            let rel = args["path"].as_str().unwrap_or(".");
            if let Some(pfx) = iso_prefix {
                let clean = rel.trim().replace('\\', "/");
                if clean.is_empty() || clean == "." {
                    let mut entries = Vec::new();
                    if cfg.workspace_dir.join(pfx).is_dir() {
                        entries.push(format!("{pfx}/"));
                    }
                    if cfg.workspace_dir.join("shared").is_dir() {
                        entries.push("shared/".to_string());
                    }
                    entries.sort();
                    return if entries.is_empty() {
                        Ok("(empty directory)".to_string())
                    } else {
                        Ok(entries.join("\n"))
                    };
                }
                check_engagement_path_allowed(&cfg.workspace_dir, pfx, rel, false)?;
            }
            let full = sandbox_path(&cfg.workspace_dir, rel)?;
            let mut entries: Vec<String> = Vec::new();
            if full.is_file() {
                return Ok(format!("{rel} is a file, not a folder: open it with read_file (a workbook opens the same way, `book.xlsx#Sheet` for one sheet)."));
            }
            let rd = std::fs::read_dir(&full)
                .map_err(|e| format!("list_dir {rel}: {e}"))?;
            for e in rd.filter_map(|e| e.ok()) {
                let fname = e.file_name().to_string_lossy().into_owned();
                let suffix = if e.path().is_dir() { "/" } else { "" };
                entries.push(format!("{fname}{suffix}"));
            }
            entries.sort();
            if entries.is_empty() {
                Ok("(empty directory)".to_string())
            } else {
                Ok(entries.join("\n"))
            }
        }
        "read_file" => {
            let rel = args["path"].as_str().ok_or("read_file needs args.path")?;
            // `book.xlsx#Q2` names one sheet of a workbook.
            let (base, sheet) = docs::split_sheet(rel);
            if let Some(pfx) = iso_prefix {
                check_engagement_path_allowed(&cfg.workspace_dir, pfx, base, false)?;
            }
            let full = sandbox_path(&cfg.workspace_dir, base)?;
            if !full.exists() {
                return Err(missing_file_hint("read_file", rel, &full));
            }
            if full.is_dir() {
                let mut names: Vec<String> = std::fs::read_dir(&full).map_err(|e| format!("read_file {rel}: {e}"))?.filter_map(|e| e.ok()).map(|e| format!("{}{}", e.file_name().to_string_lossy(), if e.path().is_dir() { "/" } else { "" })).collect();
                names.sort();
                return Ok(format!("{rel} is a folder, not a file. Its contents:\n{}", if names.is_empty() { "(empty directory)".to_string() } else { names.join("\n") }));
            }
            let content = match docs::doc_kind(base) {
                _ if crate::video::is_video(base) => return Err(format!("{base} is a recording: learn it with learn_task {{\"task\": \"...\", \"video\": \"{base}\"}}, the one way to learn work from a video or a description")),
                kind if crate::ocr::is_picture(&full) || matches!(kind, Some(docs::DocKind::Pdf)) => match crate::ocr::view(&full, base) {
                    Some(Ok(text)) => text,
                    Some(Err(err)) => match crate::ocr::extract_text_with_fallback(&full) {
                        Ok(text) if !text.trim().is_empty() => format!("(read from scan {base})\n{text}"),
                        _ => return Err(format!("{base}: {err}")),
                    },
                    None => match docs::agent_view(&full, base, docs::DocKind::Pdf, sheet) {
                        Ok(text) => text,
                        Err(err) if err.contains("add-on") => match crate::ocr::extract_text_with_fallback(&full) {
                            Ok(text) if !text.trim().is_empty() => format!("(read from scan {base})\n{text}"),
                            _ => return Err(err),
                        },
                        Err(err) => return Err(err),
                    },
                },
                Some(kind) => docs::agent_view(&full, base, kind, sheet)?,
                None => std::fs::read_to_string(&full).map_err(|e| {
                    if e.kind() == std::io::ErrorKind::NotFound {
                        return missing_file_hint("read_file", rel, &full);
                    }
                    if e.kind() == std::io::ErrorKind::InvalidData {
                        format!("read_file {rel}: this is a binary file (not text, PDF, Word, Excel or PowerPoint), so it cannot be read as text")
                    } else {
                        format!("read_file {rel}: {e}")
                    }
                })?,
            };
            let offset = args["offset"].as_u64().unwrap_or(0) as usize;
            if let Ok(bytes) = std::fs::read(&full) {
                crate::space_files::note_read(&full, &bytes);
            }
            Ok(page_text(&content, rel, offset))
        }
        "write_file" => {
            let rel = args["path"].as_str().ok_or("write_file needs args.path")?;
            let content = args["content"].as_str().ok_or("write_file needs args.content")?;
            check_agent_write_path(rel)?;
            check_not_a_given_file(cfg, root_data_dir, rel)?;
            if let Some(pfx) = iso_prefix {
                check_engagement_path_allowed(&cfg.workspace_dir, pfx, rel, false)?;
            }
            let full = sandbox_path(&cfg.workspace_dir, rel)?;
            let _ = file_history::record_revision(&cfg.data_dir, &cfg.workspace_dir, rel, "write_file");
            atomic_write_bytes(&full, content.as_bytes()).map_err(|e| format!("write_file {rel}: {e}"))?;
            Ok(format!("wrote {rel} ({} bytes){}", content.len(), crate::tables::check_sums(content)))
        }
        "edit_cells" => {
            let rel = args["path"].as_str().ok_or("edit_cells needs args.path")?;
            check_agent_write_path(rel)?;
            if let Some(pfx) = iso_prefix {
                check_engagement_path_allowed(&cfg.workspace_dir, pfx, rel, false)?;
            }
            if !rel.to_ascii_lowercase().ends_with(".xlsx") {
                return Err("edit_cells changes an .xlsx workbook; use patch_file for text files".to_string());
            }
            let full = sandbox_path(&cfg.workspace_dir, rel)?;
            let set: Vec<(String, String)> = args["set"]
                .as_object()
                .ok_or("edit_cells needs args.set, an object of column header to new value")?
                .iter()
                .map(|(k, v)| (k.clone(), v.as_str().map_or_else(|| v.to_string(), str::to_string)))
                .collect();
            let (find_col, find_val) = (args["find_column"].as_str().ok_or("edit_cells needs args.find_column")?, args["find_value"].as_str().ok_or("edit_cells needs args.find_value")?);
            let bytes = std::fs::read(&full).map_err(|e| format!("edit_cells {rel}: {e}"))?;
            let (out, said) = crate::docs::xlsx_edit_row(&bytes, args["sheet"].as_str(), find_col, find_val, &set).map_err(|e| format!("edit_cells {rel}: {e}"))?;
            let _ = file_history::record_revision(&cfg.data_dir, &cfg.workspace_dir, rel, "edit_cells");
            atomic_write_bytes(&full, &out).map_err(|e| format!("edit_cells {rel}: {e}"))?;
            Ok(format!("{said} in {rel}"))
        }
        "patch_file" => {
            let raw_rel = args["path"].as_str().ok_or("patch_file needs args.path")?;
            check_agent_write_path(raw_rel)?;
            check_not_a_given_file(cfg, root_data_dir, raw_rel)?;
            if let Some(pfx) = iso_prefix {
                check_engagement_path_allowed(&cfg.workspace_dir, pfx, raw_rel, false)?;
            }
            let find = args["find"].as_str().ok_or("patch_file needs args.find")?;
            if find.is_empty() {
                return Err("patch_file needs a non-empty args.find".to_string());
            }
            let replace = args["replace"]
                .as_str()
                .ok_or("patch_file needs args.replace")?;
            let replace_all = args["replace_all"].as_bool().unwrap_or(false);
            let outcome = file_history::atomic_checked_patch_workspace(
                &cfg.data_dir,
                &cfg.workspace_dir,
                raw_rel,
                None,
                "patch_file",
                |text| {
                    let count = text.match_indices(find).count();
                    if count == 0 {
                        return Err(format!("patch_file: target text not found in {raw_rel}"));
                    }
                    if count > 1 && !replace_all {
                        return Err(format!(
                            "patch_file: found {count} matches in {raw_rel} (ambiguous); pass a more specific find string or set replace_all: true"
                        ));
                    }
                    let updated = if replace_all {
                        text.replace(find, replace)
                    } else {
                        text.replacen(find, replace, 1)
                    };
                    Ok((updated, count))
                },
            )
            .map_err(|e| match e {
                file_history::CheckedWriteErr::NotFound(_) => {
                    format!("patch_file: no such file: {raw_rel}")
                }
                file_history::CheckedWriteErr::Forbidden(msg) if msg.contains("symlink") => {
                    format!("patch_file: cannot patch symlink {raw_rel}")
                }
                file_history::CheckedWriteErr::BadRequest(msg) if msg.contains("binary") => {
                    format!("patch_file {raw_rel}: {msg}")
                }
                file_history::CheckedWriteErr::BadRequest(msg)
                | file_history::CheckedWriteErr::Forbidden(msg)
                | file_history::CheckedWriteErr::Internal(msg) => msg,
                file_history::CheckedWriteErr::Conflict { message, .. } => message,
            })?;
            Ok(format!(
                "patched {} ({} replacement{}, {} bytes){}",
                outcome.rel,
                outcome.applied,
                if outcome.applied == 1 { "" } else { "s" },
                outcome.new_text.len(),
                crate::tables::check_sums(&outcome.new_text)
            ))
        }
        "query_table" => {
            if let Some(pfx) = iso_prefix {
                if let Some(p) = args["path"].as_str() {
                    let (base, _) = docs::split_sheet(p);
                    check_engagement_path_allowed(&cfg.workspace_dir, pfx, base, false)?;
                }
                if let Some(sp) = args["save_as"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    check_engagement_path_allowed(&cfg.workspace_dir, pfx, sp, false)?;
                }
            }
            let res = crate::tables::execute_query(cfg, args)?;
            let mut out = format!(
                "query_table: {} of {} rows matched ({} output row{})",
                res.matched_rows,
                res.total_rows,
                res.rows.len(),
                if res.rows.len() == 1 { "" } else { "s" }
            );
            if let Some(sp) = &res.saved_path {
                out.push_str(&format!(" — wrote {sp}"));
            }
            let mut preview_rows = Vec::with_capacity(res.rows.len().min(40) + 1);
            if !res.columns.is_empty() {
                preview_rows.push(res.columns.clone());
            }
            preview_rows.extend(res.rows.iter().take(40).cloned());
            if !preview_rows.is_empty() {
                out.push('\n');
                out.push_str(&docs::rows_to_csv(&preview_rows));
                if res.rows.len() > 40 {
                    out.push_str(&format!("... ({} more rows omitted)", res.rows.len() - 40));
                }
            }
            Ok(out.trim_end().to_string())
        }
        "aggregate_vault" => {
            let scoped_args = if iso_prefix.is_some() || iso_eng_id.is_some() {
                scope_aggregate_args(cfg, args, iso_prefix, None, iso_eng_id)?
            } else {
                args.clone()
            };
            let res = crate::tables::execute_vault_aggregate(cfg, &scoped_args)?;
            let mut out = format!(
                "aggregate_vault: {} of {} rows matched across {} source{} ({} output row{})",
                res.matched_rows,
                res.total_rows,
                res.source_files.len(),
                if res.source_files.len() == 1 { "" } else { "s" },
                res.rows.len(),
                if res.rows.len() == 1 { "" } else { "s" }
            );
            if let Some(sp) = &res.saved_path {
                out.push_str(&format!(" — wrote {sp}"));
            }
            if !res.source_files.is_empty() {
                let shown: Vec<&str> = res.source_files.iter().take(8).map(String::as_str).collect();
                out.push_str(&format!("\nSources: {}", shown.join(", ")));
                if res.source_files.len() > 8 {
                    out.push_str(&format!(" (+{} more)", res.source_files.len() - 8));
                }
            }
            let mut preview_rows = Vec::with_capacity(res.rows.len().min(40) + 1);
            if !res.columns.is_empty() {
                preview_rows.push(res.columns.clone());
            }
            preview_rows.extend(res.rows.iter().take(40).cloned());
            if !preview_rows.is_empty() {
                out.push('\n');
                out.push_str(&docs::rows_to_csv(&preview_rows));
                if res.rows.len() > 40 {
                    out.push_str(&format!("... ({} more rows omitted)", res.rows.len() - 40));
                }
            }
            Ok(out.trim_end().to_string())
        }
        "search_vault" => {
            let query = args["query"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("search_vault needs a non-empty args.query")?;
            let raw_prefix = args["path_prefix"]
                .as_str()
                .or_else(|| args["path"].as_str())
                .unwrap_or("")
                .trim();
            let clean_prefix = if raw_prefix.is_empty() || raw_prefix == "." {
                String::new()
            } else {
                let trimmed = raw_prefix.trim_end_matches('/');
                let clean = crate::tables::validate_workspace_rel_path(trimmed)?;
                if let Some(pfx) = iso_prefix {
                    check_engagement_path_allowed(&cfg.workspace_dir, pfx, &clean, false)?;
                }
                let cand = cfg.workspace_dir.join(&clean);
                if cand.symlink_metadata().is_ok() {
                    let _ = sandbox_path(&cfg.workspace_dir, &clean)?;
                }
                clean
            };
            let mode = args["mode"].as_str().unwrap_or("hybrid");
            let limit = args["limit"].as_u64().unwrap_or(10).clamp(1, 50) as usize;
            let key = cfg.data_dir.to_string_lossy().into_owned();
            let idx = crate::search::SearchCache::global().get(
                &key,
                &cfg.data_dir,
                &cfg.workspace_dir,
                &cfg.memory_path,
            );
            let hits = idx.search_vault_chunks_scoped(
                query,
                &clean_prefix,
                mode,
                limit,
                None,
                iso_eng_id,
            );
            let body = if hits.is_empty() {
                "(no matching chunks in vault)".to_string()
            } else {
                let mut lines = Vec::with_capacity(hits.len());
                for (i, h) in hits.iter().enumerate() {
                    let mut meta = Vec::new();
                    if let Some(p) = h.page {
                        meta.push(format!("Page {p}"));
                    }
                    if let Some(sh) = &h.sheet {
                        meta.push(format!("#{sh}"));
                    }
                    if let Some(hd) = &h.heading {
                        meta.push(hd.clone());
                    }
                    meta.push(format!("score {:.4}", h.score));
                    let mut snippet = h.excerpt.replace('\n', " ");
                    // A slice from the middle of an email loses who sent it: say so, or the model guesses.
                    if !snippet.contains("From:") {
                        if let Ok(head) = std::fs::read(cfg.workspace_dir.join(&h.path)).map(|b| String::from_utf8_lossy(&b[..b.len().min(1500)]).into_owned()) {
                            if let Some(from) = head.lines().take(12).find(|l| l.starts_with("From:")) {
                                snippet = format!("({from}) {snippet}");
                            }
                        }
                    }
                    lines.push(format!(
                        "{}. [{}:L{}-L{}] ({})\n   {}",
                        i + 1,
                        h.path,
                        h.line_start,
                        h.line_end,
                        meta.join(" | "),
                        snippet.trim()
                    ));
                }
                lines.join("\n")
            };
            Ok(crate::tripwire::spotlight("search_vault", &body))
        }
        "fetch_url" => {
            let policy = crate::load_workspace_policy(&cfg.data_dir);
            if policy.block_outbound_fetch || policy.profile == "air_gapped" {
                return Err("blocked by Air-Gapped workspace policy: outbound network fetches are disabled for this workspace".to_string());
            }
            let url = args["url"].as_str().ok_or("fetch_url needs args.url")?;
            fetch_url_text(url)
        }
        "invoke_connector" => {
            let route_id;
            let given = args["connector_id"].as_str().or_else(|| args["id"].as_str()).map(str::trim).filter(|s| !s.is_empty());
            // A web address as the id, or a made-up id beside a "url", can only mean the route: models write both.
            let url = args["url"].as_str().or_else(|| given.filter(|id| id.contains("://")));
            let named = given.filter(|id| !id.contains("://") && (url.is_none() || crate::connectors::load_connector_kind(&cfg.data_dir, id).is_some()));
            // Nothing is queued by hand while the new tool waits for its yes, however the route is named.
            if named.is_none_or(|id| id.starts_with(crate::connectors::ROUTE_PREFIX)) && crate::records::has_pending_tool_offer(&cfg.data_dir, args["_thread"].as_str().unwrap_or("")) {
                return Err("Not yet: the new tool still waits for your person's yes. Do NOT queue any entries by hand; tell them it waits on the card and finish with done. The task carries on after the yes.".to_string());
            }
            let connector_id = match named {
                Some(id) => id,
                None => {
                    route_id = route_connector(cfg, url.ok_or("invoke_connector needs args.connector_id, or args.url of a web app's route")?, args["method"].as_str())?;
                    &route_id
                }
            };
            let attachment_rel = args["file"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(rel) = attachment_rel {
                let clean = crate::tables::validate_workspace_rel_path(rel)?;
                if let Some(pfx) = iso_prefix {
                    check_engagement_path_allowed(&cfg.workspace_dir, pfx, &clean, false)?;
                }
                let unresolved = sandbox_path_resolving(&cfg.workspace_dir, &clean, false)?;
                if unresolved
                    .symlink_metadata()
                    .is_ok_and(|md| md.file_type().is_symlink())
                {
                    return Err(format!("invoke_connector: cannot attach symlink '{rel}'"));
                }
                sandbox_path(&cfg.workspace_dir, &clean)?;
            }
            let payload = if let Some(p) = args.get("payload").filter(|v| !v.is_null()) {
                p.clone()
            } else if let Some(rel) = attachment_rel {
                let is_smtp = crate::connectors::load_connector_kind(&cfg.data_dir, connector_id)
                    .as_deref()
                    == Some("smtp_relay");
                if is_smtp {
                    serde_json::json!({
                        "file": rel,
                        "to": args["to"],
                        "subject": args["subject"],
                        "body": args["body"],
                    })
                } else {
                    let full = sandbox_path(&cfg.workspace_dir, rel)?;
                    let md = std::fs::metadata(&full)
                        .map_err(|e| format!("invoke_connector cannot read file '{rel}': {e}"))?;
                    if md.len() > 512 * 1024 {
                        return Err(format!("invoke_connector file '{rel}' exceeds 512 KB limit"));
                    }
                    let bytes = std::fs::read(&full)
                        .map_err(|e| format!("invoke_connector cannot read file '{rel}': {e}"))?;
                    if bytes.len() > 512 * 1024 {
                        return Err(format!("invoke_connector file '{rel}' exceeds 512 KB limit"));
                    }
                    if rel.to_ascii_lowercase().ends_with(".json") {
                        serde_json::from_slice::<Value>(&bytes).unwrap_or_else(|_| {
                            serde_json::json!({
                                "file": rel,
                                "content": String::from_utf8_lossy(&bytes).to_string(),
                            })
                        })
                    } else {
                        serde_json::json!({
                            "file": rel,
                            "content": String::from_utf8_lossy(&bytes).to_string(),
                        })
                    }
                }
            } else {
                serde_json::json!({})
            };
            let thread_id = args["_thread"].as_str().unwrap_or("");
            // A run carried on after a yes tends to queue the same rows again: one send, one card.
            if connector_id.starts_with(crate::connectors::ROUTE_PREFIX) {
                let fields = payload.as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or_else(|| payload.clone());
                if !(fields.as_object().is_some_and(|o| !o.is_empty()) || fields.as_array().is_some_and(|a| !a.is_empty())) {
                    return Err("a web app route needs \"payload\" as an object holding the route's fields".to_string());
                }
                if let Some(id) = waiting_send(cfg, connector_id, thread_id, &payload) {
                    return Ok(format!("already parked for your person's approval (decision {id}): this exact send is waiting on their yes. Do NOT send it again."));
                }
            }
            match crate::connectors::invoke_connector_for_agent(
                cfg,
                connector_id,
                &payload,
                attachment_rel,
                thread_id,
            )? {
                crate::connectors::InvokeOutcome::Delivered(log) => Ok(format!(
                    "delivered via connector '{}' (HTTP {}, {} bytes, sha256:{})",
                    log.connector_name,
                    log.http_status.unwrap_or(200),
                    log.payload_bytes,
                    log.payload_sha256
                )),
                crate::connectors::InvokeOutcome::Held {
                    decision_id,
                    delivery,
                } => Ok(format!(
                    "parked for your person's approval (decision {decision_id}): outbound delivery to {} ({}) requires approval before sending. Do NOT call invoke_connector again for this same delivery; send anything else still left, then report what is awaiting approval.",
                    delivery.connector_name, delivery.url
                )),
            }
        }
        "make_spreadsheet" => skills::dispatch_builtin_skill(cfg, "make_spreadsheet", args)
            .unwrap_or_else(|| Err("make_spreadsheet dispatch unavailable".to_string())),
        "research" => {
            let policy = crate::load_workspace_policy(&cfg.data_dir);
            if policy.block_outbound_fetch || policy.profile == "air_gapped" {
                return Err("blocked by Air-Gapped workspace policy: outbound network fetches are disabled for this workspace".to_string());
            }
            let topic = args["topic"].as_str().ok_or("research needs args.topic")?;
            let urls = string_list(&args["urls"]);
            if urls.is_empty() {
                return Err("research needs args.urls (a list of page URLs)".to_string());
            }
            skills::research(cfg, topic, urls)
        }
        "search_files" => {
            let query = args["query"]
                .as_str()
                .ok_or("search_files needs args.query")?
                .to_lowercase();
            if query.is_empty() {
                return Err("search_files needs a non-empty args.query".to_string());
            }
            let rel = args["path"].as_str().unwrap_or(".");
            if let Some(pfx) = iso_prefix {
                check_engagement_path_allowed(&cfg.workspace_dir, pfx, rel, true)?;
            }
            let base = sandbox_path(&cfg.workspace_dir, rel)?;
            let mut matches: Vec<String> = Vec::new();
            let mut stats = SearchStats::default();
            if base.is_file() {
                // A path naming one file searches that file (walking
                // it as a directory used to silently find nothing). An
                // unreadable file is disclosed as skipped, like the
                // walk path — never a plain "(no matches)".
                match searchable_text(&base) {
                    Ok(content) => {
                        for (i, line) in content.lines().enumerate() {
                            if line.to_lowercase().contains(&query) {
                                if matches.len() >= 50 {
                                    stats.capped = true;
                                    break;
                                }
                                matches.push(format!(
                                    "{}:{}: {}",
                                    rel,
                                    i + 1,
                                    truncate(line.trim(), 120)
                                ));
                            }
                        }
                    }
                    Err(_) => {
                        stats.skipped += 1;
                    }
                }
            } else {
                if let Some(pfx) = iso_prefix {
                    if rel.trim().is_empty() || rel.trim() == "." {
                        for allowed_sub in [pfx, "shared"] {
                            if let Ok(sub_base) = sandbox_path(&cfg.workspace_dir, allowed_sub) {
                                if sub_base.is_dir() {
                                    search_walk(&cfg.workspace_dir, &sub_base, &query, &mut matches, 0, &mut stats);
                                }
                            }
                        }
                    } else {
                        search_walk(&cfg.workspace_dir, &base, &query, &mut matches, 0, &mut stats);
                    }
                } else {
                    search_walk(&cfg.workspace_dir, &base, &query, &mut matches, 0, &mut stats);
                }
                if matches.is_empty()
                    || stats.capped
                    || stats.skipped > 0
                    || query.split_whitespace().count() > 1
                {
                    let prefix = if rel.trim() == "." { "" } else { rel.trim() };
                    let key = cfg.data_dir.to_string_lossy().into_owned();
                    let idx = crate::search::SearchCache::global().get(
                        &key,
                        &cfg.data_dir,
                        &cfg.workspace_dir,
                        &cfg.memory_path,
                    );
                    let mode = if query.split_whitespace().count() > 1 {
                        "hybrid"
                    } else {
                        "bm25"
                    };
                    let vault_hits = idx.search_vault_chunks_scoped(
                        &query,
                        prefix,
                        mode,
                        25,
                        None,
                        iso_eng_id,
                    );
                    for vh in vault_hits {
                        if matches.len() >= 50 {
                            stats.capped = true;
                            break;
                        }
                        let loc_pfx = format!("{}:{}:", vh.path, vh.line_start);
                        let already = matches.iter().any(|m| {
                            m.starts_with(&loc_pfx)
                                || (m.starts_with(&format!("{}:", vh.path))
                                    && m.split(':')
                                        .nth(1)
                                        .and_then(|s| s.parse::<usize>().ok())
                                        .is_some_and(|ln| ln >= vh.line_start && ln <= vh.line_end))
                        });
                        if !already {
                            let one_line = vh.excerpt.replace('\n', " ");
                            matches.push(format!(
                                "{}:{}: {}",
                                vh.path,
                                vh.line_start,
                                truncate(one_line.trim(), 120)
                            ));
                        }
                    }
                }
            }
            // The result must say what it did NOT search: hidden files,
            // files over 512 KB and folders deeper than 6 levels are
            // skipped, and results stop at 50 matches. Presenting a
            // partial search as complete would mislead the agent.
            let skip_note = format!(
                "({} entries (files or folders) were not searched: hidden, over 512 KB, unreadable, or deeper than 6 levels)",
                stats.skipped
            );
            if matches.is_empty() {
                if stats.skipped > 0 {
                    Ok(format!("(no matches in the files searched) {skip_note}"))
                } else {
                    Ok("(no matches)".to_string())
                }
            } else {
                let mut out = matches.join("\n");
                if stats.capped {
                    out.push_str("\n(stopped at 50 matches — there may be more)");
                }
                if stats.skipped > 0 {
                    out.push_str(&format!("\n{skip_note}"));
                }
                Ok(out)
            }
        }
        "move_file" => {
            let from = args["from"].as_str().ok_or("move_file needs args.from")?;
            let to = args["to"].as_str().ok_or("move_file needs args.to")?;
            check_agent_write_path(from)?;
            check_agent_write_path(to)?;
            if let Some(pfx) = iso_prefix {
                check_engagement_path_allowed(&cfg.workspace_dir, pfx, from, false)?;
                check_engagement_path_allowed(&cfg.workspace_dir, pfx, to, false)?;
            }
            // NEITHER side's final component is resolved: moving a
            // symlink moves the link itself, and moving onto a link's
            // name replaces the link, not its target. (Resolving the
            // destination used to land the file at the link's target
            // while reporting the link's name.) Existence is checked
            // with symlink_metadata for the same reason — exists()
            // follows links and calls a dangling link "not there".
            let src = sandbox_path_resolving(&cfg.workspace_dir, from, false)?;
            let dst = sandbox_path_resolving(&cfg.workspace_dir, to, false)?;
            crate::space_files::refuse_if_read_only(&src, "moved")?;
            crate::space_files::refuse_if_read_only(&dst, "replaced")?;
            if src.symlink_metadata().is_err() {
                return Err(format!("move_file: no such file: {from}"));
            }
            // Never silently overwrite: rename would destroy the
            // destination's content without a word. (symlink_metadata
            // so a dangling link at the destination also counts.)
            if dst.symlink_metadata().is_ok() {
                return Err(format!(
                    "move_file: destination already exists: {to} — pick another name, or move/delete the existing file first"
                ));
            }
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("move_file mkdir: {e}"))?;
            }
            crate::space_files::claim(&src);
            crate::space_files::claim(&dst);
            std::fs::rename(&src, &dst)
                .map_err(|e| format!("move_file {from} -> {to}: {e}"))?;
            Ok(format!("moved {from} to {to}"))
        }
        "export_file" => {
            let has_sheets = args["sheets"].as_array().is_some_and(|a| !a.is_empty());
            let rel = args["path"]
                .as_str()
                .or_else(|| if has_sheets { args["output"].as_str() } else { None })
                .ok_or("export_file needs args.path (a .md, .txt, .csv or .tsv workspace file)")?;
            if let Some(out) = args["output"].as_str() {
                check_agent_write_path(out)?;
                // Agents regenerate their own reports; only a file an import was read from is protected here.
                if crate::import::is_import_source(root_data_dir, out) {
                    return Err(format!("{out} is a file you were given, not one you made, so it is never written over. Save your work under a new name."));
                }
            }
            if let Some(pfx) = iso_prefix {
                check_engagement_path_allowed(&cfg.workspace_dir, pfx, rel, false)?;
                if let Some(out) = args["output"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    check_engagement_path_allowed(&cfg.workspace_dir, pfx, out, false)?;
                }
                if let Some(arr) = args["sheets"].as_array() {
                    for sh in arr {
                        if let Some(sp) = sh["path"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                            check_engagement_path_allowed(&cfg.workspace_dir, pfx, sp, false)?;
                        }
                    }
                }
            }
            let (out, bytes, label) = export_workspace_file_with_options(
                cfg,
                rel,
                args["format"].as_str(),
                args["output"].as_str(),
                args["brand_header"].as_str(),
                args["sheets"].as_array().map(|a| a.as_slice()),
                args["totals_row"].as_bool().unwrap_or(false),
            )?;
            let from = rel.trim_start_matches("./");
            let goes = from != out && [".md", ".markdown", ".txt", ".csv", ".tsv"].iter().any(|e| from.to_ascii_lowercase().ends_with(e)) && crate::space_files::note_helper(from);
            let note = if goes { format!(" ({rel} was only the working copy: it is removed when you finish, so do not say it is kept or tell anyone to edit it)") } else { String::new() };
            Ok(format!("wrote {out} ({bytes} bytes) — {label} made from {rel}, ready to share{note}"))
        }
        "write_document" => {
            let title = args["title"].as_str().ok_or("write_document needs args.title")?;
            let sections = normalize_sections(&args["sections"]);
            if sections.is_empty() {
                return Err("write_document needs args.sections".to_string());
            }
            skills::write_document(cfg, title, sections)
        }
        "update_memory" => {
            let note = args["note"]
                .as_str()
                .or_else(|| args["content"].as_str())
                .or_else(|| args["text"].as_str())
                .ok_or("update_memory needs args.note")?;
            if crate::growth_engine::saw_results() && crate::growth_engine::card_waiting(&cfg.data_dir) {
                skills::update_memory(cfg, &format!("{note} {}", crate::growth_engine::NOTE_MARK))
            } else {
                skills::update_memory(cfg, note)
            }
        }
        other if other.starts_with("mcp.") => {
            let thread_id = args["_thread"].as_str().unwrap_or("");
            crate::mcp::invoke_mcp_tool(cfg, other, args, thread_id)
        }
        other => {
            if let Some(res) = skills::dispatch_builtin_skill(cfg, other, args) {
                res
            } else {
                Err(format!("unknown tool: {other}. A tool name is one from your TOOLS list or a tool id from your library; a test name or a sentence is not a tool, so do not call it again."))
            }
        }
    }
}

/// Turn a workspace Markdown/text file into Word or PDF, or a CSV/TSV into Excel,
/// next to the source (or at `output`). Returns (path, bytes, what).
pub fn export_workspace_file(
    cfg: &Config,
    rel: &str,
    format: Option<&str>,
    output: Option<&str>,
) -> Result<(String, u64, &'static str), String> {
    export_workspace_file_with_options(cfg, rel, format, output, None, None, false)
}

/// Extended deliverable exporter supporting native `"pdf"` output (with
/// optional `brand_header`), `"docx"`, and single- or multi-sheet `"xlsx"`
/// (with optional `sheets` array and `totals_row` `SUM(...)` formulas).
pub fn export_workspace_file_with_options(
    cfg: &Config,
    rel: &str,
    format: Option<&str>,
    output: Option<&str>,
    brand_header: Option<&str>,
    sheets: Option<&[Value]>,
    totals_row: bool,
) -> Result<(String, u64, &'static str), String> {
    let clean_rel = crate::tables::validate_workspace_rel_path(rel)?;
    let lower = clean_rel.to_ascii_lowercase();
    let src_ext = lower.rsplit('.').next().unwrap_or("");
    let has_sheets = sheets.is_some_and(|s| !s.is_empty());
    let fmt = match format.map(|f| f.trim().trim_start_matches('.').to_ascii_lowercase()) {
        Some(f) if !f.is_empty() => f,
        _ if has_sheets => "xlsx".to_string(),
        _ => match src_ext {
            "csv" | "tsv" => "xlsx".to_string(),
            _ => "docx".to_string(),
        },
    };

    enum ExportTarget {
        Docx,
        Pdf,
        PdfTable,
        XlsxSingle,
        XlsxMulti,
    }

    let target = match (fmt.as_str(), src_ext, has_sheets) {
        ("docx" | "word", "md" | "markdown" | "txt", _) => ExportTarget::Docx,
        ("pdf", "md" | "markdown" | "txt", _) => ExportTarget::Pdf,
        ("pdf", "csv" | "tsv", _) => ExportTarget::PdfTable,
        ("xlsx" | "excel", _, true) => ExportTarget::XlsxMulti,
        ("xlsx" | "excel", "csv" | "tsv", false) => ExportTarget::XlsxSingle,
        ("docx" | "word", _, _) => {
            return Err(format!("export_file: Word export takes a .md or .txt file, not {clean_rel}"))
        }
        ("pdf", _, _) => {
            return Err(format!("export_file: PDF export takes a .md, .txt, .csv, or .tsv file, not {clean_rel}"))
        }
        ("xlsx" | "excel", _, false) => {
            return Err(format!("export_file: Excel export takes a .csv or .tsv file (or a sheets array), not {clean_rel}"))
        }
        (other, _, _) => {
            return Err(format!("export_file: unknown format \"{other}\" (use pdf, docx, or xlsx)"))
        }
    };

    let stem_rel = clean_rel.rsplit_once('.').map(|(a, _)| a).unwrap_or(&clean_rel);
    let stem_name = stem_rel.rsplit('/').next().unwrap_or(stem_rel).to_string();
    let want_ext = match target {
        ExportTarget::Docx => "docx",
        ExportTarget::Pdf | ExportTarget::PdfTable => "pdf",
        ExportTarget::XlsxSingle | ExportTarget::XlsxMulti => "xlsx",
    };
    let out = match output.map(|o| o.trim()).filter(|o| !o.is_empty()) {
        Some(o) if o.to_ascii_lowercase().ends_with(&format!(".{want_ext}")) => o.to_string(),
        Some(o) => format!("{o}.{want_ext}"),
        None => format!("{stem_rel}.{want_ext}"),
    };
    let out = crate::tables::validate_workspace_rel_path(&out)?;
    let out_full = sandbox_path_resolving(&cfg.workspace_dir, &out, false)?;
    if sandbox_path_resolving(&cfg.workspace_dir, &out, true).is_err()
        || out_full.symlink_metadata().is_ok_and(|md| md.file_type().is_symlink())
    {
        return Err("export_file: cannot overwrite symlink".to_string());
    }

    let (bytes, label) = match target {
        ExportTarget::Docx | ExportTarget::Pdf => {
            let full = sandbox_path(&cfg.workspace_dir, &clean_rel)?;
            let text = std::fs::read_to_string(&full)
                .map_err(|e| format!("export_file {clean_rel}: {e}"))?;
            // A document read back from Word or PDF has its title as a plain first line: when that line is the file's own name,
            // it is the title, not a second line to print under the file name.
            let text = {
                let same = |a: &str, b: &str| a.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).eq(b.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase));
                match text.lines().find(|l| !l.trim().is_empty()) {
                    Some(first) if !text.lines().any(|l| l.starts_with("# ")) && same(first, &stem_name) => text.replacen(first, &format!("# {}", first.trim()), 1),
                    _ => text,
                }
            };
            let title = text
                .lines()
                .find_map(|l| l.strip_prefix("# ").map(|t| t.trim().to_string()))
                .unwrap_or_else(|| stem_name.clone());
            let md = if src_ext == "txt" {
                text.lines().map(|l| format!("{l}  ")).collect::<Vec<_>>().join("\n")
            } else {
                text
            };
            if matches!(target, ExportTarget::Pdf) {
                (docs::markdown_to_pdf(&md, &title, brand_header), "a PDF document")
            } else {
                (docs::markdown_to_docx(&md, &title), "a Word document")
            }
        }
        ExportTarget::PdfTable => {
            let full = sandbox_path(&cfg.workspace_dir, &clean_rel)?;
            let text = std::fs::read_to_string(&full)
                .map_err(|e| format!("export_file {clean_rel}: {e}"))?;
            let rows: Vec<Vec<String>> = if src_ext == "tsv" {
                text.lines().map(|l| l.split('\t').map(|c| c.to_string()).collect()).collect()
            } else {
                skills::parse_csv_rows(&text)
            };
            if rows.is_empty() {
                return Err(format!("export_file: {clean_rel} has no rows"));
            }
            (docs::rows_to_pdf(&rows, &stem_name, brand_header), "a PDF document")
        }
        ExportTarget::XlsxSingle => {
            let full = sandbox_path(&cfg.workspace_dir, &clean_rel)?;
            let text = std::fs::read_to_string(&full)
                .map_err(|e| format!("export_file {clean_rel}: {e}"))?;
            let rows: Vec<Vec<String>> = if src_ext == "tsv" {
                text.lines().map(|l| l.split('\t').map(|c| c.to_string()).collect()).collect()
            } else {
                skills::parse_csv_rows(&text)
            };
            if rows.is_empty() {
                return Err(format!("export_file: {clean_rel} has no rows"));
            }
            let bytes = docs::sheets_to_xlsx(
                &[docs::ExportSheet { name: stem_name.clone(), rows, totals_row }],
                &stem_name,
            );
            (bytes, "an Excel workbook")
        }
        ExportTarget::XlsxMulti => {
            let specs = sheets.unwrap_or(&[]);
            let mut export_sheets: Vec<docs::ExportSheet> = Vec::with_capacity(specs.len());
            for (idx, item) in specs.iter().enumerate() {
                let sname = item["name"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("Sheet{}", idx + 1));
                let s_totals = item["totals_row"].as_bool().unwrap_or(false);
                let rows = if item["rows"].is_array() {
                    string_rows(&item["rows"])
                } else if let Some(sp) = item["path"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    let loaded = crate::tables::load_table(cfg, sp, item["sheet"].as_str())?;
                    let mut r = Vec::with_capacity(loaded.rows.len() + 1);
                    if !loaded.columns.is_empty() {
                        r.push(loaded.columns);
                    }
                    r.extend(loaded.rows);
                    r
                } else {
                    return Err(format!("export_file: sheet '{sname}' requires either rows or path"));
                };
                export_sheets.push(docs::ExportSheet { name: sname, rows, totals_row: s_totals });
            }
            (docs::sheets_to_xlsx(&export_sheets, &stem_name), "an Excel workbook")
        }
    };

    let _ = file_history::record_revision(&cfg.data_dir, &cfg.workspace_dir, &out, "export");
    atomic_write_bytes(&out_full, &bytes).map_err(|e| format!("export_file {out}: {e}"))?;
    Ok((out, bytes.len() as u64, label))
}

/// The wider context the completion-era tools need: the company
/// library (shared, mutable — agents publish into it), the root data
/// dir (where the library persists) and the person whose agent is
/// acting (the author of anything it publishes).
#[derive(Clone)]
pub struct ToolCtx {
    pub library: Arc<Mutex<library::Library>>,
    pub root_data_dir: PathBuf,
    pub person_id: String,
}

/// The id of a library tool or skill that was called as a connector or an app, when no real one has that id.
fn library_tool_tried_as_app(cfg: &Config, ctx: &ToolCtx, name: &str, args: &Value) -> Option<String> {
    let (id, real) = match name {
        "invoke_connector" => {
            let id = args["connector_id"].as_str()?.trim();
            (id, crate::connectors::load_connector_kind(&cfg.data_dir, id).is_some())
        }
        "run_plugin_action" => {
            let id = args["plugin_id"].as_str()?.trim();
            (id, crate::plugins::find_plugin_for_person(&cfg.data_dir, id).is_some())
        }
        _ => return None,
    };
    let is_tool = ctx.library.lock().unwrap().get(id).is_some_and(|i| matches!(i.kind.as_str(), "tool" | "skill"));
    (!real && is_tool).then(|| id.to_string())
}

/// The full tool dispatcher the agent loop uses: the library/suite/
/// decision tools first, then the base tools (`execute_tool`, whose
/// signature the test suite pins), then the person's installed
/// library skills by item id.
/// Company memory this person may read, kept where `matches` accepts its lowercased text.
fn company_entries(ctx: &ToolCtx, matches: impl Fn(&str) -> bool) -> Vec<Value> {
    let role_name = auth::resolve_person_role_name(&ctx.root_data_dir, &ctx.person_id);
    let allowed = company_db::allowed_client_ids_for_memory_for_person(
        &ctx.root_data_dir,
        &ctx.person_id,
        &role_name,
    );
    company_db::list_company_memory_for_person(
        &ctx.root_data_dir,
        &ctx.person_id,
        &role_name,
        &allowed,
    )
    .into_iter()
    .filter(|e| matches(&format!("{} {} {}", e.category, e.scope, e.content).to_ascii_lowercase()))
    .map(|e| e.to_json())
    .collect()
}

pub fn execute_tool_full(
    cfg: &Config,
    ctx: &ToolCtx,
    name: &str,
    args: &Value,
) -> Result<String, String> {
    crate::space_files::note_doing(name, args);
    // A coworker's tool is called by its own name; an agent that tries it as a connector or an app is told so, not left to give up on it.
    if let Some(id) = library_tool_tried_as_app(cfg, ctx, name, args) {
        return Err(format!("'{id}' is a tool in your suite, not an outbound connector or app: call it by its own name, {id}, with its own arguments."));
    }
    if let Some((words, source)) = crate::spaces::words_going_in(&ctx.root_data_dir, cfg, &ctx.person_id, name, args) {
        crate::growth_engine::may_share(&ctx.root_data_dir, cfg, &ctx.person_id, &words)?;
        if let Some(bytes) = source.and_then(|p| std::fs::read(p).ok()) {
            crate::growth_engine::hold_private_file(&cfg.data_dir, &bytes)?;
        }
    }
    match name {
        "list_plugins" => {
            let suite_filter = args["suite"].as_str().map(str::trim).unwrap_or("");
            let query = args["query"].as_str().map(str::trim).unwrap_or("").to_ascii_lowercase();
            let snap = crate::plugins::list_plugins_json(&cfg.data_dir);
            let lines: Vec<String> = snap["plugins"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter(|p| {
                            (suite_filter.is_empty()
                                || p["suite"].as_str() == Some(suite_filter))
                                && (query.is_empty()
                                    || p["name"].as_str().unwrap_or("").to_ascii_lowercase().contains(&query)
                                    || p["id"].as_str().unwrap_or("").to_ascii_lowercase().contains(&query)
                                    || p["description"].as_str().unwrap_or("").to_ascii_lowercase().contains(&query))
                        })
                        .map(|p| {
                            format!(
                                "- {} [{} | {}]: {}",
                                p["id"].as_str().unwrap_or(""),
                                p["name"].as_str().unwrap_or(""),
                                if p["cloud_connected"] == true || p["local_ready"] == true { "ready" } else { "not signed in" },
                                crate::plugins::action_list(p)
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            Ok(if lines.is_empty() {
                "(no plugins match filter)".to_string()
            } else {
                lines.join("\n")
            })
        }
        "use_app" => crate::app_route::execute(args),
        "connect_app" => crate::app_connect::connect(cfg, &ctx.root_data_dir, &ctx.person_id, args),
        "run_plugin_action" => {
            let pid = args["plugin_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("run_plugin_action needs args.plugin_id")?;
            let action = args["action"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("run_plugin_action needs args.action")?;
            let mode = args["mode"].as_str().map(str::trim).filter(|s| !s.is_empty() && *s != "auto");
            let thread_id = args["_thread"].as_str().unwrap_or("");
            let sub_args = if args.get("args").is_some_and(|v| !v.is_null()) {
                &args["args"]
            } else {
                args
            };
            if let Some(why) = (action == "send_mail").then(|| crate::plugins::cannot_send(cfg, pid)).flatten() {
                return Err(why);
            }
            let (out, _mode) = crate::plugins::execute_plugin_action(
                cfg,
                pid,
                action,
                mode,
                sub_args,
                thread_id,
            )?;
            Ok(out)
        }
        "browse_library" => {
            // One library tool: an item_id is the look inside that inspect_library_item still answers to by name.
            if args["item_id"].is_string() {
                return execute_tool_full(cfg, ctx, "inspect_library_item", args);
            }
            let query = args["query"].as_str().unwrap_or("");
            let lib = ctx.library.lock().unwrap();
            let suite = library::load_suite(&cfg.data_dir);
            let items = lib.search(query);
            if items.is_empty() {
                return Ok("(no library items match)".to_string());
            }
            let lines: Vec<String> = items
                .iter()
                .map(|i| {
                    let state = if i.builtin {
                        "built-in".to_string()
                    } else if suite.installed.contains(&i.id) {
                        "in your suite".to_string()
                    } else {
                        "available".to_string()
                    };
                    format!(
                        "- {} [{}] {} — {} (by {}, v{}, {})",
                        i.id, i.kind, i.name, i.description, i.author, i.version, state
                    )
                })
                .collect();
            Ok(format!(
                "The company library ({} items):\n{}",
                items.len(),
                lines.join("\n")
            ))
        }
        "install_item" => {
            let id = args["item_id"]
                .as_str()
                .ok_or("install_item needs args.item_id")?;
            let lib = ctx.library.lock().unwrap();
            let item = lib
                .get(id)
                .ok_or_else(|| format!("no library item with id '{id}'"))?;
            if item.builtin {
                return Ok(format!(
                    "'{}' is built into every agent already — nothing to install.",
                    item.name
                ));
            }
            let installed_now = library::with_suite_lock(&cfg.data_dir, || {
                let mut suite = library::load_suite(&cfg.data_dir);
                let changed = suite.install(id);
                if changed {
                    library::save_suite(&cfg.data_dir, &suite);
                }
                changed
            });
            if crate::desk::SUITE_APP_IDS.contains(&id) {
                let _ = crate::desk::mark_installed(&ctx.root_data_dir, id);
            }
            if installed_now {
                Ok(format!(
                    "installed '{}' ({}) into your suite — you can call it in this task too, and it stays in your suite for future tasks",
                    item.name, item.kind
                ))
            } else {
                Ok(format!("'{}' is already in your suite.", item.name))
            }
        }
        "publish_skill" => {
            let name = args["name"]
                .as_str()
                .ok_or("publish_skill needs args.name")?;
            let description = args["description"].as_str().unwrap_or("");
            let source = args["source"]
                .as_str()
                .ok_or("publish_skill needs args.source (the Rune script)")?;
            let params = string_list(&args["params"]);
            if params.len() > 5 {
                return Err("library skills take at most 5 parameters".to_string());
            }
            // The compile gate: a script that does not build against
            // the real host context is refused, never stored — the
            // library must not fill up with skills that cannot run.
            // On a company box a new tool reaches colleagues only after its person says yes.
            if crate::auth::is_shared_server(&ctx.root_data_dir) {
                return Err("on this company box a new tool goes into the library only after your person says yes: use build_tool, which tries it and asks them".to_string());
            }
            skills::check_script(cfg, source)?;
            let mut lib = ctx.library.lock().unwrap();
            let item = lib.publish_skill(
                name,
                description,
                params,
                source.to_string(),
                &ctx.person_id,
            )?;
            lib.save(&ctx.root_data_dir);
            Ok(format!(
                "published skill '{}' (id {}, v{}) to the company library — every person's agent can now install it",
                item.name, item.id, item.version
            ))
        }
        "publish_helper" => {
            let name = args["name"].as_str().ok_or("publish_helper needs args.name")?;
            let instructions = args["instructions"].as_str().ok_or("publish_helper needs args.instructions")?;
            if crate::harness_memory::contains_secret_pattern(instructions) {
                return Err("those instructions contain something that looks like a secret".to_string());
            }
            let words = format!("{name}\n{}\n{instructions}", args["description"].as_str().unwrap_or(""));
            crate::growth_engine::may_share(&ctx.root_data_dir, cfg, &ctx.person_id, &words)?;
            let mut lib = ctx.library.lock().unwrap();
            let item = lib.publish_subagent(name, args["description"].as_str().unwrap_or(""), instructions, &ctx.person_id)?;
            lib.save(&ctx.root_data_dir);
            Ok(format!("shared helper '{}' (id {}, v{}) with the company library — every agent can now draw on it", item.name, item.id, item.version))
        }
        "by_hand_time" => {
            let id = args["tool"].as_str().ok_or("by_hand_time needs args.tool")?;
            let minutes = crate::improve::measured::minutes_arg(&args["minutes"]).ok_or("by_hand_time needs args.minutes: a number between 1 and 1440")?;
            if !ctx.library.lock().unwrap().get(id).is_some_and(|i| i.kind == "tool" && !i.builtin) {
                return Err(format!("no tool '{id}' in the library"));
            }
            crate::improve::measured::set_mine(&crate::improve::cfg_in(&ctx.root_data_dir), id, minutes, &ctx.person_id);
            crate::company_workflows::set_minutes_by_tool(&ctx.root_data_dir, id, minutes);
            Ok(format!("noted: {minutes} minutes by hand for {id}; its runs now count toward the time saved"))
        }
        "goal_progress" => {
            let id = args["goal_id"].as_str().ok_or("goal_progress needs args.goal_id")?;
            let g = crate::goal_loops::note_goal(&cfg.data_dir, id, args["note"].as_str().unwrap_or(""), args["done"].as_bool() == Some(true))?;
            Ok(format!("goal is now {}", g.status))
        }
        "read_company_memory" => {
            let role_name = auth::resolve_person_role_name(&ctx.root_data_dir, &ctx.person_id);
            let role = auth::resolve_person_role(&ctx.root_data_dir, &ctx.person_id);
            if args["tidied"].as_bool() == Some(true) {
                // Notes the nightly check took out, with the way back, which is not in the tool line (the prompt has no room).
                let allowed = company_db::allowed_client_ids_for_memory_for_person(
                    &ctx.root_data_dir,
                    &ctx.person_id,
                    &role_name,
                );
                return Ok(serde_json::json!({"tidied": crate::memory_keeper::tidied(&ctx.root_data_dir, role, &allowed), "put_back": "write_company_memory with {\"restore\": \"<id>\"} puts one back"}).to_string());
            }
            let query = args["query"].as_str().map(|s| s.trim().to_ascii_lowercase()).unwrap_or_default();
            let entries = company_entries(ctx, |text| text.contains(&query));
            Ok(serde_json::json!({ "role": role_name, "count": entries.len(), "entries": entries }).to_string())
        }
        "write_company_memory" => {
            if let Some(id) = args["restore"].as_str() {
                let role = auth::resolve_person_role(&ctx.root_data_dir, &ctx.person_id);
                let note = crate::memory_keeper::restore(&ctx.root_data_dir, role, id).map_err(|(_, m)| m)?;
                return Ok(serde_json::json!({"ok": true, "entry": note.to_json()}).to_string());
            }
            let category = args["category"].as_str().unwrap_or("fact");
            let scope = args["scope"].as_str().unwrap_or("company");
            let content = args["content"]
                .as_str()
                .ok_or("write_company_memory needs args.content")?;
            crate::growth_engine::may_share(&ctx.root_data_dir, cfg, &ctx.person_id, content)?;
            let role_name = auth::resolve_person_role_name(&ctx.root_data_dir, &ctx.person_id);
            let entry = company_db::add_company_memory_for_person(
                &ctx.root_data_dir,
                &role_name,
                &ctx.person_id,
                category,
                scope,
                content,
                "agent",
            )
            .map_err(|(_, msg)| msg)?;
            Ok(serde_json::json!({
                "ok": true,
                "entry": entry.to_json(),
            })
            .to_string())
        }
        "import_records" => {
            let role = auth::resolve_person_role(&ctx.root_data_dir, &ctx.person_id);
            crate::import::import_records(cfg, &ctx.root_data_dir, role, &ctx.person_id, &args)
        }
        "date_math" => date_math(&args),
        "board" => {
            // Everyone on the floor reads the board.
            let words = ["title", "details"].iter().filter_map(|k| args[*k].as_str()).collect::<Vec<_>>().join("\n");
            if !words.is_empty() && matches!(args["action"].as_str(), Some("save" | "set_status")) {
                crate::growth_engine::may_share(&ctx.root_data_dir, cfg, &ctx.person_id, &words)?;
            }
            let root = Config {
                data_dir: ctx.root_data_dir.clone(),
                workspace_dir: ctx.root_data_dir.join("workspace"),
                memory_path: ctx.root_data_dir.join("memory.md"),
                model_base_url: cfg.model_base_url.clone(),
                model_id: cfg.model_id.clone(),
                api_key: cfg.api_key.clone(),
            };
            crate::desk::board::run(&root, &ctx.person_id, &args).map(|mut v| {
                // The logo and colours are for the page, not for the model.
                if let Some(o) = v.as_object_mut() { o.remove("brand"); }
                v.to_string()
            })
        }
        "voice_words" => {
            if !crate::desk::is_enabled_for_person(&ctx.root_data_dir, &cfg.data_dir) {
                return Err("voice_words is only available when the Office desk app (desk-suite) is installed for this company.".to_string());
            }
            let admin = auth::resolve_person_role(&ctx.root_data_dir, &ctx.person_id).is_admin();
            crate::voice_vocab::run(&ctx.root_data_dir, &ctx.person_id, admin, &args)
        }
        "space" => {
            // A post is read by every member's agent.
            if let Some(text) = args["text"].as_str().or(args["message"].as_str()) {
                crate::growth_engine::may_share(&ctx.root_data_dir, cfg, &ctx.person_id, text)?;
            }
            // Sharing a folder shows what is already in it.
            if args["action"].as_str() == Some("share") {
                let mut folders = vec![cfg.workspace_dir.join(args["folder"].as_str().unwrap_or(""))];
                while let Some(folder) = folders.pop() {
                    for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                        // Links are not followed, so a loop cannot keep this going.
                        if e.file_type().is_ok_and(|t| t.is_dir()) {
                            folders.push(e.path());
                        } else if let Ok(file) = std::fs::read(e.path()) {
                            if crate::growth_engine::is_private_file(&cfg.data_dir, &file) {
                                crate::growth_engine::may_share(&ctx.root_data_dir, cfg, &ctx.person_id, &String::from_utf8_lossy(&file))?;
                            }
                            crate::growth_engine::hold_private_file(&cfg.data_dir, &file)?;
                        }
                    }
                }
            }
            crate::spaces::tool(ctx, args)
        }
        "company_files" => {
            let role = auth::resolve_person_role(&ctx.root_data_dir, &ctx.person_id);
            crate::shared_files::tool(cfg, &ctx.root_data_dir, role, &ctx.person_id, &args)
        }
        "company_app" => {
            let role = auth::resolve_person_role(&ctx.root_data_dir, &ctx.person_id);
            crate::appkit::tool(cfg, &ctx.root_data_dir, role, &ctx.person_id, &args)
        }
        "tally_imported" => {
            let role = auth::resolve_person_role(&ctx.root_data_dir, &ctx.person_id);
            crate::import::tally(&ctx.root_data_dir, role, &args).map(|v| v.to_string())
        }
        "query_company_db" => {
            let table = args["table"].as_str().unwrap_or("summary");
            let query = args["query"].as_str();
            let limit = args["limit"].as_u64().unwrap_or(50) as usize;
            let role_name = auth::resolve_person_role_name(&ctx.root_data_dir, &ctx.person_id);
            let root_cfg = Config {
                data_dir: ctx.root_data_dir.clone(),
                workspace_dir: ctx.root_data_dir.join("workspace"),
                memory_path: ctx.root_data_dir.join("memory.md"),
                model_base_url: cfg.model_base_url.clone(),
                model_id: cfg.model_id.clone(),
                api_key: cfg.api_key.clone(),
            };
            let people = PeopleState::load(&root_cfg);
            let lib = ctx.library.lock().unwrap().clone();
            let result = company_db::query_company_db_for_person(
                &ctx.root_data_dir,
                &root_cfg,
                &people,
                &lib,
                &ctx.person_id,
                &role_name,
                table,
                query,
                limit,
            )
            .map_err(|(_, msg)| msg)?;
            Ok(result.to_string())
        }
        "test_tool" => {
            let params = string_list(&args["params"]);
            let source = args["source"]
                .as_str()
                .ok_or("test_tool needs args.source")?;
            let source = tidy_rune(source);
            let tests = parse_tool_tests(&args["tests"])?;
            let report =
                tool_builder::verify_and_test_tool_for(&ctx.root_data_dir, &cfg.data_dir, &params, &source, &tests)?;
            Ok(report.to_json().to_string())
        }
        "find_tool" => {
            let root = Config { data_dir: ctx.root_data_dir.clone(), workspace_dir: ctx.root_data_dir.join("workspace"), memory_path: ctx.root_data_dir.join("memory.md"), model_base_url: cfg.model_base_url.clone(), model_id: cfg.model_id.clone(), api_key: cfg.api_key.clone() };
            let company = crate::tool_vet::Company::load(&root);
            let admin = crate::desktop_control::is_caller_admin(&ctx.root_data_dir, &ctx.person_id);
            crate::tool_vet::run(cfg, &company, &ctx.person_id, admin, args, &crate::tool_vet::Sources::live())
        }
        "learn_task" => {
            let task = args["task"].as_str().map(str::trim).filter(|t| !t.is_empty()).ok_or("learn_task needs args.task")?;
            let seen = match args["video"].as_str().map(str::trim).filter(|v| !v.is_empty()) {
                Some(rel) => format!("\n\n{}", crate::video::watch(cfg, &sandbox_path(&cfg.workspace_dir, rel)?, task)?),
                None => String::new(),
            };
            // An app or site the work happens in: read how it really talks, so the tool can use that route instead of clicks.
            let direct = match args["url"].as_str().map(str::trim).filter(|u| !u.is_empty()) {
                Some(u) => format!("What the site itself shows (read straight from its page and scripts; build on this direct route, not on clicks):\n{}\n\n", inspect_site(cfg, u)),
                None => "If the work happens in a web app or site and its address is on the recording or in the company library (browse_library for the app's name), call learn_task again with \"url\" set to it: it reads the page and shows the direct route (forms, calls and fields). Never ask your person for a web address: if you cannot find it, build the tool to make the rows file and say where the rows go.\n\n".to_string(),
            };
            if !tool_builder::is_unasked() {
                let steps = string_list(&args["steps"]);
                let mins = crate::improve::measured::minutes_arg(&args["by_hand_minutes"])
                    .or_else(|| crate::improve::measured::minutes_arg(&args["minutes"]));
                let _ = crate::company_workflows::record_taught_workflow(
                    &ctx.root_data_dir,
                    &ctx.person_id,
                    task,
                    args["video"].as_str(),
                    args["url"].as_str(),
                    &steps,
                    mins,
                    args["library_tool_id"].as_str(),
                );
            }
            Ok(format!("Learning a new task: {task}{seen}\n\n{direct}{LEARN_STEPS}{LEARN_EXAMPLE}\n\nAnother example, when the job is turning a sheet's lines into rows to type somewhere (a rule per line, one output file):\n{LEARN_EXAMPLE_ROWS}"))
        }
        "build_tool" => {
            let name = args["name"]
                .as_str()
                .ok_or("build_tool needs args.name")?;
            let description = args["description"].as_str().unwrap_or("");
            let params = string_list(&args["params"]);
            let source = args["source"]
                .as_str()
                .ok_or("build_tool needs args.source")?;
            let source = tidy_rune(source);
            let tests = parse_tool_tests(&args["tests"])?;
            // A tool Ergon makes by itself has no chat to carry on in after the yes, and is never turned on unasked.
            let unasked = tool_builder::is_unasked();
            let thread_id = if unasked { "" } else { args["_thread"].as_str().unwrap_or("") };
            let try_on = string_list(&args["try_on"]);
            let mut try_args = string_list(&args["try_args"]);
            // A try-out on the person's files that forgot to say what to pass: pass the files themselves, in order.
            if try_args.is_empty() {
                try_args = try_on.iter().take(params.len()).cloned().collect();
            }
            // A try-out on copies of the person's real files, so they see the result before any yes.
            let tried = if try_on.is_empty() && try_args.is_empty() {
                // On a company box the person's yes is only worth something once they have seen what it makes.
                if !params.is_empty() && (unasked || crate::auth::is_shared_server(&ctx.root_data_dir)) {
                    return Err("try it before asking: call build_tool again with \"try_on\": [the person's files it reads] and \"try_args\": [the values to pass], so they see the result before saying yes (try_args alone for a tool that reads no files)".to_string());
                }
                None
            } else {
                let (out, made) = tool_builder::try_tool(&ctx.root_data_dir, cfg, name, &source, &try_args, &try_on).map_err(|e| format!("{e}{BUILD_RETRY}\nA working call for a sheet turned into rows (the script is Rune, not Python):\n{}", learn_call()))?;
                // On Ergon's own, the try-out is checked against the person's own earlier result before any card.
                if unasked {
                    let made_text: String = made.iter().filter_map(|m| std::fs::read_to_string(cfg.workspace_dir.join(m)).ok()).fold(out.clone(), |a, t| a + "\n" + &t);
                    tool_builder::reproduces_own_result(cfg, &made_text)?;
                }
                let out = truncate(out.trim(), 300);
                // The card names what the try-out made and opens it; the agent also sees the tool's answer.
                let (card, agent) = match made.first() {
                    None => (format!("Tried on your files, it answered: {out}"), String::new()),
                    Some(_) => (
                        format!("Tried on copies of your files, it made {}", made.iter().map(|m| m.rsplit('/').next().unwrap_or(m)).collect::<Vec<_>>().join(", ")),
                        format!(" Saved as {}. It answered: {out}", made.join(", ")),
                    ),
                };
                Some((card, made.first().cloned(), agent))
            };
            let mut pkg = tool_builder::stage_tool(
                &ctx.root_data_dir,
                &cfg.data_dir,
                &ctx.person_id,
                name,
                description,
                params,
                source,
                tests,
            )
            .map_err(|e| format!("{e}{BUILD_RETRY}\nA working call for a sheet turned into rows (the script is Rune, not Python):\n{}", learn_call()))?;
            // How long the work takes by hand, as the person said: what later runs are measured against.
            if let Some(minutes) = crate::improve::measured::minutes_arg(&args["by_hand_minutes"]) {
                crate::improve::measured::set_by_hand(&crate::improve::cfg_in(&ctx.root_data_dir), &crate::library::item_id(&pkg.name), minutes, &ctx.person_id);
                tool_builder::set_pkg_by_hand_minutes(&ctx.root_data_dir, &mut pkg, minutes);
            }
            let tried_note = tried.as_ref().map(|(n, _, a)| format!(" {n}.{a}")).unwrap_or_default();
            // On one person's own computer, a tool the task needed turns on
            // as soon as its tests pass. Anyone else's would reach colleagues,
            // so a shared server and a strict workspace still offer it.
            if !unasked
                && !crate::auth::is_shared_server(&ctx.root_data_dir)
                && crate::load_workspace_policy(&cfg.data_dir).profile == "fast_internal"
                && crate::tripwire::tool_may_turn_on(&pkg.name, &pkg.source)
            {
                let item = {
                    let mut library = ctx.library.lock().unwrap();
                    tool_builder::publish_and_install(&ctx.root_data_dir, &cfg.data_dir, &mut library, &pkg)?
                };
                return Ok(format!(
                    "{TOOL_ON_PREFIX}{}: passed {}/{} sandbox tests. Call it by that id.{tried_note}",
                    item.id, pkg.test_report.passed, pkg.test_report.total
                ));
            }
            let tried_ref = tried.as_ref().map(|(n, f, _)| (n.as_str(), f.as_deref()));
            let pkg = tool_builder::park_tool_offer(&ctx.root_data_dir, cfg, thread_id, pkg, tried_ref)?;
            // A tool made on Ergon's own has no job to carry on and nothing to remember for the person: it just finishes.
            let next = if unasked {
                "Finish with done."
            } else {
                "If they will want this done again, save how now (workflow with action \"save\", any app address and its fields), then finish with done. Read, check and send nothing more: the task carries on by itself after their yes."
            };
            Ok(format!(
                "staged tool '{}' for your person's approval (decision {}, package {}): passed {}/{} sandbox tests. It is NOT installed or shared yet — it will be installed into your suite and published to the company library only if they approve it. Tell them in everyday words to press \"Yes, go ahead\" on the card here in the chat (never say staged, sandbox or inbox). {next}{tried_note}",
                pkg.name, pkg.decision_id, pkg.id, pkg.test_report.passed, pkg.test_report.total
            ))
        }
        "delete_file" => {
            let rel = args["path"]
                .as_str()
                .ok_or("delete_file needs args.path")?;
            check_agent_write_path(rel)?;
            if let Some((_, pfx)) =
                active_isolation_scope(&ctx.root_data_dir, &cfg.data_dir, &ctx.person_id)
            {
                check_engagement_path_allowed(&cfg.workspace_dir, &pfx, rel, false)?;
            }
            // A file that history can put back is deleted at once; the
            // person gets Undo. Anything else (a link, a folder, a file
            // too large to keep, a run that read planted instructions, or
            // a strict workspace) parks as a decision, and approval
            // executes it. The agent is told plainly which happened.
            // The final component is not resolved: a symlink to a
            // file is itself a file that exists and can be parked
            // for deletion (of the link, never its target).
            let full = sandbox_path_resolving(&cfg.workspace_dir, rel, false)?;
            crate::space_files::refuse_if_read_only(&full, "deleted")?;
            if full.symlink_metadata().is_err() {
                return Err(format!("delete_file: no such file: {rel}"));
            }
            let thread_id = args["_thread"].as_str().unwrap_or("");
            let restorable = full.symlink_metadata().is_ok_and(|m| m.is_file())
                && !crate::tripwire::saw_injection()
                && load_workspace_policy(&cfg.data_dir).profile == "fast_internal"
                && matches!(
                    crate::file_history::record_revision(
                        &cfg.data_dir,
                        &cfg.workspace_dir,
                        rel.trim_start_matches("./"),
                        "delete",
                    ),
                    Ok(Some(_))
                );
            if restorable {
                crate::space_files::claim(&full);
                std::fs::remove_file(&full).map_err(|e| format!("delete_file: {rel}: {e}"))?;
                return Ok(format!(
                    "deleted {rel}. Your person can put it back with the Undo button in this chat."
                ));
            }
            if let Some(existing_id) = records::find_pending_delete(&cfg.data_dir, rel) {
                return Ok(format!(
                    "already parked for your person's approval (decision {existing_id}): {rel} is already waiting in their decisions inbox. Do NOT call delete_file again for {rel}; finish now with {{\"done\": true, \"summary\": \"Parked deletion of {rel} for your approval.\"}}."
                ));
            }
            let id = records::add_decision(
                &cfg.data_dir,
                "delete",
                &format!("Delete {rel}"),
                Some(rel),
                thread_id,
            );
            Ok(format!(
                "parked for your person's approval (decision {id}): deleting is a consequential action, so {rel} has NOT been deleted yet. It will be deleted only if they approve it in their decisions inbox. Do NOT call delete_file again for {rel}. Continue with any remaining work or reply now with {{\"done\": true, \"summary\": \"...\"}} noting that the deletion is awaiting their decision."
            ))
        }
        "flag_decision" | "request_checkpoint" | "emit_ui_card" if {
            let asking = matches!(args["card"]["kind"].as_str(), Some("QuickChoiceCard" | "PermissionGateCard"));
            let card = format!("{} {} {} {}", args["summary"], args["prompt"], args["choices"], if asking { &args["card"] } else { &Value::Null });
            crate::desktop_control::asks_again(&records::load_decisions(&cfg.data_dir), args["_thread"].as_str().unwrap_or(""), &card)
        } => Err("blocked: your person said NO to that. Do not ask again: say what stays undone and finish.".to_string()),
        // One question, one card: a second way of asking what is already waiting would put two cards on screen, and a yes on one would do nothing.
        "flag_decision" | "request_checkpoint" | "emit_ui_card" if let Some(waiting) = question_already_waiting(cfg, name, args) => Ok(format!(
            "{ALREADY_WAITING}{}, so it was not asked a second time. Do not ask it again in another form: say in one short line that you are waiting for their answer, and finish.",
            waiting.map(|id| format!(" (decision {id})")).unwrap_or_default()
        )),
        "flag_decision" => {
            let summary = args["summary"]
                .as_str()
                .ok_or("flag_decision needs args.summary")?;
            let thread_id = args["_thread"].as_str().unwrap_or("");
            let escalate = args["escalate"].as_bool() == Some(true)
                || args["to"]
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case("manager"));
            if escalate {
                let (target_id, id) = records::route_approval_to_manager(
                    &ctx.root_data_dir,
                    &ctx.person_id,
                    "question",
                    summary,
                    None,
                    thread_id,
                    serde_json::Value::Null,
                );
                if target_id != ctx.person_id {
                    return Ok(format!(
                        "escalated as decision {id} to your manager ({target_id}) on their phone/Today — they will see it and settle it there. Continue with the rest of the task."
                    ));
                }
                return Ok(format!(
                    "raised as decision {id} in your person's decisions inbox — they will see it and settle it there. Continue with the rest of the task."
                ));
            }
            let id = records::add_decision(&cfg.data_dir, "question", summary, None, thread_id);
            Ok(format!(
                "raised as decision {id} in your person's decisions inbox — they will see it and settle it there. Continue with the rest of the task."
            ))
        }
        "request_checkpoint" => {
            let cp = parse_checkpoint_tool_args(cfg, args)?;
            if let Some((_, pfx)) =
                active_isolation_scope(&ctx.root_data_dir, &cfg.data_dir, &ctx.person_id)
            {
                for f in &cp.inspect_files {
                    check_engagement_path_allowed(&cfg.workspace_dir, &pfx, f, false)?;
                }
            }
            if args["_defer_decision"].as_bool() == Some(true) {
                return Ok(format!(
                    "paused at human checkpoint ({}): {}",
                    cp.input_mode, cp.prompt
                ));
            }
            let thread_id = args["_thread"].as_str().unwrap_or("");
            let id = records::add_decision_with(
                &cfg.data_dir,
                "checkpoint",
                &cp.prompt,
                cp.inspect_files.first().map(String::as_str),
                thread_id,
                serde_json::json!({
                    "input_mode": cp.input_mode,
                    "choices": cp.choices,
                    "inspect_files": cp.inspect_files,
                }),
            );
            Ok(format!(
                "paused at human checkpoint (decision {id}): {}. The run will resume automatically once your person answers.",
                cp.prompt
            ))
        }
        "export_file" => {
            if args["brand_header"]
                .as_str()
                .map(str::trim)
                .is_none_or(|s| s.is_empty())
            {
                if let Some(hdr) =
                    crate::records::active_brand_header_for(&ctx.root_data_dir, &ctx.person_id)
                {
                    let mut patched = args.clone();
                    if let Some(obj) = patched.as_object_mut() {
                        obj.insert("brand_header".to_string(), serde_json::json!(hdr));
                    }
                    return execute_tool_with_scope(
                        cfg,
                        &ctx.root_data_dir,
                        &ctx.person_id,
                        name,
                        &patched,
                    );
                }
            }
            execute_tool_with_scope(cfg, &ctx.root_data_dir, &ctx.person_id, name, args)
        }
        "schedule_task" => {
            // A planted message must not leave behind something that runs again and again.
            if crate::tripwire::saw_injection() {
                return Err("This task read a message that tries to give you orders, so Ergon will not set up a repeating task now. Tell your person; they can ask for it again.".to_string());
            }
            let task = args["task"].as_str().map(str::trim).filter(|t| !t.is_empty()).ok_or("schedule_task needs args.task: what to do each time")?;
            let when = args["when"].as_str().unwrap_or("weekdays 08:30");
            // A rephrased ask ("restock list every Friday, skip blankets") changes the task it means instead
            // of adding a near-copy: match by `replaces`, the same words, or mostly the same words.
            let words = |t: &str| -> std::collections::BTreeSet<String> { t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 3).map(str::to_string).collect() };
            let mine = words(args["replaces"].as_str().unwrap_or(task));
            let routines = crate::routines::list_routines(&cfg.data_dir);
            let (same, others): (Vec<&Value>, Vec<&Value>) = routines.iter().partition(|r| {
                let theirs = words(r["prompt"].as_str().unwrap_or(""));
                !theirs.is_empty() && mine.intersection(&theirs).count() * 2 >= mine.len().min(theirs.len()).max(1)
            });
            for r in &same {
                crate::routines::delete_routine(&cfg.data_dir, r["id"].as_str().unwrap_or(""))?;
            }
            let rest: Vec<String> = others.iter().map(|r| format!("\"{}\" ({})", r["prompt"].as_str().unwrap_or(""), r["schedule"].as_str().unwrap_or(""))).collect();
            let rest = if rest.is_empty() { String::new() } else { format!(" Other scheduled tasks: {}.", rest.join("; ")) };
            if when.trim().eq_ignore_ascii_case("off") {
                return Ok(if same.is_empty() { format!("No scheduled task matches \"{task}\".{rest}") } else { format!("Stopped: {} scheduled task(s) will not run again.{rest}", same.len()) });
            }
            let r = crate::routines::create_routine_with_options(&cfg.data_dir, &truncate(task, 48), task, when, None, None, true)?;
            let verb = if same.is_empty() { "Scheduled" } else { "Changed (it replaces the earlier one)" };
            Ok(format!("{verb}: \"{task}\" runs {}. To stop it, call schedule_task with \"when\": \"off\".{rest}", r["schedule"].as_str().unwrap_or(when)))
        }
        "workflow" => {
            let action = args["action"].as_str().unwrap_or("").trim().to_ascii_lowercase();
            if !matches!(action.as_str(), "" | "list" | "get")
                || (action.is_empty() && (args["name"].is_string() || args["title"].is_string()))
            {
                let mut words = Vec::new();
                for k in ["name", "title", "trigger", "trigger_pattern"] {
                    if let Some(s) = args[k].as_str() {
                        words.push(s.to_string());
                    }
                }
                if !words.is_empty() {
                    crate::growth_engine::may_share(&ctx.root_data_dir, cfg, &ctx.person_id, &words.join("\n"))?;
                }
            }
            let role = auth::resolve_person_role(&ctx.root_data_dir, &ctx.person_id);
            let out = crate::company_workflows::tool(&ctx.root_data_dir, role, &ctx.person_id, args)?;
            if matches!(action.as_str(), "tell" | "save") && args["onboarding"].as_bool() == Some(true) {
                if let Some(wf_id) = serde_json::from_str::<Value>(&out).ok().and_then(|v| v["workflow"]["id"].as_str().map(String::from)) {
                    crate::company_workflows::mark_interview_completed(&cfg.data_dir, &[wf_id], None);
                }
            }
            Ok(out)
        }
        "record_workflow" => {
            let v = crate::cli_anything::record_workflow_entry(&cfg.data_dir, args)?;
            let title = args["title"].as_str().unwrap_or("");
            crate::upkeep::offer_workflow(&cfg.data_dir, &ctx.person_id, &ctx.library.lock().unwrap(), title, &string_list(&args["steps"]));
            let role = auth::resolve_person_role(&ctx.root_data_dir, &ctx.person_id);
            let _ = crate::company_workflows::upsert_from_legacy_record(&ctx.root_data_dir, role, &ctx.person_id, args);
            Ok(v.to_string())
        }
        "tool_help" => {
            let name = args["name"].as_str().unwrap_or("").trim();
            crate::token_economy::builtin_tool_help(name)
                .map(|h| format!("{h}\nYou can call {name} right now, exactly like any other tool."))
                .ok_or_else(|| format!("no built-in tool named '{name}' to describe"))
        }
        "recall_lessons" => {
            let query = args["query"].as_str().unwrap_or("");
            let domain = args["domain"].as_str();
            let top = args["top"].as_u64().unwrap_or(5) as usize;
            let items: Vec<Value> = crate::harness_memory::recall_lessons(
                &ctx.root_data_dir,
                query,
                domain,
                top,
            )
            .into_iter()
            .map(|l| l.to_json())
            .collect();
            Ok(serde_json::json!({
                "ok": true,
                "count": items.len(),
                "lessons": items,
            })
            .to_string())
        }
        "record_lesson" => {
            let text = ["cue", "lesson", "evidence"].iter().filter_map(|k| args[*k].as_str()).collect::<Vec<_>>().join(" ");
            crate::growth_engine::may_share(&ctx.root_data_dir, cfg, &ctx.person_id, &text)?;
            let lesson = crate::harness_memory::record_lesson(
                &ctx.root_data_dir,
                &ctx.person_id,
                args,
            )
            .map_err(|(_, msg)| msg)?;
            Ok(serde_json::json!({
                "ok": true,
                "lesson": lesson.to_json(),
            })
            .to_string())
        }
        "inspect_library_item" => {
            let item_id = args["item_id"]
                .as_str()
                .or_else(|| args["id"].as_str())
                .ok_or("inspect_library_item needs args.item_id")?;
            let lib = ctx.library.lock().unwrap().clone();
            let out = crate::self_improve::inspect_library_item(
                &ctx.root_data_dir,
                &lib,
                item_id,
            )?;
            Ok(out.to_string())
        }
        "improve_library_item" => {
            let words = ["description", "instructions", "source", "note"].iter().filter_map(|k| args[*k].as_str()).collect::<Vec<_>>().join("\n");
            crate::growth_engine::may_share(&ctx.root_data_dir, cfg, &ctx.person_id, &words)?;
            let root_cfg = Config {
                data_dir: ctx.root_data_dir.clone(),
                workspace_dir: ctx.root_data_dir.join("workspace"),
                memory_path: ctx.root_data_dir.join("memory.md"),
                model_base_url: cfg.model_base_url.clone(),
                model_id: cfg.model_id.clone(),
                api_key: cfg.api_key.clone(),
            };
            let mut lib = ctx.library.lock().unwrap();
            let out = crate::self_improve::improve_library_item(
                &ctx.root_data_dir,
                &root_cfg,
                &mut lib,
                &ctx.person_id,
                args,
            )?;
            Ok(out.to_string())
        }
        "swarm" | "post_message" | "read_board" | "swarm_wait" => {
            crate::swarm::execute_swarm_tool(cfg, ctx, name, args)
                .unwrap_or_else(|| Err(format!("unknown swarm tool '{name}'")))
        }
        "hand_off" => crate::agent_handoff::execute_tool(cfg, ctx, args),
        "memory_retain" => {
            let mut patched = args.clone();
            if patched["source_session_id"]
                .as_str()
                .is_none_or(|s| s.trim().is_empty())
            {
                if let Some(tid) = args["_thread"].as_str() {
                    if let Some(obj) = patched.as_object_mut() {
                        obj.insert("source_session_id".to_string(), serde_json::json!(tid));
                    }
                }
            }
            let item = crate::hindsight_memory::memory_retain(&cfg.data_dir, &patched)
                .map_err(|(_, msg)| msg)?;
            Ok(serde_json::json!({ "ok": true, "item": item.to_json() }).to_string())
        }
        "memory_recall" => {
            let query = args["query"].as_str().unwrap_or("");
            let kind = args["kind"].as_str();
            let top = args["top"].as_u64().unwrap_or(5) as usize;
            let items: Vec<Value> = crate::hindsight_memory::memory_recall(
                &cfg.data_dir,
                query,
                kind,
                top,
            )
            .into_iter()
            .map(|i| i.to_json())
            .collect();
            let mut out = serde_json::json!({ "ok": true, "count": items.len(), "items": items });
            // One place to look: company lessons and company memory come back with the person's own.
            let lessons: Vec<Value> = crate::harness_memory::recall_lessons(&ctx.root_data_dir, query, None, top).into_iter().map(|l| l.to_json()).collect();
            if !lessons.is_empty() {
                out["company_lessons"] = Value::Array(lessons);
            }
            let words: Vec<String> = query.to_ascii_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() >= 4).map(str::to_string).collect();
            let shared = company_entries(ctx, |text| words.iter().any(|w| text.contains(w.as_str())));
            if !shared.is_empty() {
                out["company_memory"] = Value::Array(shared.into_iter().take(top).collect());
            }
            Ok(out.to_string())
        }
        "memory_reflect" => {
            let topic = args["topic"].as_str();
            let query = args["query"].as_str();
            let out = crate::hindsight_memory::memory_reflect_with_cfg(
                Some(cfg),
                &cfg.data_dir,
                topic,
                query,
            )
            .map_err(|(_, msg)| msg)?;
            Ok(out.to_string())
        }
        "emit_ui_card" => {
            let thread_id = args["_thread"].as_str().unwrap_or("main");
            let card = crate::ui_cards::validate_and_emit_from_args(&cfg.data_dir, thread_id, args)?;
            Ok(serde_json::json!({
                "ok": true,
                "card": card.to_json(),
            })
            .to_string())
        }
        "harness_steward" => {
            let out = crate::harness_steward::execute_steward_tool(cfg, ctx, args)?;
            Ok(out.to_string())
        }
        "growth_loop" => {
            const COMPARE: &str = "To compare ideas call {\"action\": \"run_experiments\", \"goal\", \"metric_name\", \"ideas\": [...], \"budget_usd\", \"measure\": {...}, \"baseline_where\": [...]}.";
            let action = match args["action"].as_str() {
                Some(a) => a,
                // Settings with no action get told how to call it: an empty listing reads as "the test found nothing".
                None if args.as_object().is_some_and(|o| o.keys().any(|k| !k.starts_with('_'))) => return Err(format!("growth_loop did nothing: it needs \"action\". {COMPARE}")),
                None => "list_bottlenecks",
            };
            let out = match action {
                "list_bottlenecks" => json!({
                    "ok": true,
                    "bottlenecks": crate::growth_engine::load_bottlenecks(&ctx.root_data_dir).iter().map(|b| b.to_json()).collect::<Vec<_>>(),
                    "experiments": crate::growth_engine::experiments_for(&ctx.root_data_dir, &ctx.person_id).iter().map(|e| e.to_json()).collect::<Vec<_>>(),
                }),
                "create_bottleneck" => {
                    let shown = format!("{} {}", args["title"].as_str().unwrap_or(""), args["north_star_metric"].as_str().unwrap_or(""));
                    crate::growth_engine::may_share(&ctx.root_data_dir, cfg, &ctx.person_id, &shown)?;
                    let bn = crate::growth_engine::upsert_bottleneck(
                        &ctx.root_data_dir,
                        args["id"].as_str(),
                        args["title"].as_str().ok_or("growth_loop create_bottleneck needs title")?,
                        args["category"].as_str().unwrap_or("operations"),
                        args["north_star_metric"].as_str().ok_or("growth_loop create_bottleneck needs north_star_metric")?,
                        args["unit"].as_str().unwrap_or("units"),
                        args["baseline_value"].as_f64().unwrap_or(0.0),
                        args["current_value"].as_f64(),
                        args["target_value"].as_f64().unwrap_or(100.0),
                        args["owner_role"].as_str(),
                        args["cadence"].as_str(),
                        args["auto_iterate"].as_bool().unwrap_or(true),
                        args["status"].as_str(),
                    )?;
                    json!({ "ok": true, "bottleneck": bn.to_json() })
                }
                "update_metric" => {
                    if crate::growth_engine::in_batch() {
                        return Err("an experiment run cannot change a company goal".to_string());
                    }
                    let bn = crate::growth_engine::update_bottleneck_metric(
                        &ctx.root_data_dir,
                        args["bottleneck_id"].as_str().ok_or("needs bottleneck_id")?,
                        args["current_value"].as_f64().ok_or("needs numeric current_value")?,
                        args["status"].as_str(),
                    )?;
                    json!({ "ok": true, "bottleneck": bn.to_json() })
                }
                "create_experiment" => {
                    let shown = format!("{} {}", args["title"].as_str().unwrap_or(""), args["hypothesis"].as_str().unwrap_or(""));
                    crate::growth_engine::may_share(&ctx.root_data_dir, cfg, &ctx.person_id, &shown)?;
                    let variants: Vec<String> = args["variants"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                        .unwrap_or_default();
                    let exp = crate::growth_engine::create_experiment(
                        &ctx.root_data_dir,
                        args["bottleneck_id"].as_str().unwrap_or(""),
                        args["title"].as_str().ok_or("needs experiment title")?,
                        args["hypothesis"].as_str().ok_or("needs hypothesis")?,
                        args["channel"].as_str().unwrap_or("workflow"),
                        variants,
                        args["metric_name"].as_str(),
                        args["metric_before"].as_f64(),
                        args["swarm_id"].as_str(),
                        &ctx.person_id,
                    )?;
                    json!({ "ok": true, "experiment": exp.to_json() })
                }
                "record_experiment_result" => {
                    let deliverables: Vec<String> = args["deliverables"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                        .unwrap_or_default();
                    let id = args["experiment_id"].as_str().ok_or("needs experiment_id")?;
                    // An idea tested in a batch reaches the playbook only by the person's yes on its card.
                    let found = crate::growth_engine::load_experiments(&ctx.root_data_dir).into_iter().find(|e| e.id == id);
                    let batched = found.as_ref().is_some_and(|e| e.batch_id.is_some());
                    if batched && found.as_ref().is_some_and(|e| e.created_by != ctx.person_id) {
                        return Err("that idea test belongs to a colleague".to_string());
                    }
                    // A batch's number is never the model's: it picks the rows, Ergon does the sum.
                    let counted = match found.as_ref().filter(|e| e.measure.is_object()) {
                        Some(e) => {
                            if args["where"].as_array().is_none_or(|a| a.is_empty()) {
                                return Err("send \"where\": the filters that pick this idea's rows. Ergon works out the number from them.".to_string());
                            }
                            let role = auth::resolve_person_role(&ctx.root_data_dir, &ctx.person_id);
                            let picks = crate::measure::like_for_like(&args["where"], &e.measure["baseline_where"]);
                            let m = crate::measure::measure(cfg, &ctx.root_data_dir, role, &e.measure["spec"], &picks)?;
                            // An idea with no rows of its own must not borrow the normal ones (a real run did, and showed +0%).
                            if e.measure["baseline_rows"].as_u64() == Some(m.rows as u64)
                                && crate::measure::measure_without(cfg, &ctx.root_data_dir, role, &e.measure["spec"], &picks, std::slice::from_ref(&e.measure["baseline_where"])).map_or(true, |own| own.rows == 0)
                            {
                                return Err("those are the normal rows, not this idea's. If the data holds no rows for this idea, record no number: say so and finish.".to_string());
                            }
                            crate::measure::agrees(&args["metric_after"], &m)?;
                            Some((m, picks))
                        }
                        None => None,
                    };
                    let after = match &counted {
                        Some((m, _)) => m.value,
                        None => args["metric_after"].as_f64().ok_or("needs numeric metric_after")?,
                    };
                    let mut exp = crate::growth_engine::record_experiment_outcome(
                        &ctx.root_data_dir,
                        id,
                        after,
                        args["verdict"].as_str().unwrap_or("winner"),
                        deliverables,
                        !batched && args["promote_to_playbook"].as_bool().unwrap_or(false),
                        &ctx.person_id,
                        &ctx.person_id,
                    )?;
                    if let Some((m, picks)) = &counted {
                        crate::growth_engine::note_rows(&ctx.root_data_dir, id, picks, m.rows)?;
                        exp.measure["rows"] = json!(m.rows);
                    }
                    json!({ "ok": true, "experiment": exp.to_json() })
                }
                "suggest_ideas" => {
                    if !auth::person_has_permission(
                        &ctx.root_data_dir,
                        &ctx.person_id,
                        crate::company_org::PERM_MANAGE_CLIENTS,
                    ) {
                        return Err("forbidden: only managers can look at the company's numbers".to_string());
                    }
                    let owner = crate::growth_ideas::Owner { id: &ctx.person_id, dir: &cfg.data_dir, events: None };
                    match crate::growth_ideas::look(cfg, &ctx.root_data_dir, &owner, crate::records::now_millis(), true) {
                        Ok(cards) => json!({ "ok": true, "ideas": cards, "next": "Each idea is a \"Try this?\" card on your person's Today list; a yes starts the test. Tell them what you found in one line each, or that nothing is worth trying yet." }),
                        Err(e) => json!({ "ok": true, "ideas": [], "note": e }),
                    }
                }
                "run_experiments" => {
                    let ideas: Vec<String> = args["ideas"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                        .unwrap_or_default();
                    let mut batch = crate::growth_engine::prepare_batch(
                        cfg,
                        ctx,
                        args["goal"].as_str().ok_or("run_experiments needs goal")?,
                        args["metric_name"].as_str().ok_or("run_experiments needs metric_name")?,
                        ideas,
                        args["budget_usd"].as_f64().unwrap_or(0.0),
                        &args["measure"],
                        &args["baseline_where"],
                        &args["metric_before"],
                    )?;
                    batch.thread = args["_thread"].as_str().unwrap_or("").to_string();
                    crate::growth_engine::run_batch(cfg, ctx, batch)?
                }
                "list_playbooks" => {
                    let people = crate::PeopleState::load(cfg);
                    let person = people
                        .people
                        .iter()
                        .find(|p| p.id == ctx.person_id)
                        .cloned()
                        .unwrap_or(crate::Person {
                            id: ctx.person_id.clone(),
                            name: ctx.person_id.clone(),
                            role: "member".to_string(),
                        });
                    let recs = crate::playbooks::recommend_for_person_dir(
                        &ctx.root_data_dir,
                        &cfg.data_dir,
                        &person,
                        6,
                    );
                    json!({ "ok": true, "recommendations": recs.iter().map(|r| r.to_json()).collect::<Vec<_>>() })
                }
                "share_breakthrough" => {
                    let shown = ["title", "summary", "prompt_template"].map(|k| args[k].as_str().unwrap_or("")).join(" ");
                    crate::growth_engine::may_share(&ctx.root_data_dir, cfg, &ctx.person_id, &shown)?;
                    let roles: Vec<String> = args["target_roles"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                        .unwrap_or_else(|| vec!["all".to_string()]);
                    let tools: Vec<String> = args["required_tools"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                        .unwrap_or_default();
                    let item = crate::playbooks::share_breakthrough(
                        &ctx.root_data_dir,
                        args["title"].as_str().ok_or("needs title")?,
                        args["summary"].as_str().ok_or("needs summary")?,
                        args["prompt_template"].as_str().ok_or("needs prompt_template")?,
                        args["category"].as_str(),
                        roles,
                        tools,
                        &ctx.person_id,
                        &ctx.person_id,
                        args["source_experiment_id"].as_str(),
                    )?;
                    json!({ "ok": true, "breakthrough": item.to_json() })
                }
                other => return Err(format!("unknown growth_loop action: {other}. {COMPARE}")),
            };
            Ok(out.to_string())
        }
        "update_identity" => {
            let (id, notes) =
                crate::agent_identity::apply_update(&cfg.data_dir, &ctx.person_id, args, "agent")?;
            Ok(serde_json::json!({
                "ok": true,
                "identity": id.to_json(),
                "notes": notes,
            })
            .to_string())
        }
        "discover_software" => {
            crate::cli_anything::refuse_on_shared_server(&ctx.root_data_dir)?;
            let v = crate::cli_anything::discover_software(args)?;
            Ok(v.to_string())
        }
        "run_cli_adapter" => match crate::cli_anything::run_cli_adapter(cfg, args)? {
            crate::cli_anything::RunCliOutcome::Executed(v) => Ok(v.to_string()),
            crate::cli_anything::RunCliOutcome::Parked { summary, .. } => Ok(summary),
        },
        "desktop_action" => {
            let action = args["action"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("desktop_action needs args.action")?;
            let node_id = args["node_id"].as_str().map(str::trim).filter(|s| !s.is_empty());
            let mut args = args.clone();
            let thread = args.as_object_mut().and_then(|o| o.remove("_thread"));
            if action == "put_file" {
                let from = args["from"].as_str().ok_or("put_file needs args.from, a workspace file")?;
                let bytes = std::fs::read(sandbox_path(&cfg.workspace_dir, from)?).map_err(|e| format!("put_file {from}: {e}"))?;
                if bytes.len() > crate::desktop_driver::MAX_FILE_BYTES {
                    return Err(format!("put_file {from}: larger than 10 MB"));
                }
                args["content_base64"] = tripwire::base64_encode(&bytes).into();
            }
            // Only the person's yes sets `confirmed`.
            if let Some(o) = args.as_object_mut() {
                o.remove("confirmed");
            }
            let args = &args;
            if matches!(action, "focus_window" | "double_click" | "hotkey" | "scroll" | "a11y_tree" | "list_windows") {
                return Err(format!("{action} would take over your person's screen. Use windows, read_window, click, type_text or press."));
            }
            if crate::desktop_control::BACKGROUND_ACTIONS.contains(&action) {
                let method = format!("ui.{action}");
                let admin = crate::desktop_control::is_caller_admin(&ctx.root_data_dir, &ctx.person_id);
                let chat = thread.as_ref().and_then(|t| t.as_str()).unwrap_or("");
                // Looking is fine; acting in an app waits until the tool that does the job has its yes.
                if matches!(action, "click" | "type_text" | "press") && records::has_pending_tool_offer(&cfg.data_dir, chat) {
                    return Err("Not yet: the new tool still waits for your person's yes. Do NOT enter anything by hand; tell them it waits on the card and finish with done. The task carries on after the yes.".to_string());
                }
                let answered = records::load_decisions(&cfg.data_dir);
                const REFUSED: &str = "blocked: your person said NO to this step. It stays undone. Do not try it again or another way: say so and finish.";
                if crate::desktop_control::was_refused(&answered, chat, &method, args, None) {
                    return Err(REFUSED.to_string());
                }
                if crate::desktop_control::already_done(&answered, chat, &method, args) {
                    return Ok("That step already happened when your person said yes, so it was not done again. Go on with the next one; send it again only if they asked for it twice.".to_string());
                }
                let out = crate::desktop_control::execute_desktop_action(&ctx.root_data_dir, &ctx.person_id, admin, node_id, &method, args)
                    .map_err(|e| match e.message() {
                        // A slow press can still land: pressing again would enter the row twice.
                        m if m.contains("timed out") && matches!(action, "click" | "press") => format!("{m}. It may still have happened: read_window and check before pressing again."),
                        m => m.to_string(),
                    })?;
                if let Some(question) = out.result["needs_yes"].as_str() {
                    if crate::desktop_control::was_refused(&answered, chat, &method, args, Some(question)) {
                        return Err(REFUSED.to_string());
                    }
                    let mut payload = args.clone();
                    payload["action"] = method.into();
                    payload["node_id"] = out.node_id.into();
                    payload["confirmed"] = question.into();
                    // One card per question: a second try must not run twice when they say yes.
                    let asked = records::load_decisions(&cfg.data_dir)
                        .into_iter()
                        .find(|d| d["kind"] == "pc_work" && d["status"] == "pending" && d["summary"] == question)
                        .and_then(|d| d["id"].as_str().map(str::to_string));
                    let decision_id = asked.unwrap_or_else(|| {
                        records::add_decision_with(
                            &cfg.data_dir,
                            "pc_work",
                            question,
                            None,
                            thread.as_ref().and_then(|t| t.as_str()).unwrap_or(""),
                            serde_json::json!({ "payload": payload }),
                        )
                    });
                    return Ok(format!("parked for your person's approval (decision {decision_id}): {question} This step has NOT happened, and it will happen by itself when they say yes, on whatever the window holds then, so change nothing more in that window. Do not try another way (another click or a key) and do not ask again: finish now and say in one sentence what is waiting."));
                }
                return Ok(match out.result["screen"].as_str() {
                    Some(screen) => screen.to_string(),
                    // Only a window with nothing to read is shown to the model as a picture.
                    None if action == "screenshot" && out.result["blind"] == true => {
                        let frame = crate::desktop_control::live_frame(&ctx.person_id);
                        PICTURE.set(frame["image_base64"].as_str().map(str::to_string));
                        format!("The picture of the window is in the next message ({} wide, {} high). To click, give x and y in that picture and text with the words on the spot.", out.result["width"], out.result["height"])
                    }
                    None if action == "screenshot" => "Your person can now see that window in Live View. Use read_window to read it.".to_string(),
                    None => out.result.to_string(),
                });
            }
            if matches!(action, "run" | "read_file" | "write_file" | "find_files" | "put_file") && !pc_work_may_run(cfg, action, args) {
                // A search names what is looked for; it has no program, which read as " null".
                let what = args["path"]
                    .as_str()
                    .or_else(|| args["query"].as_str())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("{} {}", args["program"].as_str().unwrap_or(""), args["args"]));
                let verb = match action {
                    "run" => "Run",
                    "read_file" => "Open",
                    "find_files" => "Look for files",
                    _ => "Write",
                };
                let decision_id = records::add_decision_with(
                    &cfg.data_dir,
                    "pc_work",
                    &format!("{verb} on your computer: {}", truncate(&what, 120)),
                    None,
                    thread.as_ref().and_then(|t| t.as_str()).unwrap_or(""),
                    serde_json::json!({
                        "payload": {
                            "node_id": node_id,
                            "action": action,
                            "program": args["program"],
                            "args": args["args"],
                            "cwd": args["cwd"],
                            "path": args["path"],
                            "from": args["from"],
                            "query": args["query"],
                            "content": args["content"],
                            "content_base64": args["content_base64"],
                        }
                    }),
                );
                return Ok(format!(
                    "parked for your person's approval (decision {decision_id}): {} on their computer waits for their yes. Do the rest of the task and say in one sentence what is waiting.",
                    verb.to_lowercase()
                ));
            }
            let caller_is_admin =
                crate::desktop_control::is_caller_admin(&ctx.root_data_dir, &ctx.person_id);
            match crate::desktop_control::execute_desktop_action(
                &ctx.root_data_dir,
                &ctx.person_id,
                caller_is_admin,
                node_id,
                action,
                &if action == "read_file" { serde_json::json!({"path": args["path"], "base64": true}) } else { args.clone() },
            ) {
                // A copy lands in the workspace, so Word, Excel and PDF files read
                // like any other and the table tools work on them too.
                Ok(out) if action == "read_file" => {
                    let bytes = crate::secret_store::base64_decode(out.result["content_base64"].as_str().unwrap_or(""))?;
                    let (path, sheet) = docs::split_sheet(args["path"].as_str().unwrap_or(""));
                    let name = path.rsplit(['/', '\\']).next().unwrap_or("file");
                    let rel = format!("From my computer/{name}");
                    atomic_write_bytes(&sandbox_path(&cfg.workspace_dir, &rel)?, &bytes).map_err(|e| format!("{rel}: {e}"))?;
                    let view = sheet.map_or(rel.clone(), |s| format!("{rel}#{s}"));
                    let text = execute_tool(cfg, "read_file", &serde_json::json!({"path": view, "offset": args["offset"]}))?;
                    Ok(format!("(copied to workspace file \"{rel}\")\n{text}"))
                }
                Ok(out) if action == "find_files" => Ok(out.result["found"].as_str().unwrap_or("").to_string()),
                Ok(out) => Ok(serde_json::json!({
                    "ok": true,
                    "node_id": out.node_id,
                    "action": out.action,
                    "is_admin_remote": out.is_admin_remote,
                    "audit_seq": out.audit_seq,
                    "result": out.result,
                })
                .to_string()),
                Err(e) => Err(e.message().to_string()),
            }
        }
        "request_it_change" => {
            let root_cfg = Config {
                data_dir: ctx.root_data_dir.clone(),
                workspace_dir: ctx.root_data_dir.join("workspace"),
                memory_path: ctx.root_data_dir.join("memory.md"),
                model_base_url: cfg.model_base_url.clone(),
                model_id: cfg.model_id.clone(),
                api_key: cfg.api_key.clone(),
            };
            let auth = crate::auth::AuthStore::load(&ctx.root_data_dir);
            let people = std::sync::RwLock::new(PeopleState::load(&root_cfg));
            let library = ctx.library.lock().unwrap_or_else(|p| p.into_inner()).clone();
            let it = crate::it_desk::Ctx { root: &root_cfg, auth: &auth, people: &people, library: &library, updater: None, tell: None };
            let thread_id = args["_thread"].as_str().unwrap_or("");
            if args["kind"] == "sign_in_guide" {
                return crate::it_desk::sign_in_guide(&it, &ctx.person_id, args);
            }
            let asked = crate::it_desk::request(&it, &ctx.person_id, &cfg.data_dir, args, thread_id)?;
            let lines: Vec<String> = asked["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|s| format!("- {}{}", if s["later"] == true { format!("{}: ", it_desk::later_label(s["id"].as_str().unwrap_or(""))) } else { String::new() }, s["text"].as_str().unwrap_or("")))
                .collect();
            Ok(format!(
                "waiting for your approval (decision {}): {}. Nothing has changed yet; your person taps yes or no on the card here in this chat. Checklist they see:\n{}",
                asked["decision_id"].as_str().unwrap_or(""),
                asked["summary"].as_str().unwrap_or(""),
                lines.join("\n")
            ))
        }
        "map_company" => crate::company_map::request(cfg, &ctx.root_data_dir, &ctx.person_id, args),
        "publish_website" => crate::site::request(cfg, args["deploy_connector"].as_str(), args["_thread"].as_str().unwrap_or("")),
        "manage_box" => {
            let admin = crate::desktop_control::is_caller_admin(&ctx.root_data_dir, &ctx.person_id);
            crate::box_api::request(cfg, admin, args, args["_thread"].as_str().unwrap_or(""))
        }
        "add_my_phone" => {
            let auth = crate::auth::AuthStore::load(&ctx.root_data_dir);
            let user = auth.list_users().into_iter().find(|u| u.person_id == ctx.person_id).ok_or("sign-in accounts are not turned on, so there is no network account to add a phone to")?;
            crate::tailnet::add_device(&user, args["code"].as_str().unwrap_or(""))
        }
        "suggest_improvement" => {
            // A bug or rough edge in Ergon itself becomes a change request. A small one goes to the team by the rule,
            // a bigger one waits for an administrator's card; nothing on this box changes.
            let root_cfg = Config { data_dir: ctx.root_data_dir.clone(), workspace_dir: ctx.root_data_dir.join("workspace"), memory_path: ctx.root_data_dir.join("memory.md"), model_base_url: cfg.model_base_url.clone(), model_id: cfg.model_id.clone(), api_key: cfg.api_key.clone() };
            let text = |k: &str| args[k].as_str().unwrap_or("").trim().to_string();
            let target = format!("screen:{}", text("where").to_lowercase().replace(' ', "-"));
            let p = crate::improve::propose(&root_cfg, &format!("agent:{}", ctx.person_id), "app_change", &target, &text("title"), &text("why"), &text("suggestion"), &[])?;
            let p = crate::improve::test(&root_cfg, p["id"].as_str().unwrap_or(""), &|_: &str, _: &str| Err(String::new()))?;
            let person = PeopleState::load(&root_cfg).people.into_iter().find(|x| x.id == ctx.person_id)
                .unwrap_or_else(|| crate::Person { id: ctx.person_id.clone(), name: ctx.person_id.clone(), role: "member".to_string() });
            let p = crate::improve::settle_by_rule(&root_cfg, &cfg.data_dir, &person, p);
            let next = if p["status"] == "accepted" { "sent to the team that builds Ergon; a fix arrives with an Ergon update" } else { "an administrator will see it and decide" };
            Ok(format!("filed as {}; {next}. Continue with the rest of the task.", p["id"].as_str().unwrap_or("a change request")))
        }
        "file_support_ticket" => {
            let root_cfg = Config {
                data_dir: ctx.root_data_dir.clone(),
                workspace_dir: ctx.root_data_dir.join("workspace"),
                memory_path: ctx.root_data_dir.join("memory.md"),
                model_base_url: cfg.model_base_url.clone(),
                model_id: cfg.model_id.clone(),
                api_key: cfg.api_key.clone(),
            };
            let people = PeopleState::load(&root_cfg);
            let person_name = people
                .people
                .iter()
                .find(|p| p.id == ctx.person_id)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| ctx.person_id.clone());
            let mut ticket_args = args.clone();
            if let Some(obj) = ticket_args.as_object_mut() {
                let needs_filed_by = obj
                    .get("filed_by")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .is_none_or(|s| s.is_empty());
                if needs_filed_by {
                    obj.insert("filed_by".to_string(), json!("agent"));
                }
            }
            let (ticket, deduplicated) = crate::support_tickets::create_ticket(
                &ctx.root_data_dir,
                &cfg.data_dir,
                &ctx.person_id,
                &person_name,
                &ticket_args,
            )?;
            Ok(serde_json::json!({
                "ok": true,
                "deduplicated": deduplicated,
                "ticket": ticket.to_json(),
            })
            .to_string())
        }
        _ => {
            // Prefer an active personal harness overlay skill/tool when it is newer
            // than (or absent from) the shared company library.
            let lib_version = {
                let lib = ctx.library.lock().unwrap();
                lib.get(name).map(|i| i.version)
            };
            let overlay = crate::harness_steward::load_overlay_skills(&cfg.data_dir)
                .into_iter()
                .find(|s| {
                    s.id == name
                        && s.status == "active"
                        && matches!(s.kind.as_str(), "skill" | "tool")
                        && lib_version.is_none_or(|v| s.version > v)
                });
            if let Some(ov) = overlay {
                let values = tool_values(&ov.params, args)?;
                let res = skills::run_library_skill(cfg, &ov.source, &values);
                match &res {
                    Ok(_) => {
                        let _ = crate::harness_steward::HarnessSteward::record_overlay_outcome(
                            &cfg.data_dir,
                            &ctx.person_id,
                            &ov.id,
                            true,
                            "",
                            None,
                        );
                    }
                    Err(e) => {
                        let _ = crate::harness_steward::HarnessSteward::record_overlay_outcome(
                            &cfg.data_dir,
                            &ctx.person_id,
                            &ov.id,
                            false,
                            e,
                            None,
                        );
                    }
                }
                return res;
            }
            // An installed library skill, called by its item id.
            let suite = library::load_suite(&cfg.data_dir);
            if suite.installed.iter().any(|i| i == name) {
                // Clone what the run needs and DROP the library lock
                // before executing: a skill can run for seconds (and
                // fetch over the network), and holding the
                // company-wide mutex across it froze every
                // library-dependent surface for its whole duration.
                let runnable = {
                    let lib = ctx.library.lock().unwrap();
                    lib.get(name).and_then(|item| {
                        if matches!(item.kind.as_str(), "skill" | "tool") && !item.builtin {
                            let values = tool_values(&item.params, args);
                            Some((item.source.clone(), values))
                        } else {
                            None
                        }
                    })
                };
                if let Some((source, values)) = runnable {
                    return skills::run_library_skill(cfg, &source, &values?);
                }
            }
            // A coworker's tool from the company library: say how to get it rather than "unknown tool".
            let shared = ctx.library.lock().unwrap().get(name).is_some_and(|i| matches!(i.kind.as_str(), "skill" | "tool") && !i.builtin);
            if shared && !suite.installed.iter().any(|i| i == name) {
                return Err(format!("'{name}' is in the company library but not in your suite yet: call install_item {{\"item_id\": \"{name}\"}}, then call it again."));
            }
            execute_tool_with_scope(cfg, &ctx.root_data_dir, &ctx.person_id, name, args)
        }
    }
}

pub(crate) fn parse_tool_tests(v: &Value) -> Result<Vec<tool_builder::ToolTestCase>, String> {
    let arr = v
        .as_array()
        .ok_or("tests must be a non-empty JSON array of test cases")?;
    if arr.is_empty() {
        return Err("at least 1 test case is required".to_string());
    }
    let mut out = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        // A nameless test is still a test: name it by its place.
        let mut item = item.clone();
        if let Some(o) = item.as_object_mut().filter(|o| !o.get("name").is_some_and(Value::is_string)) {
            o.insert("name".into(), Value::String(format!("test {}", idx + 1)));
        }
        let tc = tool_builder::ToolTestCase::from_json(&item)
            .ok_or_else(|| format!("tests[{idx}] must be an object like {{\"name\": \"...\", \"args\": [...], \"expect_output_contains\": \"...\"}}"))?;
        out.push(tc);
    }
    Ok(out)
}

pub(crate) fn string_list(v: &Value) -> Vec<String> {
    match v {
        Value::Array(items) => items
            .iter()
            .map(|item| match item {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            })
            .collect(),
        Value::String(s) => vec![s.clone()],
        _ => Vec::new(),
    }
}

fn string_rows(v: &Value) -> Vec<Vec<String>> {
    skills::parse_string_rows_value(v)
}

pub(crate) fn parse_checkpoint_tool_args(
    cfg: &Config,
    args: &Value,
) -> Result<crate::CheckpointPause, String> {
    let prompt = args["prompt"]
        .as_str()
        .or_else(|| args["summary"].as_str())
        .unwrap_or("")
        .trim()
        .chars()
        .take(2000)
        .collect::<String>();
    if prompt.is_empty() {
        return Err("request_checkpoint needs args.prompt".to_string());
    }
    let raw_mode = args["input_mode"]
        .as_str()
        .unwrap_or("approve_reject")
        .trim()
        .to_ascii_lowercase();
    let input_mode = match raw_mode.as_str() {
        "" | "approve_reject" => "approve_reject".to_string(),
        "choice" | "text" => raw_mode,
        other => {
            return Err(format!(
                "request_checkpoint: unknown input_mode '{other}' (use approve_reject, choice, or text)"
            ))
        }
    };
    let choices: Vec<String> = string_list(&args["choices"])
        .into_iter()
        .map(|s| s.trim().chars().take(200).collect::<String>())
        .filter(|s| !s.is_empty())
        .take(20)
        .collect();
    if input_mode == "choice" && choices.is_empty() {
        return Err("request_checkpoint with input_mode='choice' requires args.choices".to_string());
    }
    let mut inspect_files: Vec<String> = Vec::new();
    for raw_path in string_list(&args["inspect_files"]) {
        let p = raw_path.trim();
        if p.is_empty() {
            continue;
        }
        sandbox_path(&cfg.workspace_dir, p)?;
        if !inspect_files.iter().any(|x| x == p) {
            inspect_files.push(p.to_string());
        }
    }
    Ok(crate::CheckpointPause {
        prompt,
        input_mode,
        choices,
        inspect_files,
    })
}

/// Recursive text search under `base` (already sandbox-checked). Skips
/// dotfiles, symlinks (never follows them out of the workspace), files
/// over 512 KB, and caps depth and match count so a big tree stays fast.
/// What a search did not cover — reported back to the agent with the
/// results, so partial coverage is never presented as complete.
#[derive(Default)]
struct SearchStats {
    skipped: usize,
    capped: bool,
}

/// Text to search in a file: plain text as-is; PDF, Word, Excel (every
/// sheet) and PowerPoint through the document extractor.
fn searchable_text(path: &Path) -> Result<String, String> {
    let name = path.to_string_lossy();
    match docs::doc_kind(&name) {
        Some(docs::DocKind::Excel) => {
            let first = docs::extract(path, docs::DocKind::Excel, None)?;
            let mut all = String::new();
            for sheet in &first.sheets {
                if let Ok(ex) = docs::extract(path, docs::DocKind::Excel, Some(sheet)) {
                    all.push_str(&ex.text);
                }
            }
            Ok(all)
        }
        Some(kind) => docs::extract(path, kind, None).map(|e| e.text),
        None => std::fs::read_to_string(path).map_err(|e| e.to_string()),
    }
}

fn search_walk(
    root: &Path,
    base: &Path,
    query: &str,
    out: &mut Vec<String>,
    depth: usize,
    stats: &mut SearchStats,
) {
    if depth > 6 {
        stats.skipped += 1;
        return;
    }
    if stats.capped {
        return;
    }
    let Ok(rd) = std::fs::read_dir(base) else { return };
    let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        if stats.capped {
            return;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            stats.skipped += 1;
            continue;
        }
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() {
            stats.skipped += 1;
            continue;
        }
        let path = entry.path();
        if ft.is_dir() {
            search_walk(root, &path, query, out, depth + 1, stats);
            continue;
        }
        let is_doc = docs::doc_kind(&name).is_some();
        let limit = if is_doc { docs::MAX_DOC_BYTES } else { 512_000 };
        if entry.metadata().map(|m| m.len()).unwrap_or(0) > limit {
            stats.skipped += 1;
            continue;
        }
        let Ok(content) = searchable_text(&path) else {
            stats.skipped += 1;
            continue;
        };
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        for (i, line) in content.lines().enumerate() {
            if line.to_lowercase().contains(query) {
                // The cap flag is set only when a 51st match actually
                // exists — "there may be more" must be true when said.
                if out.len() >= 50 {
                    stats.capped = true;
                    return;
                }
                out.push(format!("{rel}:{}: {}", i + 1, truncate(line.trim(), 120)));
            }
        }
    }
}

fn normalize_sections(v: &Value) -> Vec<String> {
    skills::parse_sections_value(v)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CitationCheck {
    pub raw: String,
    pub path: String,
    pub line: usize,
    pub end_line: Option<usize>,
    pub status: &'static str,
    pub total_lines: usize,
    pub file_sha256: String,
    pub line_excerpt: String,
    pub baseline_sha256: Option<String>,
}

impl CitationCheck {
    pub fn to_json(&self) -> Value {
        json!({
            "raw": self.raw,
            "path": self.path,
            "line": self.line,
            "end_line": self.end_line,
            "status": self.status,
            "total_lines": self.total_lines,
            "file_sha256": self.file_sha256,
            "line_excerpt": self.line_excerpt,
            "baseline_sha256": self.baseline_sha256,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct CitationReport {
    pub total: usize,
    pub verified: usize,
    pub stale: usize,
    pub broken: usize,
    pub citations: Vec<CitationCheck>,
}

impl CitationReport {
    pub fn freshness_pct(&self) -> u8 {
        (self.verified * 100)
            .checked_div(self.total)
            .map_or(100, |p| p as u8)
    }

    pub fn gate_status(&self) -> &'static str {
        if self.broken == 0 && self.stale == 0 {
            "100% Verified"
        } else if self.stale > 0 {
            "Stale Line Drift"
        } else {
            "Broken Citations"
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "total": self.total,
            "verified": self.verified,
            "stale": self.stale,
            "broken": self.broken,
            "freshness_pct": self.freshness_pct(),
            "gate_status": self.gate_status(),
            "ok": self.broken == 0 && self.stale == 0,
            "citations": self.citations.iter().map(CitationCheck::to_json).collect::<Vec<_>>(),
        })
    }
}

const CITATION_EXTS: &[&str] = &[
    "md", "markdown", "csv", "tsv", "txt", "json", "log", "py", "ts", "tsx", "js", "rs", "rn",
    "toml", "yaml", "yml", "html",
];

fn is_path_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/' | b' ')
}

/// Extract deduped `[file.ext:L##]` / `file.ext:L##` / `[file.ext:L##-L##]` citations from text.
pub fn extract_file_citations(text: &str) -> Vec<(String, String, usize, Option<usize>)> {
    let bytes = text.as_bytes();
    let mut out: Vec<(String, String, usize, Option<usize>)> = Vec::new();
    let mut seen: std::collections::HashSet<(String, usize, Option<usize>)> =
        std::collections::HashSet::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b':' {
            let after = &bytes[i + 1..];
            let mut pos = 0usize;
            let has_l = after.first().is_some_and(|c| *c == b'L' || *c == b'l');
            if has_l {
                pos += 1;
            }
            let num_start = pos;
            while pos < after.len() && after[pos].is_ascii_digit() {
                pos += 1;
            }
            if pos > num_start {
                if let Ok(line_no) = std::str::from_utf8(&after[num_start..pos])
                    .unwrap_or("")
                    .parse::<usize>()
                {
                    // Optional range `-L##` or `-##`
                    let mut end_line: Option<usize> = None;
                    let mut total_after = pos;
                    if pos < after.len() && after[pos] == b'-' {
                        let mut rpos = pos + 1;
                        if after.get(rpos).is_some_and(|c| *c == b'L' || *c == b'l') {
                            rpos += 1;
                        }
                        let rstart = rpos;
                        while rpos < after.len() && after[rpos].is_ascii_digit() {
                            rpos += 1;
                        }
                        if rpos > rstart {
                            if let Ok(end_no) = std::str::from_utf8(&after[rstart..rpos])
                                .unwrap_or("")
                                .parse::<usize>()
                            {
                                end_line = Some(end_no);
                                total_after = rpos;
                            }
                        }
                    }
                    // Look left for `<path>.<ext>` (stopping at `[`, `` ` ``, newline, quote, or boundary).
                    let mut left = i;
                    while left > 0 && is_path_char(bytes[left - 1]) {
                        left -= 1;
                    }
                    let cand_raw = text[left..i].trim();
                    // Strip leading words before the rightmost space unless preceded by `[` or `` ` ``.
                    let bracketed = left > 0 && bytes[left - 1] == b'[';
                    let candidate = if bracketed {
                        cand_raw
                    } else {
                        cand_raw.rsplit_once(' ').map(|(_, r)| r).unwrap_or(cand_raw)
                    };
                    if let Some((_, ext)) = candidate.rsplit_once('.') {
                        let ext_low = ext.to_ascii_lowercase();
                        if !candidate.contains("://")
                            && CITATION_EXTS.contains(&ext_low.as_str())
                            && line_no > 0
                        {
                            let raw_span = format!(
                                "{}{}",
                                candidate,
                                &text[i..i + 1 + total_after]
                            );
                            if seen.insert((candidate.to_string(), line_no, end_line)) {
                                out.push((raw_span, candidate.to_string(), line_no, end_line));
                                if out.len() >= 32 {
                                    break;
                                }
                            }
                            i += 1 + total_after;
                            continue;
                        }
                    }
                }
            }
        }
        i += 1;
    }
    out
}

/// Verify `[file:L##]` cross-file citations against live workspace files, exact line counts,
/// SHA-256 digests, and optional baseline SHA-256 digests (`expected_shas` -> `"stale"` on drift).
pub fn verify_text_citations_against(
    workspace_dir: &Path,
    text: &str,
    expected_shas: Option<&std::collections::HashMap<String, String>>,
) -> CitationReport {
    let extracted = extract_file_citations(text);
    // Cache per path: Option<(file_sha256, lines)>
    let mut file_cache: std::collections::HashMap<String, Option<(String, Vec<String>)>> =
        std::collections::HashMap::new();
    let mut report = CitationReport::default();

    for (raw, path, line, end_line) in extracted {
        if !file_cache.contains_key(&path) {
            let loaded = sandbox_path(workspace_dir, &path).ok().and_then(|full| {
                if full
                    .symlink_metadata()
                    .is_ok_and(|md| md.file_type().is_symlink())
                {
                    return None;
                }
                let raw_bytes = std::fs::read(&full).ok()?;
                let sha = crate::receipts::sha256_hex(&raw_bytes);
                let text_body = searchable_text(&full).ok()?;
                let lines: Vec<String> = text_body.lines().map(|l| l.to_string()).collect();
                Some((sha, lines))
            });
            file_cache.insert(path.clone(), loaded);
        }
        let cached = file_cache.get(&path).and_then(|v| v.as_ref());
        let expected_sha = expected_shas.and_then(|m| m.get(&path)).cloned();

        let (status, total_lines, file_sha256, line_excerpt) = match cached {
            None => ("missing", 0, String::new(), String::new()),
            Some((sha, lines)) => {
                let total = lines.len();
                let end_ok = end_line.is_none_or(|e| e >= line && e <= total);
                if line >= 1 && line <= total && end_ok {
                    let excerpt = truncate(lines[line - 1].trim(), 140);
                    let is_stale = expected_sha
                        .as_deref()
                        .is_some_and(|exp| !exp.is_empty() && !exp.eq_ignore_ascii_case(sha));
                    let st = if is_stale { "stale" } else { "verified" };
                    (st, total, sha.clone(), excerpt)
                } else {
                    ("out_of_range", total, sha.clone(), String::new())
                }
            }
        };
        match status {
            "verified" => report.verified += 1,
            "stale" => report.stale += 1,
            _ => report.broken += 1,
        }
        report.total += 1;
        report.citations.push(CitationCheck {
            raw,
            path,
            line,
            end_line,
            status,
            total_lines,
            file_sha256,
            line_excerpt,
            baseline_sha256: expected_sha,
        });
    }
    report
}

/// Verify `[file:L##]` cross-file citations against sandboxed files and exact line counts in `workspace_dir`.
pub fn verify_text_citations(workspace_dir: &Path, text: &str) -> CitationReport {
    verify_text_citations_against(workspace_dir, text, None)
}


#[cfg(test)]
mod tests {
    #[test]
    fn a_list_given_to_a_saved_tool_reaches_it_as_names() {
        let args = serde_json::json!({"files": ["a.xlsx", "b.xlsx"], "n": 2});
        assert_eq!(super::tool_values(&["files".into(), "n".into()], &args).unwrap(), ["a.xlsx,b.xlsx", "2"]);
        // Left out is fine; called something else is not.
        assert_eq!(super::tool_values(&["files".into(), "n".into(), "month".into()], &args).unwrap()[2], "");
        assert!(super::tool_values(&["slip_files".into()], &args).unwrap_err().contains("slip_files"));
    }

    #[test]
    fn a_nameless_test_is_named_by_its_place() {
        let tests = super::parse_tool_tests(&serde_json::json!([{"args": ["a.csv"], "expect_output_contains": "x"}])).unwrap();
        assert_eq!(tests[0].name, "test 1");
    }

    #[test]
    fn rune_slips_with_one_right_answer_are_tidied() {
        let src = "import host_workspace_read;\npub fn main(p) {\n    let mut x = host_workspace_read(p);\n    x\n}";
        assert_eq!(super::tidy_rune(src), "pub fn main(p) {\n    let x = host_workspace_read(p);\n    x\n}");
        // An early return of built text is the usual way to give up, and Rune cannot parse it as written.
        let src = "pub fn main(p) {\n    if p == \"a\" { return `no ${p}`; }\n    for r in [1] { return `got ${p}` }\n    p\n}";
        let root = std::env::temp_dir().join(format!("ergon-tidy-{}", std::process::id()));
        let cfg = crate::Config { data_dir: root.join("data"), workspace_dir: root.join("ws"), memory_path: root.join("data/memory.md"), model_base_url: "http://127.0.0.1:9/v1".into(), model_id: "t".into(), api_key: None };
        cfg.ensure_dirs().unwrap();
        for (arg, said) in [("a", "no a"), ("b", "got b")] {
            assert_eq!(crate::skills::run_library_skill(&cfg, &super::tidy_rune(src), &[arg.into()]).as_deref(), Ok(said));
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// Calendar maths done in code: models miscount days between dates.
fn date_math(args: &Value) -> Result<String, String> {
    const DAY_MS: i64 = 86_400_000;
    let days_of = |v: &Value, name: &str| -> Result<i64, String> {
        // A missing date means today.
        let text = v.as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string).unwrap_or_else(|| records::date_string_local(records::now_millis()));
        let p: Vec<i64> = text.split('-').filter_map(|x| x.parse().ok()).collect();
        match p[..] {
            [y, m, d] if (1..=12).contains(&m) && (1..=31).contains(&d) => Ok(scheduler::days_from_civil(y, m as u32, d as u32)),
            _ => Err(format!("date_math: {name} must be a date like 2026-12-15, got \"{text}\"")),
        }
    };
    let name = |days: i64| {
        let day = ["Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday"][days.rem_euclid(7) as usize];
        format!("{day} {}", records::date_string((days.max(0) * DAY_MS) as u64))
    };
    let from = days_of(&args["from"], "from")?;
    if let Some(n) = args["add_days"].as_i64() {
        return Ok(format!("{} days after {} is {}.", n, name(from), name(from + n)));
    }
    let to = days_of(&args["to"], "to")?;
    let n = to - from;
    let (count, word) = (n.abs(), if n < 0 { "before" } else { "after" });
    Ok(format!("{} is {count} day{} {word} {}.", name(to), if count == 1 { "" } else { "s" }, name(from)))
}

#[cfg(test)]
mod date_math_tests {
    use super::date_math;
    use serde_json::json;

    #[test]
    fn counts_days_and_names_weekdays() {
        let r = date_math(&json!({"from": "2026-12-07", "to": "2026-12-15"})).unwrap();
        assert_eq!(r, "Tuesday 2026-12-15 is 8 days after Monday 2026-12-07.");
        let r = date_math(&json!({"from": "2026-12-30", "add_days": 5})).unwrap();
        assert_eq!(r, "5 days after Wednesday 2026-12-30 is Monday 2027-01-04.");
        let r = date_math(&json!({"from": "2026-12-15", "to": "2026-12-14"})).unwrap();
        assert_eq!(r, "Monday 2026-12-14 is 1 day before Tuesday 2026-12-15.");
        assert!(date_math(&json!({"from": "soon", "to": "2026-12-14"})).is_err());
    }
}

/// Whether this call would ask a question that is already open in the same chat: a pending question or checkpoint, or a choice
/// card asked in the last two minutes that has no answer yet. `Some(Some(id))` names the waiting decision.
/// How the answer to a repeat ask starts; the agent loop uses it to tell a repeat from a new question.
pub const ALREADY_WAITING: &str = "that question is already waiting for your person's answer";

fn question_already_waiting(cfg: &Config, name: &str, args: &Value) -> Option<Option<String>> {
    let asking_card = matches!(args["card"]["kind"].as_str(), Some("QuickChoiceCard" | "PermissionGateCard"));
    if name == "emit_ui_card" && !asking_card {
        return None;
    }
    let thread = args["_thread"].as_str().unwrap_or("");
    if thread.is_empty() {
        return None;
    }
    // The same tool asking a different question is a new question; a second tool or the same words is a repeat.
    let own = match name { "flag_decision" => "question", "request_checkpoint" => "checkpoint", _ => "" };
    let words = args["summary"].as_str().unwrap_or("");
    if let Some(d) = records::load_decisions(&cfg.data_dir).iter().find(|d| {
        d["status"] == "pending" && d["thread_id"] == thread && matches!(d["kind"].as_str(), Some("question" | "checkpoint"))
            && (d["kind"] != own || (!words.is_empty() && d["summary"] == words))
    }) {
        return Some(d["id"].as_str().map(str::to_string));
    }
    (name != "emit_ui_card"
        && crate::ui_cards::list_cards_for_thread(&cfg.data_dir, thread).iter().any(|c| {
            matches!(&c.card, crate::contracts::UiCard::QuickChoiceCard { id, selected_id: None, .. } if !id.starts_with(crate::ui_cards::UNDO_DELETE_PREFIX))
                && records::now_millis().saturating_sub(c.updated_ms) < 120_000
        }))
    .then_some(None)
}

#[cfg(test)]
mod learn_call_tests {
    #[test]
    fn learn_call_passes_its_own_test() {
        let call: serde_json::Value = serde_json::from_str(&super::learn_call()).unwrap();
        let root = std::env::temp_dir().join(format!("ergon-learn-call-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let tests = super::parse_tool_tests(&call["args"]["tests"]).unwrap();
        let report = crate::tool_builder::verify_and_test_tool(&root, &["slip_file".to_string()], call["args"]["source"].as_str().unwrap(), &tests);
        let _ = std::fs::remove_dir_all(&root);
        let report = report.unwrap();
        assert_eq!((report.passed, report.total), (1, 1), "{:?}", report.to_json());
    }
}
