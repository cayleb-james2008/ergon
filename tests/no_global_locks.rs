//! No code may add a process-wide lock again: one `static Mutex<()>` makes every person (and every company on a
//! box) queue behind each other's saves. Lock the file or folder instead with `lock_file!(path)`.

use std::path::Path;

fn rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Locks that guard a machine, not data: the PC's package manager runs one job at a time and a PC runs one Ergon.
const MACHINE_LOCKS: [&str; 1] = ["NODE_WORK"];

#[test]
fn no_process_wide_lock_guards_exist() {
    let mut files = Vec::new();
    rust_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    let found: Vec<String> = files
        .iter()
        .flat_map(|f| {
            let text = std::fs::read_to_string(f).unwrap_or_default();
            text.lines().enumerate().filter(|(_, l)| l.contains("static ") && (l.contains(": Mutex<()>") || l.contains(": std::sync::Mutex<()>")) && !MACHINE_LOCKS.iter().any(|m| l.contains(m))).map(|(n, l)| format!("{}:{}: {}", f.display(), n + 1, l.trim())).collect::<Vec<_>>()
        })
        .collect();
    assert!(found.is_empty(), "a process-wide lock makes everyone wait on one another; use lock_file!(path) on the file or folder instead:\n{}", found.join("\n"));
}
