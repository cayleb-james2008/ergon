//! Watching a screen recording: ffmpeg pulls evenly spaced frames, the model
//! (which must accept pictures) writes down what the person does, step by step.

use crate::Config;
use serde_json::{json, Value};
use std::path::Path;
use std::process::Command;

/// Most frames sent to the model for one recording.
const MAX_FRAMES: usize = 16;

pub fn is_video(path: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "mp4" | "webm" | "mov" | "mkv" | "avi" | "m4v")
}

fn ffmpeg() -> String {
    std::env::var("ERGON_FFMPEG").unwrap_or_else(|_| "ffmpeg".into())
}

/// Length of the recording in seconds, read from ffmpeg's own banner.
fn duration_secs(video: &Path) -> Result<f64, String> {
    let out = Command::new(ffmpeg())
        .args(["-hide_banner", "-i"])
        .arg(video)
        .output()
        .map_err(|_| "I cannot watch recordings on this computer yet. A one-time setup by your administrator is needed; nothing is wrong with the recording.".to_string())?;
    let banner = String::from_utf8_lossy(&out.stderr);
    let hms = banner
        .split("Duration: ")
        .nth(1)
        .and_then(|s| s.split(',').next())
        .ok_or("This file does not look like a video Ergon can open.")?;
    let parts: Vec<f64> = hms.trim().split(':').filter_map(|p| p.parse().ok()).collect();
    match parts[..] {
        [h, m, s] if h * 3600.0 + m * 60.0 + s > 0.0 => Ok(h * 3600.0 + m * 60.0 + s),
        _ => Err("This video has no length Ergon can read.".into()),
    }
}

/// Evenly spaced JPEG frames with their time in seconds, first frame included.
/// shortcut: even spacing can miss a step shorter than the gap (about 1/16 of the
/// recording); upgrade to change detection if people send long recordings.
pub fn frames(video: &Path, work_dir: &Path) -> Result<Vec<(f64, Vec<u8>)>, String> {
    let secs = duration_secs(video)?;
    let count = (secs.ceil() as usize).clamp(1, MAX_FRAMES);
    let step = secs / count as f64;
    std::fs::create_dir_all(work_dir).map_err(|e| format!("frames folder: {e}"))?;
    let status = Command::new(ffmpeg())
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(video)
        .args(["-vf", &format!("fps=1/{step:.3},scale='min(1280,iw)':-2"), "-frames:v", &count.to_string(), "-q:v", "4"])
        .arg(work_dir.join("f%02d.jpg"))
        .status()
        .map_err(|e| format!("I could not start the recording reader: {e}"))?;
    if !status.success() {
        return Err("Ergon could not take pictures from this video.".into());
    }
    let mut out = Vec::new();
    for i in 1..=count {
        if let Ok(bytes) = std::fs::read(work_dir.join(format!("f{i:02}.jpg"))) {
            out.push(((i - 1) as f64 * step, bytes));
        }
    }
    if out.is_empty() {
        return Err("Ergon could not take pictures from this video.".into());
    }
    Ok(out)
}

const WATCH_PROMPT: &str = "You are watching a screen recording of someone doing a task at work. You get pictures taken from it in time order. Write what they do as numbered steps a new colleague could follow: which app or window, what they look at, what they click, what they type or copy and where it goes, with the real names and values you can read. Then list anything you could not see clearly as questions. Do not guess values you cannot read.";

/// What the person does in the recording, in plain numbered steps.
pub fn watch(cfg: &Config, video: &Path, note: &str) -> Result<String, String> {
    if crate::llm::is_anthropic_url(&cfg.model_base_url) {
        // shortcut: the Anthropic payload builder keeps text only; add image blocks there if a company uses it.
        return Err("Watching videos works with the OpenAI-style model service for now.".into());
    }
    let work = cfg.data_dir.join(".video_frames").join(format!("w{}", crate::records::now_millis()));
    let shots = frames(video, &work);
    let _ = std::fs::remove_dir_all(&work);
    let shots = shots?;
    let ask = |shots: &[(f64, Vec<u8>)]| {
    let mut content = vec![json!({"type": "text", "text": format!("{} pictures from a {:.0}-second recording.{}", shots.len(), shots.last().map(|s| s.0).unwrap_or(0.0), if note.is_empty() { String::new() } else { format!(" The person says: {note}") })})];
    for (t, jpg) in shots {
        content.push(json!({"type": "text", "text": format!("At {t:.0}s:")}));
        content.push(json!({"type": "image_url", "image_url": {"url": format!("data:image/jpeg;base64,{}", crate::tripwire::base64_encode(jpg))}}));
    }
    let messages = vec![
        json!({"role": "system", "content": format!("{WATCH_PROMPT}\n\nRespond with a JSON object: {{\"steps\": \"<numbered steps>\", \"questions\": \"<what you could not see, or empty>\"}}")}),
        json!({"role": "user", "content": content}),
    ];
    // Thinking over many pictures can use up the whole answer and come back empty: just look.
    crate::llm::think_next_step(false);
    crate::call_model_with_usage(cfg, "ergon-watch", &messages)
    };
    // One more look at every other picture when the full set comes back empty or too large.
    let (reply, _) = ask(&shots)
        .or_else(|_| ask(&shots.iter().step_by(2).cloned().collect::<Vec<_>>()))
        .map_err(|e| format!("The model could not look at the video: {e}"))?;
    let steps = text(&reply["steps"]);
    if steps.trim().is_empty() {
        return Err("The model gave no steps for this video.".into());
    }
    let questions = text(&reply["questions"]);
    Ok(format!(
        "What the person does in the video ({} pictures over {:.0} seconds):\n{steps}{}",
        shots.len(),
        shots.last().map(|s| s.0).unwrap_or(0.0),
        if questions.trim().is_empty() { String::new() } else { format!("\n\nNot clear from the video:\n{questions}") }
    ))
}

/// Models sometimes answer a list where text was asked for.
fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().map(|i| i.as_str().map(str::to_string).unwrap_or_else(|| i.to_string())).collect::<Vec<_>>().join("\n"),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_evenly_spaced_and_capped() {
        let dir = std::env::temp_dir().join(format!("ergon-video-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clip = dir.join("clip.mp4");
        let made = Command::new(ffmpeg())
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=duration=40:size=320x240:rate=5", "-pix_fmt", "yuv420p"])
            .arg(&clip)
            .status();
        if !made.is_ok_and(|s| s.success()) {
            eprintln!("ffmpeg not installed; skipping");
            return;
        }
        let shots = frames(&clip, &dir.join("f")).unwrap();
        assert_eq!(shots.len(), MAX_FRAMES);
        assert_eq!(shots[0].0, 0.0);
        assert!((shots[1].0 - 2.5).abs() < 0.01);
        assert!(shots.iter().all(|(_, b)| b.starts_with(&[0xFF, 0xD8])), "jpeg frames");
        std::fs::write(dir.join("not.mp4"), "hello").unwrap();
        assert!(frames(&dir.join("not.mp4"), &dir.join("g")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
