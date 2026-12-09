use std::fs;
use std::path::Path;

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn split_md_row(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let inner = trimmed
        .strip_prefix('|')
        .unwrap_or(trimmed)
        .strip_suffix('|')
        .unwrap_or(trimmed);
    inner.split('|').map(|c| c.trim().to_string()).collect()
}

fn extract_backticked_tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(start) = rest.find('`') {
        rest = &rest[start + 1..];
        if let Some(end) = rest.find('`') {
            out.push(rest[..end].trim().to_string());
            rest = &rest[end + 1..];
        } else {
            break;
        }
    }
    out
}

fn candidate_paths_exist(root: &Path, evidence_cell: &str) -> bool {
    let tokens = extract_backticked_tokens(evidence_cell);
    for token in tokens {
        // Ignore command flags if a command snippet was backticked, take first path-like token
        let first = token.split_whitespace().next().unwrap_or("");
        if first.is_empty() || first.starts_with('/') {
            continue;
        }
        let clean = first
            .split("::")
            .next()
            .unwrap_or(first)
            .split('#')
            .next()
            .unwrap_or(first)
            .trim_end_matches('/');
        if !clean.contains('/') && !clean.contains('.') {
            continue;
        }
        if let Some(prefix) = clean.strip_suffix('*') {
            let parent = Path::new(prefix).parent().unwrap_or_else(|| Path::new(""));
            let file_prefix = Path::new(prefix)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            let dir = root.join(parent);
            if let Ok(entries) = fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    if entry
                        .file_name()
                        .to_str()
                        .is_some_and(|n| n.starts_with(file_prefix))
                    {
                        return true;
                    }
                }
            }
        } else if root.join(clean).exists() {
            return true;
        }
    }
    false
}

#[test]
fn claims_ledger_has_vision_promise_and_valid_evidence_paths() {
    let root = repo_root();
    let claims = fs::read_to_string(root.join("CLAIMS.md")).expect("read CLAIMS.md");

    let mut lines = claims.lines().peekable();
    let mut header: Option<Vec<String>> = None;
    let mut rows: Vec<Vec<String>> = Vec::new();

    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if trimmed.starts_with("| ID ") && trimmed.contains("Evidence Path") {
            header = Some(split_md_row(trimmed));
            // skip separator row |---|---|...
            if let Some(sep) = lines.peek() {
                if sep.trim().starts_with("|---") || sep.trim().starts_with("| ---") {
                    lines.next();
                }
            }
            continue;
        }
        if header.is_some() {
            if trimmed.starts_with('|') {
                rows.push(split_md_row(trimmed));
            } else if !trimmed.is_empty() {
                break;
            }
        }
    }

    let header = header.expect("CLAIMS.md must contain the Claims Matrix table header");
    let id_idx = header
        .iter()
        .position(|c| c == "ID")
        .expect("Claims Matrix must have an ID column");
    let ev_idx = header
        .iter()
        .position(|c| c == "Evidence Path")
        .expect("Claims Matrix must have an Evidence Path column");
    let status_idx = header
        .iter()
        .position(|c| c == "Status")
        .expect("Claims Matrix must have a Status column");
    let promise_idx = header
        .iter()
        .position(|c| c.eq_ignore_ascii_case("Vision promise"))
        .expect("Claims Matrix must have a 'Vision promise' column");

    assert!(
        rows.len() >= 116,
        "CLAIMS.md must retain all existing rows (>= 116), found {}",
        rows.len()
    );

    let mut invalid_promises = Vec::new();
    let mut missing_evidence = Vec::new();

    for row in &rows {
        assert_eq!(
            row.len(),
            header.len(),
            "Malformed row column count for {:?}",
            row.get(id_idx)
        );
        let id = &row[id_idx];
        let promise = row[promise_idx].as_str();
        if !matches!(promise, "1" | "2" | "3") {
            invalid_promises.push(format!("{id}: {promise:?}"));
        }
        let status = row[status_idx].to_ascii_lowercase();
        if !status.contains("retired") && !candidate_paths_exist(root, &row[ev_idx]) {
            missing_evidence.push(format!("{id}: {}", row[ev_idx]));
        }
    }

    assert!(
        invalid_promises.is_empty(),
        "Every CLAIMS.md row must have Vision promise 1, 2, or 3; bad rows: {:?}",
        invalid_promises
    );
    assert!(
        missing_evidence.is_empty(),
        "Every non-retired CLAIMS.md row must reference at least one existing repo-relative path; missing: {:?}",
        missing_evidence
    );
}

#[test]
fn vision_docs_agents_and_readme_express_three_promises() {
    let root = repo_root();

    let vision = fs::read_to_string(root.join("docs/VISION.md"))
        .expect("docs/VISION.md must exist");
    assert!(
        vision.contains("Ergon moves an entire company to be digitally native"),
        "docs/VISION.md must include Section 1 vision statement"
    );
    for needle in [
        "Move the whole company to digital-native",
        "One agent per human worker",
        "Agents on a shared database and connected to each other",
        "DeepSeek V4.1 Flash",
        "Windows and Linux only, never macOS",
    ] {
        assert!(
            vision.contains(needle),
            "docs/VISION.md missing required text: {needle}"
        );
    }

    let agents = fs::read_to_string(root.join("AGENTS.md"))
        .expect("root AGENTS.md must exist");
    for needle in ["docs/VISION.md", "CLAIMS.md", "DeepSeek V4.1 Flash"] {
        assert!(
            agents.contains(needle),
            "AGENTS.md missing reference: {needle}"
        );
    }
    let agents_lower = agents.to_ascii_lowercase();
    assert!(
        agents_lower.contains("digital")
            && agents_lower.contains("one agent")
            && agents_lower.contains("shared database"),
        "AGENTS.md must summarize the three promises"
    );

    let readme = fs::read_to_string(root.join("README.md"))
        .expect("README.md must exist");
    let opening: String = readme.lines().take(50).collect::<Vec<_>>().join("\n");
    let opening_lower = opening.to_ascii_lowercase();
    assert!(
        opening_lower.contains("digital")
            && (opening_lower.contains("one proactive ai work agent")
                || opening_lower.contains("one agent"))
            && (opening_lower.contains("shared store")
                || opening_lower.contains("shared database")),
        "README.md opening screen must state all three promises"
    );
    assert!(
        readme.contains("## 4-Layer Security Separation"),
        "README.md security section must remain intact"
    );
    assert!(
        readme.contains("## Install") || readme.contains("## Quick Start"),
        "README.md install/quick-start section must remain intact"
    );
}

#[test]
fn docs_claims_is_not_a_conflicting_ledger() {
    let docs_claims = repo_root().join("docs/CLAIMS.md");
    if docs_claims.exists() {
        let content = fs::read_to_string(&docs_claims).expect("read docs/CLAIMS.md");
        let lines: Vec<&str> = content.lines().collect();
        assert!(
            lines.len() <= 10,
            "docs/CLAIMS.md should be a short redirect (<= 10 lines), got {} lines",
            lines.len()
        );
        assert!(
            content.contains("CLAIMS.md"),
            "docs/CLAIMS.md redirect must point to CLAIMS.md"
        );
        assert!(
            !content.contains("| # | Claim |") && !content.contains("| ID |"),
            "docs/CLAIMS.md must not contain a second claims table"
        );
    }
}
