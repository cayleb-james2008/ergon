//! Tells the people in a space, at once, that something in it changed, so their open windows refresh by themselves
//! instead of asking every few seconds. The events ride the stream every window already holds open.

use crate::sse::RunEventBus;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

type Registry<T> = OnceLock<Mutex<HashMap<PathBuf, T>>>;

/// One bus per Ergon data folder (a test process can run several servers).
static BUSES: Registry<RunEventBus> = OnceLock::new();
/// Who is in each space, by its folder, so a busy chat does not read space.json on every message.
static MEMBERS: Registry<Vec<String>> = OnceLock::new();

fn registry<T>(r: &'static Registry<T>) -> std::sync::MutexGuard<'static, HashMap<PathBuf, T>> {
    r.get_or_init(Default::default).lock().unwrap_or_else(|p| p.into_inner())
}

pub fn attach(root: &Path, bus: &RunEventBus) {
    registry(&BUSES).insert(root.to_path_buf(), bus.clone());
}

/// The people in a space changed (or the space did): forget who was in it.
pub fn forget(sdir: &Path) {
    registry(&MEMBERS).remove(sdir);
}

/// Something in this space (by its folder `<root>/spaces/<id>`) changed; `what` says roughly what.
pub fn touch_dir(sdir: &Path, what: &str, also: &[String]) {
    let (Some(id), Some(root)) = (sdir.file_name().and_then(|n| n.to_str()), sdir.parent().and_then(Path::parent)) else { return };
    let Some(bus) = registry(&BUSES).get(root).cloned() else { return };
    let cached = registry(&MEMBERS).get(sdir).cloned();
    let people = cached.unwrap_or_else(|| {
        let p: Vec<String> = crate::spaces::load(root, id).map(|s| std::iter::once(s.host.clone()).chain(s.members.keys().cloned()).collect()).unwrap_or_default();
        registry(&MEMBERS).insert(sdir.to_path_buf(), p.clone());
        p
    });
    let mut all: Vec<&String> = people.iter().chain(also).collect();
    all.sort();
    all.dedup();
    for p in all {
        bus.publish("space_changed", p, "", id, serde_json::json!({"space": id, "what": what}));
    }
}

pub fn touch(root: &Path, id: &str, what: &str) {
    touch_dir(&crate::spaces::dir(root, id), what, &[]);
}

/// A chat store was saved: if it is a space's own chat (`<root>/spaces/<id>/threads.json`), its people hear of it.
pub fn saved(path: &Path) {
    if let Some(dir) = path.parent().filter(|d| d.parent().and_then(Path::file_name).is_some_and(|n| n == "spaces")) {
        touch_dir(dir, "chat", &[]);
    }
}
