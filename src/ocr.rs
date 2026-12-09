//! Reading scanned pages with the optional document-reading add-on
//! (Baidu Unlimited-OCR on llama.cpp, installed by `scripts/install-ocr.sh`).
//! Off unless installed. None of the vendor's Python runs: only model weights
//! and a pinned llama.cpp binary.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime};

// shortcut: a fixed cap, raise it or queue in the background when long scans show up.
pub const MAX_PAGES: usize = 50;
const PAGE_LIMIT: Duration = Duration::from_secs(600);
type Last = Option<((PathBuf, SystemTime, u64, Vec<usize>), Vec<String>)>;
/// A run needs about 8 GB of memory, so only one at a time. Keeps the last result,
/// so reading on through a long scan does not read it all again.
static BUSY: Mutex<Last> = Mutex::new(None);

const NOT_INSTALLED: &str = "Reading scanned pages needs the document-reading add-on, which is not installed. An administrator can add it with scripts/install-ocr.sh (on a server: ergon-install-ocr /data) (about 4 GB of disk, 8 GB of memory while reading).";

fn addon_dir() -> PathBuf {
    std::env::var_os("ERGON_OCR_DIR").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("ERGON_DATA_DIR").unwrap_or_else(|| "data".into())).join("ocr")
    })
}

pub fn installed() -> bool {
    let d = addon_dir();
    ["llama/llama-mtmd-cli", "model.gguf", "mmproj.gguf"].iter().all(|f| d.join(f).is_file())
}

pub fn is_picture(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| ["png", "jpg", "jpeg"].contains(&e.to_ascii_lowercase().as_str()))
}

/// The text of each page of a scanned PDF (or of one picture), in order. Table rows read `a | b | c`.
pub fn ocr_pdf_pages(path: &Path) -> Result<Vec<String>, String> {
    Ok(scan(path, &[])?.iter().map(|p| plain(p)).collect())
}

fn tesseract_image(path: &Path) -> Result<String, String> {
    let mut cmd = Command::new("tesseract");
    cmd.arg(path).arg("stdout").arg("--psm").arg("6");
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("tesseract unavailable: {e}"))?;
    let start = Instant::now();
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(s) if s.success() => {
                let out = child
                    .wait_with_output()
                    .map_err(|e| e.to_string())?;
                return Ok(String::from_utf8_lossy(&out.stdout).trim().to_string());
            }
            Some(s) => return Err(format!("tesseract failed ({s})")),
            None if start.elapsed() > Duration::from_secs(30) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("tesseract timed out".into());
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Extract text from a photo/scan or PDF, using the installed document-reading add-on first
/// and falling back to PDF text layer or local `tesseract` when available.
pub fn extract_text_with_fallback(path: &Path) -> Result<String, String> {
    if is_picture(path) {
        if installed() {
            return Ok(ocr_pdf_pages(path)?.join("\n\n"));
        }
        return tesseract_image(path);
    }
    let pages = typed_pages(path)?;
    if installed() {
        return Ok(fill(path, pages)?.join("\n\n"));
    }
    let non_empty: Vec<String> = pages
        .into_iter()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    if !non_empty.is_empty() {
        return Ok(non_empty.join("\n\n"));
    }
    static FALLBACK_SEQ: AtomicU32 = AtomicU32::new(0);
    let tmp = std::env::temp_dir().join(format!(
        "ergon-tess-{}-{}",
        std::process::id(),
        FALLBACK_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let out = (|| -> Result<String, String> {
        let images = rasterize(path, &tmp, &[])?;
        let mut texts = Vec::new();
        for img in images {
            let txt = tesseract_image(&img)?;
            if !txt.is_empty() {
                texts.push(txt);
            }
        }
        if texts.is_empty() {
            Err(NOT_INSTALLED.into())
        } else {
            Ok(texts.join("\n\n"))
        }
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    out
}

/// Each page's text: the PDF's own text where it has one, the add-on's reading
/// where it does not. Blank pages stay blank when the add-on is not installed.
pub fn document_pages(path: &Path) -> Result<Vec<String>, String> {
    if is_picture(path) {
        return ocr_pdf_pages(path);
    }
    fill(path, typed_pages(path)?)
}

fn typed_pages(path: &Path) -> Result<Vec<String>, String> {
    crate::docs::extract_pdf_pages_isolated(std::fs::read(path).map_err(|e| e.to_string())?)
}

fn fill(path: &Path, mut pages: Vec<String>) -> Result<Vec<String>, String> {
    let blank: Vec<usize> = (1..=pages.len()).filter(|n| pages[n - 1].trim().is_empty()).collect();
    if blank.is_empty() || !installed() {
        return Ok(pages);
    }
    match scan(path, &blank) {
        Ok(read) => blank.iter().zip(read).for_each(|(n, text)| pages[n - 1] = plain(&text)),
        // A typed document with a few unreadable pages is still worth having.
        Err(e) if blank.len() == pages.len() => return Err(e),
        Err(_) => {}
    }
    Ok(pages)
}

/// What `read_file` shows for a picture of a page or a PDF with scanned pages; `None` leaves it to the usual reader.
pub fn view(path: &Path, rel: &str) -> Option<Result<String, String>> {
    let pages = if is_picture(path) {
        ocr_pdf_pages(path)
    } else {
        if !installed() {
            return None;
        }
        let typed = typed_pages(path).ok()?;
        if !typed.iter().any(|p| p.trim().is_empty()) {
            return None;
        }
        fill(path, typed)
    };
    Some(pages.map(|p| format!("({} page(s) of {rel}, scanned ones read by the add-on)\n{}", p.len(), p.join("\n\n"))).map_err(|e| format!("{rel}: {e}")))
}

/// The reader's raw output, tables as HTML, for the given page numbers (none: every page).
fn scan(path: &Path, only: &[usize]) -> Result<Vec<String>, String> {
    if !installed() {
        return Err(NOT_INSTALLED.into());
    }
    if only.len() > MAX_PAGES {
        return Err(format!("more than {MAX_PAGES} scanned pages; split the file first"));
    }
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    let stamp = (path.to_path_buf(), meta.modified().map_err(|e| e.to_string())?, meta.len(), only.to_vec());
    let mut last = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, pages)) = last.as_ref().filter(|(s, _)| *s == stamp) {
        return Ok(pages.clone());
    }
    static RUN: AtomicU32 = AtomicU32::new(0);
    let tmp = std::env::temp_dir().join(format!("ergon-ocr-{}-{}", std::process::id(), RUN.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&tmp);
    let mut make = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.create(&tmp).map_err(|e| format!("temporary folder: {e}"))?;
    let out = read_pages(path, &tmp, only);
    let _ = std::fs::remove_dir_all(&tmp);
    let pages = out?;
    *last = Some((stamp, pages.clone()));
    Ok(pages)
}

fn read_pages(path: &Path, tmp: &Path, only: &[usize]) -> Result<Vec<String>, String> {
    let is_pdf = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    let images = if is_pdf { rasterize(path, tmp, only)? } else { vec![path.to_path_buf()] };
    let d = addon_dir();
    images
        .iter()
        .enumerate()
        .map(|(i, image)| {
            let mut cmd = Command::new(d.join("llama/llama-mtmd-cli"));
            cmd.arg("-m").arg(d.join("model.gguf")).arg("--mmproj").arg(d.join("mmproj.gguf")).arg("--image").arg(image);
            // The settings the model's llama.cpp converter documents; the DRY ones stop repeat loops.
            cmd.args(["-p", "document parsing.", "--chat-template", "deepseek-ocr", "--no-jinja", "-ngl", "0", "--no-mmproj-offload"]);
            cmd.args(["--temp", "0", "--flash-attn", "off", "--no-warmup", "-c", "16384", "-n", "4096"]);
            cmd.args(["--dry-multiplier", "0.8", "--dry-base", "1.75", "--dry-allowed-length", "35", "--dry-penalty-last-n", "128", "--dry-sequence-breaker", "none"]);
            run(cmd, &tmp.join("page.txt")).map(|t| clean(&t)).map_err(|e| format!("page {}: {e}", i + 1))
        })
        .collect()
}

fn rasterize(pdf: &Path, tmp: &Path, only: &[usize]) -> Result<Vec<PathBuf>, String> {
    // One run for the whole file, or one per wanted page.
    let ranges: Vec<(usize, usize)> = if only.is_empty() { vec![(1, MAX_PAGES + 1)] } else { only.iter().map(|&n| (n, n)).collect() };
    for (from, to) in ranges {
        let mut cmd = Command::new("pdftoppm");
        // -scale-to bounds the picture size whatever page size the file claims.
        cmd.args(["-png", "-scale-to", "1650", "-f", &from.to_string(), "-l", &to.to_string()]).arg(pdf).arg(tmp.join("p"));
        run(cmd, &tmp.join("raster.txt")).map_err(|e| format!("could not open the PDF (needs poppler-utils): {e}"))?;
    }
    let mut pages: Vec<PathBuf> = std::fs::read_dir(tmp)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .collect();
    pages.sort(); // pdftoppm zero-pads page numbers
    match pages.len() {
        0 => Err("the PDF has no pages".into()),
        n if n > MAX_PAGES => Err(format!("the PDF has more than {MAX_PAGES} pages; split it first")),
        _ => Ok(pages),
    }
}

/// Runs a command with a time limit and returns what it printed.
fn run(mut cmd: Command, out: &Path) -> Result<String, String> {
    let file = std::fs::File::create(out).map_err(|e| e.to_string())?;
    let mut child = cmd.stdin(Stdio::null()).stdout(file).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    let start = Instant::now();
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(s) if s.success() => break,
            Some(s) => return Err(format!("the reader stopped ({s})")),
            None if start.elapsed() > PAGE_LIMIT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("took too long".into());
            }
            None => std::thread::sleep(Duration::from_millis(200)),
        }
    }
    std::fs::read(out).map(|b| String::from_utf8_lossy(&b).into_owned()).map_err(|e| e.to_string())
}

/// Drops the layout boxes (`<|det|>text [1, 2, 3, 4]<|/det|>`) the model puts before each block.
fn clean(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some(a) = rest.find("<|det|>") {
        out.push_str(&rest[..a]);
        rest = match rest[a..].find("<|/det|>") {
            Some(b) => &rest[a + b + "<|/det|>".len()..],
            None => &rest[a + "<|det|>".len()..],
        };
    }
    out.push_str(rest);
    out.trim().to_string()
}

fn plain(page: &str) -> String {
    let mut out = String::new();
    for (i, part) in page.split("<table>").enumerate() {
        match part.split_once("</table>").filter(|_| i > 0) {
            Some((table, after)) => {
                for row in table.split("</tr>").map(cells).filter(|r| !r.is_empty()) {
                    out.push_str(&row.join(" | "));
                    out.push('\n');
                }
                out.push_str(after);
            }
            None => out.push_str(part),
        }
    }
    out.trim().to_string()
}

/// The tables of a scanned document, as rows.
pub fn document_tables(path: &Path) -> Result<Vec<Vec<Vec<String>>>, String> {
    Ok(tables(&scan(path, &[])?))
}

/// The tables in the pages, as rows. A table carried over to the next page
/// (same header row) is joined to the first one.
fn tables(pages: &[String]) -> Vec<Vec<Vec<String>>> {
    let mut out: Vec<Vec<Vec<String>>> = Vec::new();
    for table in pages.iter().flat_map(|p| p.split("<table>").skip(1)) {
        let table = table.split("</table>").next().unwrap_or("");
        let rows: Vec<Vec<String>> = table.split("</tr>").map(cells).filter(|r| !r.is_empty()).collect();
        if rows.is_empty() {
            continue;
        }
        match out.iter_mut().find(|t| t[0] == rows[0]) {
            Some(t) => t.extend(rows.into_iter().skip(1)),
            None => out.push(rows),
        }
    }
    out
}

fn cells(row: &str) -> Vec<String> {
    row.split("</td>")
        .filter_map(|c| c.find("<td").and_then(|i| c[i..].split_once('>')))
        .map(|(_, v)| v.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&").trim().to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_go_and_tables_become_rows() {
        let page = |rows: &str| clean(&format!("<|det|>table [1, 2]<|/det|><table><tr><td>Item</td><td>Price</td></tr>{rows}</table>"));
        let pages = [page("<tr><td>Gloves, box</td><td>8.75</td></tr>"), page("<tr><td>=1+1</td><td>A &amp; B</td></tr>")];
        assert!(!pages[0].contains("det|"));
        let t = tables(&pages);
        assert_eq!(t.len(), 1);
        assert_eq!(t[0], [["Item", "Price"], ["Gloves, box", "8.75"], ["=1+1", "A & B"]]);
        assert_eq!(plain(&pages[0]), "Item | Price\nGloves, box | 8.75");
    }
}
