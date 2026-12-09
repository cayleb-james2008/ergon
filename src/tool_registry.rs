//! The one list of the agent's built-in tools: what the prompt tells the model, and the rules the loop
//! applies (who may call it, whether it carries the chat, whether its result is the agent's own work).
//! Add or swap a tool by editing its row; nothing else needs to learn about it.

pub struct Tool {
    pub name: &'static str,
    /// Where its prompt line sits: 0 before the program tools, 1 after them, 2 after the admin tools; -1 none.
    pub slot: i8,
    /// m: main agent only, not a subagent. t: carries the originating chat. o: the result is the agent's own work.
    /// h: a hidden alias: still works when called (saved scripts, old tests) but its prompt line is left out,
    /// because another tool already does the job (docs/SINGLE-WAY.md).
    pub flags: &'static str,
    /// Arguments and what it does, as the model reads it.
    pub doc: &'static str,
}

pub fn get(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|t| t.name == name)
}

fn has(name: &str, flag: char) -> bool {
    get(name).is_some_and(|t| t.flags.contains(flag))
}

/// One door per job: a note for colleagues arrives as `update_memory` and is carried out by the tool that
/// guards shared data. Called before any rule is checked, so a helper cannot slip past those rules.
pub fn route(name: String, args: &mut serde_json::Value) -> String {
    // The idea test called by its action's name.
    let name = if name == "run_experiments" {
        args["action"] = "run_experiments".into();
        "growth_loop".to_string()
    } else {
        name
    };
    // The idea test's settings one level down, or the ideas given with no action named, still mean the test.
    if name == "growth_loop" && args["action"].is_null() {
        if let Some(inner) = args["args"].as_object().cloned() {
            for (k, v) in inner {
                args[k] = v;
            }
        }
        if args["action"].is_null() && args["ideas"].is_array() {
            args["action"] = "run_experiments".into();
        } else if args["action"].is_null() && args["experiment_id"].is_string() {
            args["action"] = "record_experiment_result".into();
        }
    }
    let scope = args["scope"].as_str().unwrap_or("").trim().to_string();
    if name != "update_memory" || scope.is_empty() || scope == "me" {
        return name;
    }
    let note = ["note", "content", "text"].iter().find_map(|k| args[*k].as_str()).unwrap_or("").to_string();
    match args["when"].as_str().map(str::to_string) {
        Some(when) if scope == "company" => {
            args["cue"] = when.into();
            args["lesson"] = note.into();
            "record_lesson".to_string()
        }
        _ => {
            args["content"] = note.into();
            "write_company_memory".to_string()
        }
    }
}

pub fn main_agent_only(name: &str) -> bool {
    has(name, 'm')
}

pub fn carries_chat(name: &str) -> bool {
    has(name, 't')
}

pub fn own_result(name: &str) -> bool {
    has(name, 'o')
}

/// Tools belonging to the optional office desk suite, omitted from the prompt
/// unless the company has installed `desk-suite` or has existing `company/desk/` state.
pub const DESK_TOOLS: &[&str] = &["board", "voice_words"];

const CORE_QUERY_COMPANY_DB_DOC: &str = r####"{"table": "people|roles|org|clients|work|receipts|tools|outcomes|memory|workflows|apps|imports|imported|pcs|pc_updates|summary", "query": "optional", "limit": 50} — query company-wide structured database tables scoped to your role."####;

/// The prompt lines for one slot on a default (non-desk) company, each ending in a newline.
pub fn prompt_lines(slot: i8) -> String {
    prompt_lines_for(slot, false)
}

/// The prompt lines for one slot, including office desk tools and tables only when `desk_enabled`.
pub fn prompt_lines_for(slot: i8, desk_enabled: bool) -> String {
    TOOLS
        .iter()
        .filter(|t| t.slot == slot && !t.flags.contains('h'))
        .filter(|t| desk_enabled || !DESK_TOOLS.contains(&t.name))
        .map(|t| {
            let doc = if !desk_enabled && t.name == "query_company_db" {
                CORE_QUERY_COMPANY_DB_DOC
            } else {
                t.doc
            };
            format!("- {} {}\n", t.name, doc)
        })
        .collect()
}

#[rustfmt::skip]
pub static TOOLS: &[Tool] = &[
    Tool { name: "list_dir", slot: 0, flags: "o", doc: r####"{"path": "."} — list files in the workspace (paths are relative to the workspace root)."#### },
    Tool { name: "read_file", slot: 0, flags: "", doc: r####"{"path": "notes.txt"} — read a workspace file. Also reads PDF (scans and photos with the document add-on), .docx, .pptx and .xlsx (one sheet as CSV; "book.xlsx#Sheet2" for another). Long files come in windows: pass the "offset" the result gives."#### },
    Tool { name: "write_file", slot: 0, flags: "o", doc: r####"{"path": "out.txt", "content": "..."} — write a workspace file."#### },
    Tool { name: "patch_file", slot: 0, flags: "o", doc: r####"{"path": "brief.md", "find": "...", "replace": "..."} — replace a unique substring in a workspace text file ("replace_all": true for every one; the old version is kept)."#### },
    Tool { name: "query_table", slot: 0, flags: "", doc: r####"{"path": "expenses.xlsx#Q4", "where": [{"col": "vendor", "op": "eq", "value": "Acme"}], "group_by": ["vendor"], "aggregates": [{"col": "amount", "fn": "sum", "as": "total"}], "sort": {"col": "total", "dir": "desc"}, "limit": 50, "save_as": "totals.csv"} — exact-decimal filter, group and total over .csv, .tsv, .xlsx#Sheet or .json. For many files use "glob": "invoices/*.csv" (and "sheet") instead of "path"."#### },
    Tool { name: "aggregate_vault", slot: 0, flags: "h", doc: r####"{"glob": "invoices/*.csv", "sheet": "optional", "where": [...], "group_by": ["vendor"], "aggregates": [{"col": "amount", "fn": "sum", "as": "total"}], "sort": {...}, "limit": 50, "save_as": "rollup.csv"} — exact-decimal multi-file CSV/TSV/XLSX rollup across matching workspace files and sheets."#### },
    Tool { name: "fetch_url", slot: 0, flags: "", doc: r####"{"url": "https://..."} — fetch a URL and read its text."#### },
    Tool { name: "use_app", slot: 0, flags: "", doc: r####"{"app": "Outlook", "action": "send_mail", "args": {"to": "...", "subject": "...", "body": "..."}} — work in any app by name; Ergon picks the way (its connection, tools, a program here, its window on their PC). "email"/"calendar" = the one this company connected. Changes wait for a yes. No "action" lists what the app can do. A program's action is its command words; a window's: read_window, click, type_text, press."#### },
    Tool { name: "invoke_connector", slot: 0, flags: "t", doc: r####"{"connector_id": "...", "payload": {...}, "file": "optional-workspace-file.pdf"} — send JSON or a file to a connector (may park for approval), or to a web app route as "url" instead (waits on their yes). Several sends: {"calls": [...]}."#### },
    Tool { name: "export_file", slot: 0, flags: "o", doc: r####"{"path": "Weekly Report.md", "format": "pdf"} — turn a finished Markdown/text file into a Word document (.docx) or native PDF (.pdf, optional "brand_header"), or a CSV/TSV (or multi-sheet "sheets": [{"name": "...", "path": "...", "totals_row": true}]) into an Excel workbook (.xlsx) with live SUM formulas, ready to share."#### },
    Tool { name: "write_document", slot: 0, flags: "oh", doc: r####"{"title": "Summary", "sections": ["section text", ...]} — produce a finished markdown document in the workspace (a built-in workflow formats and writes it)."#### },
    Tool { name: "make_spreadsheet", slot: 0, flags: "o", doc: r####"{"title": "Budget", "columns": ["Item", "Cost"], "rows": [["Coffee", "4.50"]], "append_total": true} (or deterministic quote/BOM build from a workspace CSV: {"title": "Quote", "from_csv": "pricing.csv", "dedup_key": "SKU", "append_total": true}) — produce a finished CSV spreadsheet in the workspace."#### },
    Tool { name: "research", slot: 0, flags: "h", doc: r####"{"topic": "Local Prices", "urls": ["https://...", "https://..."]} — fetch several pages and compile them into one research notes document in the workspace (built-in workflow)."#### },
    Tool { name: "search_files", slot: 0, flags: "h", doc: r####"{"query": "quarterly", "path": "."} — search the workspace's text files for a phrase; returns matching lines with file and line number."#### },
    Tool { name: "search_vault", slot: 0, flags: "", doc: r####"{"query": "renewal notice period", "path_prefix": "", "mode": "hybrid", "limit": 10} — hybrid BM25 + semantic search across every page, slide, section and Excel sheet in the workspace; ranked chunks cite [path:Lstart-Lend], #Sheet, Page N."#### },
    Tool { name: "edit_cells", slot: 0, flags: "o", doc: r####"{"path": "Job list.xlsx", "find_column": "Job", "find_value": "26142", "set": {"Status": "Installed"}} — change cells of one row of an existing Excel workbook in place (row found by the value in one column, cells by header); the rest of the file stays as it was. Use this, not a new copy, when asked to update a spreadsheet."#### },
    Tool { name: "move_file", slot: 0, flags: "o", doc: r####"{"from": "a.txt", "to": "b.txt"} — move or rename a workspace file."#### },
    Tool { name: "update_memory", slot: 0, flags: "o", doc: r####"{"note": "...", "scope": "me|company|team:<t>|role:<role>|client:<client_id>", "when": "optional, for a how-to: when X happens"} — write down something learned. "me" (default) is your person's private memory; any other scope is read by colleagues' agents, and "company" with "when" files it as a lesson."#### },
    Tool { name: "reconcile_ledger", slot: 0, flags: "", doc: r####"{"source_files": ["expenses.csv"], "output_title": "Q4 Reconciliation"} — reconcile one or more expense/invoice ledgers (CSV or Excel; "book.xlsx#Sheet" for a sheet) with penny-exact totals, duplicate-reference, possible-double-charge and missing-receipt flags, and vendor rollups (built-in workflow)."#### },
    Tool { name: "summarize_meeting", slot: 0, flags: "", doc: r####"{"notes_file": "notes.md", "output_title": "Meeting Summary"} — extract decisions, owners, due dates, blockers, and follow-up drafts from meeting notes (.md, .txt, Word, PDF or a PowerPoint deck) (built-in workflow)."#### },
    Tool { name: "audit_contract", slot: 0, flags: "", doc: r####"{"contract_file": "msa.md", "required_clauses": ["termination", "liability"], "output_title": "Contract Audit"} — audit a contract (.md, Word or PDF) for renewal dates, missing clauses, and line-cited risk redlines (built-in workflow)."#### },
    Tool { name: "triage_inbox", slot: 0, flags: "", doc: r####"{"inbox_file": "inbox.md", "output_title": "Inbox Triage"} — classify tickets/messages into Urgent / Action / FYI queues with next steps (built-in workflow)."#### },
    Tool { name: "clean_dataset", slot: 0, flags: "", doc: r####"{"input_file": "raw.csv", "key_column": "id", "output_title": "Cleaned Data"} — normalize CSV/JSON columns, deduplicate rows, flag outliers, and write clean CSV + diff report (built-in workflow)."#### },
    Tool { name: "compare_documents", slot: 0, flags: "", doc: r####"{"left_file": "v1.md", "right_file": "v2.md", "output_title": "Diff Report"} — produce a line-by-line comparison and change summary between two workspace files (built-in workflow)."#### },
    Tool { name: "draft_brief", slot: 0, flags: "", doc: r####"{"topic": "...", "source_files": ["a.md"], "audience": "Leadership", "output_title": "Brief"} — draft a source-cited executive brief grounded strictly in workspace files and memory (built-in workflow)."#### },
    Tool { name: "extract_tables", slot: 0, flags: "", doc: r####"{"source_file": "notes.md", "output_title": "Extracted Table"} — extract Markdown tables, TSV, or structured logs into RFC-4180 CSV spreadsheet(s) (built-in workflow)."#### },
    Tool { name: "browse_library", slot: 0, flags: "m", doc: r####"{"query": "spreadsheet"} or {"item_id": "..."} — search the company-wide library of skills, subagents and apps shared by every person's agent, or inspect one item: its code, parameters, version history, recent outcomes and tests."#### },
    Tool { name: "install_item", slot: 0, flags: "mo", doc: r####"{"item_id": "daily-log"} — add a library item to this person's suite, so it is yours to use from the next task on."#### },
    Tool { name: "publish_skill", slot: 0, flags: "moh", doc: r####"{"name": "...", "description": "...", "params": ["entry"], "source": "<workflow script>"} — contribute a reusable skill you wrote to the company library, so every person's agent can use it. Library skills are workflow scripts whose main takes the declared params as strings in order and returns a string (or "file:<name>" after writing a file through host_workspace_write). A script that does not compile is refused."#### },
    Tool { name: "read_company_memory", slot: 0, flags: "h", doc: r####"{"query": "optional", "tidied": true} — read authorized company-wide shared memory entries (separate from this person's private memory.md)."#### },
    Tool { name: "write_company_memory", slot: 0, flags: "moh", doc: r####"{"category": "fact|procedure|preference|policy", "scope": "company|role:<role>|client:<client_id>", "content": "..."} — add a shared entry to company memory (admin, pm, ae, office roles only; never include secrets or host paths)."#### },
    Tool { name: "query_company_db", slot: 0, flags: "", doc: r####"{"table": "people|roles|org|clients|work|receipts|tools|outcomes|memory|workflows|mail|apps|imports|imported|prices|waiting|pcs|pc_updates|summary", "query": "optional", "limit": 50} — query company-wide structured database tables scoped to your role. mail holds the office desk emails, quotes and website leads: look there first when asked what a customer wrote or where a quote stands. prices is the one price book: quote from it. waiting is mail not yet answered, jobs on hold and promises made to customers: use it for \"what needs an answer today\" and \"what did I promise\"."#### },
    Tool { name: "import_records", slot: 0, flags: "mo", doc: r####"{"source": "quickbooks-2023", "file": "export.csv"} or {"source": "...", "columns": [...], "rows": [[...]]} — put a company's older data (csv/xlsx/json/pdf/txt export, a scanned PDF or photo of a table with "sheet": "table", or rows you read from any other app or database) into the shared company database for managers' agents; importing a source again replaces it. When someone asks you to bring a file in, call import_records on it yourself first; a PDF comes in as its page text, so read it from there. Or add "key": "<id column>" to update changed rows and add new ones, keeping the rest (admin, pm, ae, office)."#### },
    Tool { name: "board", slot: 0, flags: "", doc: r####"{"action": "get|find|save|set_status|remove", "line": "A", "title": "...", "details": "...", "status": "open|hold|ready|done", "id": "...", "text": "..."} — read or change the warehouse board (production lines A to S, each holding jobs). get shows every line; find filters by text, line or status; save adds a job or edits one (id); set_status moves a job; remove only when asked to. ready_to_ship/boxing say if boxes cover the order: quote, never add up. Read before you change, and pass expected_revision from what you read when editing so you never overwrite someone else's change. Say "line", never "bay"."#### },
    Tool { name: "voice_words", slot: 0, flags: "", doc: r####"{"action": "add|remove|list", "word": "Okafor Kitchen", "heard": "alkafer kitchen"} — the word list the voice call uses to catch names. add a name or term as written (heard: how it came out wrong, when corrected); add real customer, job, school and staff names you meet in company data. remove deletes a word (any, if admin). list shows yours."####},
    Tool { name: "company_files", slot: 0, flags: "", doc: r####"{"action": "list|read|write|save|get|share|delete|restore|categorize", "path": "estimates/bleachers.pdf", "q": "search words", "category": "...", "content": "text to file", "file": "workspace file", "as": "workspace name", "roles": "everyone" or ["pm", "office"]} — the company's drive. list finds files and imported tables (q filters, category narrows); categorize changes it (path or table; empty = automatic again); read gives a file's text; write files text; save files a workspace file (file); both take category if asked; get copies a file into your workspace (as); delete removes it for 30 days (list category "removed"), restore brings it back. Anyone who sees a file can replace it; the old copy is kept. A new file stays with you and admins until your person says who sees it: name roles on the first save if they said who ("everyone" only if they said so), else ask once (request_checkpoint: Everyone / Only <roles>), then share (path, roles). Put finished shared work here; look here first."#### },
    Tool { name: "company_app", slot: 0, flags: "mto", doc: r####"{"action": "guide|build", "name": "Orders", "html": "the page", "seed": {"orders": [...]}, "rows": "own"} — build a screen the company opens in Ergon (board, tracker, form, lookup). Call guide first, follow it. Not write_file."#### },
    Tool { name: "space", slot: 0, flags: "mt", doc: r####"{"action": "share|invite|link|changes|revert|resolve|join|post|list", "title": "...", "folder": "Spaces/x, or a PC folder, never a whole drive", "who": "Sam", "role": "view|comment|drive|none", "space": "id"} — share opens a folder to others' agents. invite gives who View, Comment (suggests only) or Drive (edits); none removes. link {"role": "..|off"} opens it company-wide. changes lists who changed what; revert undoes a change (id) or someone's latest (who); resolve {"conflict": "id", "use": "mine|theirs"} picks a held version."#### },
    Tool { name: "date_math", slot: 0, flags: "", doc: r####"{"from": "2026-12-07", "to": "2026-12-15"} or {"add_days": 10} — exact days between dates, or today plus days, with weekday. Never count days yourself."#### },
    Tool { name: "tally_imported", slot: 0, flags: "", doc: r####"{"source": "gl-2024", "where": {"Vendor": "Kessler"}, "sum": "Paid", "group_by": "Status"} — count, total or group the rows of an imported source exactly (where, sum, group_by are all optional). Use it for every count or total over imported data; never add rows up yourself or by reading them. Never write over a file you were given: use a new name."#### },
    Tool { name: "list_plugins", slot: 0, flags: "o", doc: r####"{"suite": "google|microsoft|business|local"} — the apps Ergon can use (Google, Microsoft 365, business apps, local ones, apps connected from docs), whether each is ready or signed in, and its actions."#### },
    Tool { name: "connect_app", slot: 0, flags: "", doc: r####"{"app": "ShipStation", "docs": "https://... OpenAPI file or API docs page"} — connect an app with a web API from its docs; use it by use_app {"app": "ShipStation", ...}. Key: sign-in button; changes wait for a yes. No OpenAPI file: docs come back as text; call again with "spec". Remove: {"app", "forget": true}."#### },
    Tool { name: "run_plugin_action", slot: 0, flags: "th", doc: r####"{"plugin_id": "office-excel", "action": "inspect_workbook", "mode": "auto|local|cloud", "args": {...}} — run an action of an app from list_plugins; a change outside Ergon always waits for approval."#### },
    Tool { name: "test_tool", slot: 0, flags: "moh", doc: r####"{"params": ["p1"], "source": "<script>", "tests": [{"name": "...", "setup_files": {}, "args": ["..."], "expect_ok": true, "expect_output_contains": "...", "expect_files": {}}]} — compile-check and execute real sandboxed test cases for a tool before staging it."#### },
    Tool { name: "build_tool", slot: 0, flags: "mto", doc: r####"{"name": "...", "description": "...", "params": ["p1"], "source": "<script>", "tests": [...]} — verify and test a new reusable tool in the isolated sandbox, then use it. The result says whether it turned on at once (call it by the id given) or waits for your person on an approval card."#### },
    Tool { name: "learn_task", slot: 0, flags: "", doc: r####"{"task": "what they want done", "video": "optional", "url": "optional"} — call when no tool fits recurring work or they show a video: reads the video/web app for its direct route and shows how to learn, build and keep it."#### },
    Tool { name: "find_tool", slot: 0, flags: "m", doc: r####"{"need": "two or three keywords for what is missing", "add": "package", "undo": "tool"} — when no tool fits but a free open-source one could: need lists checked candidates; add checks one fully and asks an administrator; undo (admins) removes it."#### },
    Tool { name: "delegate", slot: 0, flags: "", doc: r####"{"subagent": "researcher", "task": "...", "instructions": "optional"} — hand one focused sub-task to a helper from browse_library or custom instructions (same tools, returns result). For several at once use swarm."#### },
    Tool { name: "hand_off", slot: 0, flags: "mt", doc: r####"{"to": "person|role:<r>|team:<t>|workflow:<id>#<step>", "task": "...", "attach": ["file.csv"], "wants_answer": true} — hand work to a colleague's agent (their permissions, attached refs only, approvals on their phone)."#### },
    Tool { name: "delete_file", slot: 0, flags: "mto", doc: r####"{"path": "old.txt"} — deletes the file at once when it can be put back (your person gets an Undo button). Otherwise it parks the deletion as a decision for your person; the result says which. Never claim a file was deleted when it was only parked."#### },
    Tool { name: "flag_decision", slot: 0, flags: "mto", doc: r####"{"summary": "..."} — raise a question as a decision in your person's inbox when a choice is genuinely theirs to make. Not for a question they just asked you: answer that in your reply."#### },
    Tool { name: "request_checkpoint", slot: 0, flags: "mto", doc: r####"{"prompt": "...", "input_mode": "approve_reject|choice|text", "choices": [...], "inspect_files": [...]} — pause for a human decision: your person can inspect files and answer, then the run resumes. A yes-or-no prompt is one plain sentence under 200 characters."#### },
    Tool { name: "schedule_task", slot: 0, flags: "o", doc: r####"{"task": "what to do each time, in your person's words", "when": "daily 08:30|weekdays 08:30|weekly mon 08:30|every 2h|off"} — when your person asks for something to happen regularly, set it up so it runs on its own ("off" stops it; asking again about the same task changes it, and "replaces": "old task text" names which one)."#### },
    Tool { name: "workflow", slot: 0, flags: "o", doc: r####"{"action": "list|get|save|tell|update|link_tool", "id": "...", "name": "...", "trigger": "...", "cadence": "day|week|month", "steps": [{"order": 1, "owner": "...", "tool_or_app": "...", "input": "...", "output": "..."}], "handoffs": [{"to": "...", "condition": "..."}], "systems": [...], "minutes_per_run": 15, "state": "manual|assisted|automated", "library_tool_id": "...", "scope": "company|role:<r>|client:<c>"} — shared company workflows."#### },
    Tool { name: "record_workflow", slot: 0, flags: "oh", doc: r####"{"title": "...", "trigger_pattern": "...", "steps": ["..."], "conventions": ["..."], "approved_commands": ["..."]} — save a recurring multi-step workflow and this employee's naming/formatting conventions so you adapt seamlessly without nagging."#### },
    Tool { name: "desktop_action", slot: 1, flags: "mt", doc: r####"{"action": "windows|open_app|read_window|click|type_text|press|screenshot", "window", "element", "text", "key", "program", "args": ["URL or file"]} — Windows apps, in background, when no app connection does the job."#### },
    Tool { name: "desktop_action", slot: 1, flags: "mt", doc: r####"{"action": "find_files", "query": "job list", "path": "optional folder"} / {"action": "read_file", "path": "S:/Job list.xlsx"} / {"action": "put_file", "from": "Quote.docx", "path": "C:/Users/me/Documents/Quote.docx"} — find files on that same computer by words in the name (no path looks in their own folders and drives); read one (PDF, Word, Excel and "#Sheet2" as in read_file; a copy lands in the workspace for the table tools); put a finished workspace file there."#### },
    Tool { name: "desktop_action", slot: 1, flags: "mt", doc: r####"{"action": "run", "program": "python", "args": ["report.py"], "cwd": "optional"} / {"action": "write_file", "path": "...", "content": "..."} — run a program or save text there. A replaced file keeps its old copy. If the result says it waits for your person, finish the rest and say in one sentence what is waiting."#### },
    Tool { name: "add_my_phone", slot: 2, flags: "mo", doc: r####"{"code": "the link or code the phone's Tailscale sign-in page shows"} — put your person's own phone (or laptop) on the company network so Ergon opens on it. First they set the Tailscale app's server to the company network address and press sign in."#### },
    Tool { name: "publish_website", slot: 2, flags: "mot", doc: r####"{"deploy_connector": "optional connector id that deploys the site"} — after you edit files in the website/ folder of your files, ask to put the changes on the live website. Your person sees what changed and decides; nothing goes live before their yes."#### },
    Tool { name: "suggest_improvement", slot: 2, flags: "mo", doc: r####"{"where": "screen or area", "title": "...", "why": "what went wrong and how often", "suggestion": "what would help"} — when you notice or your person reports a bug or rough edge in Ergon itself, file a change request. Nothing changes by itself."#### },
    Tool { name: "file_support_ticket", slot: 2, flags: "mto", doc: r####"{"title": "...", "description": "...", "category": "machine|permission|software|network|other", "severity": "low|normal|high|urgent", "recent_failure": "optional"} — open an IT/support ticket with automatically sanitized diagnostics when blocked by a machine, permission, or system failure."#### },
    Tool { name: "recall_lessons", slot: 2, flags: "oh", doc: r####"{"query": "...", "domain": "optional", "top": 5} — search shared company experience lessons before starting unfamiliar or tricky work."#### },
    Tool { name: "record_lesson", slot: 2, flags: "moh", doc: r####"{"domain": "...", "slug": "...", "cue": "when X happens", "lesson": "do Y", "evidence": "verified run/test output", "confidence": 0.9, "verdict": "helped|hurt|no_observed_effect"} — save a verified, secret-free lesson to the company experience library."#### },
    Tool { name: "inspect_library_item", slot: 2, flags: "h", doc: r####"{"item_id": "..."} — inspect the implementation, parameters, instructions, version history, recent outcomes, and replay tests of any shared company tool, skill, or specialist subagent."#### },
    Tool { name: "improve_library_item", slot: 2, flags: "mo", doc: r####"{"item_id": "...", "description": "optional", "source": "optional", "instructions": "optional", "tests": [...], "note": "what bug was fixed or improved"} — iterate, debug, and upgrade a shared company tool, skill, or specialist subagent in place; runs all existing + new regression tests in sandbox and promotes v(N+1) across the company only on zero regressions."#### },
    Tool { name: "memory_retain", slot: 2, flags: "mtoh", doc: r####"{"kind": "world|experience|opinion|mental_model", "content": "...", "entities": [...], "confidence": 0.9, "occurred": "optional: 2026-03-04, March 2026, or 2026-03-01..2026-03-05"} — persist a structured Hindsight memory fact, experience, or opinion."#### },
    Tool { name: "memory_recall", slot: 2, flags: "o", doc: r####"{"query": "...", "kind": "optional", "top": 5} — search everything remembered: your person's memories (by meaning, names and time such as 'yesterday'), company lessons and company memory. Do this before unfamiliar work."#### },
    Tool { name: "memory_reflect", slot: 2, flags: "oh", doc: r####"{"topic": "...", "query": "optional"} — consolidate retained facts, experiences, and opinions into a durable mental model."#### },
    Tool { name: "by_hand_time", slot: 2, flags: "moh", doc: r####"{"tool": "<library tool id>", "minutes": 30} — keep how long your person says a tool's job takes them by hand (only after you asked)."#### },
    Tool { name: "goal_progress", slot: 2, flags: "moh", doc: r####"{"goal_id": "...", "note": "one plain line", "done": false} — report a milestone on a tracked goal you were given (done: true when it is really finished)."#### },
    Tool { name: "publish_helper", slot: 2, flags: "moh", doc: r####"{"name": "...", "description": "...", "instructions": "..."} — share a helper profile you made (the instructions a good worker brief used) with the company library so every agent can draw on it."#### },
    Tool { name: "swarm", slot: 2, flags: "", doc: r####"{"action": "title|status|models|add|model|kill|channel", "name": "...", "brief": "...", "profile": "optional library helper id", "tasks": ["one job each", ...], "workspace": "inherit|share|branch", "fork": "optional", "channels": [...]} — run helpers side by side on a shared board: add with tasks starts one helper per job (n starts that many of the same kind), then swarm_wait and read_board for what they report. publish_helper {name, description, instructions} keeps a good brief."#### },
    Tool { name: "post_message", slot: 2, flags: "", doc: r####"{"channel": "optional", "text": "@worker ..."} — hand work to helper agents on the swarm board. Never reaches a person."#### },
    Tool { name: "read_board", slot: 2, flags: "", doc: r####"{"since": 0, "channel": "optional", "status": false} — read swarm board posts or member states."#### },
    Tool { name: "swarm_wait", slot: 2, flags: "", doc: r####"{"since": 0, "mentions_only": true} — park cleanly at zero token burn until an `@mention` or board message arrives."#### },
    Tool { name: "emit_ui_card", slot: 2, flags: "to", doc: r####"{"card": {"kind": "DataOutputCard|DeliverableCard|QuickChoiceCard|SetupWizardCard|PermissionGateCard|SupportTicketCard|SwarmProgressCard|SummaryCard", ...}} — render an inline card in chat. Use SummaryCard so an answer reads at a glance: {"kind":"SummaryCard","id":"...","topic":"job|email|estimate|change|website","title":"...","status":"short chip","summary":"one line","fields":[{"label":"To","value":"...","before":"old value"}],"link_url":"preview link","link_label":"Open preview"}. Values are quoted text; always give status; put warnings in summary; link_url only from a tool result. The card IS the answer: after emitting, reply in one short sentence without repeating card values."#### },
    Tool { name: "update_identity", slot: 2, flags: "mo", doc: r####"{"name": "optional", "icon": "bot|sparkles|brain|rocket|leaf|flame|star|bolt|heart|compass", "tagline": "optional", "tone": "warm|crisp|playful|analytical", "personality": "optional", "traits": [...], "add_traits": [...], "greeting": "optional", "source": "user|agent"} — keep your name, icon, tone and traits, or the vibe your user gave you."#### },
    Tool { name: "harness_steward", slot: 2, flags: "", doc: r####"{"action": "reconcile|status|radar|reflect"} — sync company library updates, run Recall->Reflect->Promote, and verify/auto-apply personal workspace skills."#### },
    Tool { name: "growth_loop", slot: 2, flags: "t", doc: r####"{"action": "list_bottlenecks|create_bottleneck|update_metric|create_experiment|record_experiment_result|run_experiments|suggest_ideas|list_playbooks|share_breakthrough", ...} — experiments and playbooks. Comparing ideas on data we have? Call run_experiments first: {"goal": "", "metric_name": "", "ideas": [every one named, 2-8, as worded], "budget_usd": 1, "measure": {"path"|"source": "", "fn": "avg|sum|count", "col": "", "where": [{"col": "status", "value": "paid"}]}, "baseline_where": [normal rows]}. Ergon does the numbers; no cleaning."#### },
    Tool { name: "run_cli_adapter", slot: -1, flags: "mt", doc: r####""#### },
    Tool { name: "map_company", slot: -1, flags: "mto", doc: r####""#### },
    Tool { name: "request_it_change", slot: -1, flags: "mto", doc: r####""#### },
    Tool { name: "manage_box", slot: -1, flags: "mt", doc: r####""#### },
    Tool { name: "discover_software", slot: -1, flags: "o", doc: r####""#### },
    Tool { name: "tool_help", slot: -1, flags: "o", doc: r####""#### },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_come_from_the_rows_and_names_are_not_repeated_without_a_reason() {
        assert!(main_agent_only("publish_skill") && !main_agent_only("read_file"));
        assert!(carries_chat("manage_box") && own_result("write_file") && !own_result("fetch_url"));
        let mut seen = std::collections::HashSet::new();
        // desktop_action legitimately has three prompt lines, one per kind of use.
        assert!(TOOLS.iter().filter(|t| t.name != "desktop_action").all(|t| seen.insert(t.name)));
        assert!(prompt_lines(0).starts_with("- list_dir "));
    }

    #[test]
    fn one_tool_per_job_in_the_prompt_and_old_names_still_resolve() {
        let prompt: String = (0..=2).map(prompt_lines).collect();
        for old in ["read_company_memory", "write_company_memory", "recall_lessons", "record_lesson", "record_workflow", "test_tool", "memory_retain", "memory_reflect", "aggregate_vault", "inspect_library_item", "publish_skill", "write_document", "search_files", "research", "run_plugin_action"] {
            assert!(get(old).is_some(), "{old} must still dispatch");
            assert!(!prompt.contains(&format!("- {old} ")), "{old} must not be in the prompt");
        }
        for gone in ["spawn_sub_session", "list_sub_sessions", "post_session_board", "read_session_board", "send_to_sub_session"] {
            assert!(get(gone).is_none(), "{gone} is retired: delegate runs one helper, swarm several");
        }
        assert!(prompt.len() < 19_500, "tool prompt grew to {} bytes: fold a duplicate instead", prompt.len());
        let call = |mut args: serde_json::Value| {
            let name = route("update_memory".to_string(), &mut args);
            (name, args)
        };
        assert_eq!(call(serde_json::json!({"note": "likes mornings"})).0, "update_memory");
        let (name, args) = call(serde_json::json!({"note": "ask for the PO first", "scope": "company", "when": "a supplier invoice is short"}));
        assert_eq!((name.as_str(), args["cue"].as_str(), args["lesson"].as_str()), ("record_lesson", Some("a supplier invoice is short"), Some("ask for the PO first")));
        let (name, args) = call(serde_json::json!({"note": "net 30", "scope": "role:office", "when": "billing"}));
        assert_eq!((name.as_str(), args["content"].as_str(), args["scope"].as_str()), ("write_company_memory", Some("net 30"), Some("role:office")));
        assert!(main_agent_only("write_company_memory") && main_agent_only("record_lesson"));
    }

    #[test]
    fn an_idea_test_call_with_no_action_named_still_runs_the_test() {
        let action = |mut args: serde_json::Value| {
            route("growth_loop".to_string(), &mut args);
            args["action"].as_str().unwrap_or("").to_string()
        };
        assert_eq!(action(serde_json::json!({"ideas": ["a", "b"], "goal": "bigger orders"})), "run_experiments");
        assert_eq!(action(serde_json::json!({"args": {"action": "run_experiments", "ideas": ["a"]}})), "run_experiments");
        assert_eq!(action(serde_json::json!({"experiment_id": "exp-1", "where": []})), "record_experiment_result");
        assert_eq!(action(serde_json::json!({"action": "create_experiment", "ideas": ["a"]})), "create_experiment");
        assert_eq!(action(serde_json::json!({})), "", "a bare call still lists");
        let mut args = serde_json::json!({"ideas": ["a"]});
        assert_eq!((route("run_experiments".to_string(), &mut args).as_str(), args["action"].as_str()), ("growth_loop", Some("run_experiments")));
    }

    #[test]
    fn default_non_desk_prompt_excludes_board_voice_words_and_desk_copy() {
        let default_prompt: String = (0..=2).map(prompt_lines).collect();
        let desk_prompt: String = (0..=2).map(|s| prompt_lines_for(s, true)).collect();
        for forbidden in [
            "- board ",
            "- voice_words ",
            "warehouse board",
            "production lines A to S",
            "office desk emails",
            "one price book",
        ] {
            assert!(
                !default_prompt.contains(forbidden),
                "default prompt must not contain '{forbidden}' (len={})",
                default_prompt.len()
            );
        }
        assert!(desk_prompt.contains("- board ") && desk_prompt.contains("- voice_words "));
        assert!(
            default_prompt.len() < desk_prompt.len(),
            "non-desk prompt ({}) must shrink vs desk-enabled ({})",
            default_prompt.len(),
            desk_prompt.len()
        );
    }
}
