//! Where the facts come from: the MCP registry and npm to find tools, npm and the code host to describe one,
//! the public advisory database to check what it installs. Every address can be pointed at a stand-in
//! (tests and proofs); every request goes through Ergon's own egress guard.

use super::checks::{licence_ok, Advisory, Facts, Repo};
use crate::tripwire;
use serde_json::{json, Value};
use std::io::Read;
use std::path::Path;
use std::time::Duration;

const DAY_MS: u64 = 86_400_000;
const PACKUMENT_CAP: usize = 12 << 20;
const TARBALL_CAP: usize = 25 << 20;
const FILE_CAP: usize = 4 << 20;
const FILES_CAP: usize = 12 << 20;

#[derive(Clone)]
pub struct Sources {
    pub registry: String,
    pub npm: String,
    pub downloads: String,
    pub github: String,
    pub osv: String,
    pub github_token: Option<String>,
}

impl Sources {
    pub fn live() -> Self {
        let get = |k: &str, d: &str| std::env::var(k).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| d.to_string());
        Self {
            registry: get("ERGON_VET_REGISTRY", "https://registry.modelcontextprotocol.io"),
            npm: get("ERGON_VET_NPM", "https://registry.npmjs.org"),
            downloads: get("ERGON_VET_DOWNLOADS", "https://api.npmjs.org"),
            github: get("ERGON_VET_GITHUB", "https://api.github.com"),
            osv: get("ERGON_VET_OSV", "https://api.osv.dev"),
            github_token: std::env::var("ERGON_VET_GITHUB_TOKEN").ok().filter(|t| !t.is_empty()),
        }
    }
}

fn agent(dir: &Path, url: &str) -> Result<ureq::Agent, String> {
    let ok = url.starts_with("https://") || (url.starts_with("http://") && crate::is_loopback_url(url));
    if !ok {
        return Err(format!("{url} must be an https address"));
    }
    tripwire::check_egress_for(dir, url, "connector")?;
    if let Some((host, port)) = crate::parse_url_host_port(url) {
        tripwire::check_egress_host_for(dir, &host, port, "connector")?;
    }
    Ok(tripwire::guarded_connector_builder_for(dir).timeout_connect(Duration::from_secs(10)).timeout_read(Duration::from_secs(30)).build())
}

fn read_capped(resp: ureq::Response, cap: usize, what: &str) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    resp.into_reader().take(cap as u64 + 1).read_to_end(&mut buf).map_err(|e| format!("reading {what}: {e}"))?;
    if buf.len() > cap {
        return Err(format!("{what} is larger than {} MB", cap >> 20));
    }
    Ok(buf)
}

fn get(dir: &Path, url: &str, cap: usize, token: Option<&str>) -> Result<Vec<u8>, String> {
    let mut req = agent(dir, url)?.get(url).set("User-Agent", concat!("ergon/", env!("CARGO_PKG_VERSION"))).set("Accept", "application/json");
    if let Some(t) = token {
        req = req.set("Authorization", &format!("Bearer {t}"));
    }
    match req.call() {
        Ok(r) => read_capped(r, cap, url),
        Err(ureq::Error::Status(c, _)) => Err(format!("HTTP {c} from {url}")),
        Err(e) => Err(format!("{url}: {e}")),
    }
}

fn get_json(dir: &Path, url: &str, cap: usize, token: Option<&str>) -> Result<Value, String> {
    serde_json::from_slice(&get(dir, url, cap, token)?).map_err(|e| format!("{url} did not answer with JSON: {e}"))
}

fn enc(s: &str) -> String {
    crate::auth::url_encode_component(s)
}

/// A tool found by search, before anything is checked.
#[derive(Clone, Debug)]
pub struct Candidate {
    pub package: String,
    pub description: String,
    pub found_in: &'static str,
    /// Account keys it asks for to work at all (the registry lists them).
    pub needs_keys: Vec<String>,
}

/// Tools that might do the job: the MCP registry's npm packages and npm's own search, best match first.
pub fn search(dir: &Path, src: &Sources, words: &[String]) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = Vec::new();
    for w in words.iter().take(3) {
        if let Ok(v) = get_json(dir, &format!("{}/v0.1/servers?search={}&version=latest&limit=30", src.registry, enc(w)), 4 << 20, None) {
            for e in v["servers"].as_array().into_iter().flatten() {
                let s = if e["server"].is_object() { &e["server"] } else { e };
                let Some(pkg) = s["packages"].as_array().into_iter().flatten().find(|p| p["registryType"] == "npm") else { continue };
                let name = pkg["identifier"].as_str().unwrap_or("").trim();
                let keys = pkg["environmentVariables"].as_array().into_iter().flatten().filter(|v| v["isRequired"] == true).filter_map(|v| v["name"].as_str().map(str::to_string)).collect();
                if is_package_name(name) && !out.iter().any(|c| c.package == name) {
                    out.push(Candidate { package: name.to_string(), description: s["description"].as_str().unwrap_or("").to_string(), found_in: "the MCP registry", needs_keys: keys });
                }
            }
        }
        if let Ok(v) = get_json(dir, &format!("{}/-/v1/search?text={}&size=15", src.npm, enc(&format!("{w} keywords:mcp"))), 4 << 20, None) {
            for o in v["objects"].as_array().into_iter().flatten() {
                let p = &o["package"];
                let name = p["name"].as_str().unwrap_or("");
                if is_package_name(name) && !out.iter().any(|c| c.package == name) {
                    out.push(Candidate { package: name.to_string(), description: p["description"].as_str().unwrap_or("").to_string(), found_in: "npm", needs_keys: vec![] });
                }
            }
        }
    }
    out
}

/// A name npm would accept, and nothing that could reach a path or a command line.
pub fn is_package_name(n: &str) -> bool {
    let ok = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.');
    let (scope, rest) = match n.strip_prefix('@') {
        Some(r) => match r.split_once('/') {
            Some((s, p)) => (Some(s), p),
            None => return false,
        },
        None => (None, n),
    };
    !n.is_empty() && n.len() <= 120 && rest.chars().all(ok) && !rest.starts_with(['.', '_', '-']) && scope.is_none_or(|s| !s.is_empty() && s.chars().all(ok))
}

/// Everything about one tool at one version that can be read without installing it.
pub struct Looked {
    pub facts: Facts,
    /// The program the tool starts, as written in its package.json (`bin`).
    pub bin: Option<String>,
}

fn days(ms: u64) -> u64 {
    ms / DAY_MS
}

/// ISO 8601 "2024-05-17T10:22:31.000Z" to milliseconds since 1970.
fn parse_time(s: &str) -> Option<u64> {
    let (y, mo, d): (i64, i64, i64) = (s.get(0..4)?.parse().ok()?, s.get(5..7)?.parse().ok()?, s.get(8..10)?.parse().ok()?);
    let (h, mi, sec): (i64, i64, i64) = (s.get(11..13).and_then(|x| x.parse().ok()).unwrap_or(0), s.get(14..16).and_then(|x| x.parse().ok()).unwrap_or(0), s.get(17..19).and_then(|x| x.parse().ok()).unwrap_or(0));
    // Days from civil date (Howard Hinnant's algorithm).
    let (y, m) = if mo <= 2 { (y - 1, mo + 9) } else { (y, mo - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(((days * 24 + h) * 60 + mi) * 60 + sec).ok().map(|s| s * 1000)
}

fn age(now: u64, then: Option<&str>) -> u64 {
    then.and_then(parse_time).map_or(0, |t| days(now.saturating_sub(t)))
}

/// "git+https://github.com/o/r.git", "github:o/r", "git@github.com:o/r.git" to ("o", "r").
fn github_repo(url: &str) -> Option<(String, String)> {
    let u = url.trim().trim_start_matches("git+").trim_end_matches(".git").trim_end_matches('/');
    let rest = u.strip_prefix("github:").map(str::to_string).or_else(|| {
        ["https://github.com/", "http://github.com/", "git://github.com/", "ssh://git@github.com/", "git@github.com:"].iter().find_map(|p| u.strip_prefix(p)).map(str::to_string)
    })?;
    let mut parts = rest.split('/');
    let (owner, repo) = (parts.next()?, parts.next()?);
    let ok = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    (ok(owner) && ok(repo)).then(|| (owner.to_string(), repo.to_string()))
}

fn declared_licence(v: &Value) -> String {
    let one = |l: &Value| l.as_str().map(str::to_string).or_else(|| l["type"].as_str().map(str::to_string));
    one(&v["license"]).or_else(|| v["licenses"].as_array().and_then(|a| a.first()).and_then(one)).unwrap_or_default()
}

/// The newest ordinary release that has been out at least three days: a version published this minute is
/// skipped (the usual way a hijacked package spreads), and is taken once others have had time to notice.
fn settled_version(pk: &Value, now: u64) -> Option<String> {
    let mut all: Vec<(u64, &str)> = pk["versions"].as_object()?.keys().filter(|v| !v.contains('-')).filter_map(|v| Some((pk["time"][v].as_str().and_then(parse_time)?, v.as_str()))).collect();
    all.sort_by(|a, b| b.cmp(a));
    all.iter().find(|(t, _)| now.saturating_sub(*t) >= 3 * DAY_MS).or_else(|| all.first()).map(|(_, v)| v.to_string()).or_else(|| pk["dist-tags"]["latest"].as_str().map(str::to_string))
}

/// Reads the tool from npm and its code host. `version` None means the newest.
pub fn look(dir: &Path, src: &Sources, now: u64, package: &str, version: Option<&str>) -> Result<Looked, String> {
    let pk = get_json(dir, &format!("{}/{}", src.npm, package.replacen('/', "%2F", 1)), PACKUMENT_CAP, None).map_err(|e| format!("could not read {package} on npm ({e})"))?;
    let version = version.map(str::to_string).or_else(|| settled_version(&pk, now)).ok_or("npm lists no version of it")?;
    let v = &pk["versions"][&version];
    if !v.is_object() {
        return Err(format!("npm has no version {version} of {package}"));
    }
    let mut f = Facts { package: package.to_string(), version: version.clone(), description: v["description"].as_str().unwrap_or("").chars().take(300).collect(), ..Default::default() };
    f.licence = Some(declared_licence(v)).filter(|l| !l.is_empty()).unwrap_or_else(|| declared_licence(&pk));
    f.age_days = age(now, pk["time"]["created"].as_str());
    f.version_age_days = age(now, pk["time"][&version].as_str());
    f.releases = pk["versions"].as_object().map_or(0, |m| m.len());
    f.maintainers = pk["maintainers"].as_array().map_or(0, |m| m.len());
    f.dependencies = v["dependencies"].as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
    f.downloads_month = get_json(dir, &format!("{}/downloads/point/last-month/{}", src.downloads, package), 1 << 16, None).ok().and_then(|d| d["downloads"].as_u64());

    let repo_url = v["repository"]["url"].as_str().or_else(|| v["repository"].as_str()).or_else(|| pk["repository"]["url"].as_str());
    if let Some((owner, name)) = repo_url.and_then(github_repo) {
        match code_page(dir, src, &owner, &name) {
            Ok(r) => {
                f.repo_licence = r["license"]["spdx_id"].as_str().map(str::to_string);
                f.repo = Some(Repo {
                    url: format!("https://github.com/{owner}/{name}"),
                    owner: r["owner"]["login"].as_str().unwrap_or(&owner).to_string(),
                    stars: r["stargazers_count"].as_u64().unwrap_or(0),
                    age_days: age(now, r["created_at"].as_str()),
                    idle_days: age(now, r["pushed_at"].as_str()),
                    archived: r["archived"] == true,
                });
            }
            // A page that is gone is a reason to refuse; a code host that did not answer is not an answer.
            Err(e) if e.contains("HTTP 404") => {}
            Err(e) => return Err(format!("could not look up its code page right now ({e})")),
        }
    }

    let tarball = v["dist"]["tarball"].as_str().ok_or("npm gives no download for that version")?;
    let bytes = get(dir, tarball, TARBALL_CAP, None).map_err(|e| format!("could not download {package}@{version} ({e})"))?;
    let want = v["dist"]["integrity"].as_str().ok_or("npm gives no checksum for that version")?;
    if !integrity_matches(&bytes, want) {
        return Err(format!("the download of {package}@{version} does not match the checksum npm lists for it"));
    }
    let tarball_files = untar_gz(&bytes)?;
    let manifest = tarball_files.iter().find(|(p, _)| p == "package.json").and_then(|(_, b)| serde_json::from_slice::<Value>(b).ok()).ok_or("the download holds no package.json")?;
    // What runs is the package.json inside the download, which can differ from the one npm lists.
    f.install_scripts = ["preinstall", "install", "postinstall"].iter().filter(|s| manifest["scripts"][**s].is_string()).map(|s| s.to_string()).collect();
    if manifest["gypfile"] == true && f.install_scripts.is_empty() {
        f.install_scripts.push("native build".to_string());
    }
    let listed = declared_licence(&manifest);
    if !listed.is_empty() && f.licence != listed {
        f.licence = listed;
    }
    // "SEE LICENSE IN LICENSE" names nothing; the code page's own reading of that file does.
    if f.licence.to_ascii_lowercase().contains("see license") {
        if let Some(r) = f.repo_licence.as_deref().filter(|r| licence_ok(r)) {
            f.licence = r.to_string();
        }
    }
    let bin = match &manifest["bin"] {
        Value::String(s) => Some(s.clone()),
        Value::Object(m) => m.get(package.rsplit('/').next().unwrap_or(package)).or_else(|| m.values().next()).and_then(|b| b.as_str()).map(str::to_string),
        _ => None,
    };
    let mut total = 0;
    for (path, body) in &tarball_files {
        let code = [".js", ".mjs", ".cjs", ".ts", ".json", ".sh", ".ps1"].iter().any(|e| path.ends_with(e)) && !path.contains("node_modules/");
        if code && body.len() <= FILE_CAP && total + body.len() <= FILES_CAP {
            total += body.len();
            f.files.push((path.clone(), String::from_utf8_lossy(body).into_owned()));
        }
    }
    Ok(Looked { facts: f, bin })
}

/// The code host's description of a repository, kept for an hour so a busy day does not use up its request limit.
fn code_page(dir: &Path, src: &Sources, owner: &str, name: &str) -> Result<Value, String> {
    static SEEN: std::sync::Mutex<Vec<(String, std::time::Instant, Value)>> = std::sync::Mutex::new(Vec::new());
    let url = format!("{}/repos/{owner}/{name}", src.github);
    if let Some(v) = SEEN.lock().unwrap_or_else(|p| p.into_inner()).iter().find(|(u, t, _)| *u == url && t.elapsed() < Duration::from_secs(3600)) {
        return Ok(v.2.clone());
    }
    let v = get_json(dir, &url, 1 << 20, src.github_token.as_deref())?;
    let mut seen = SEEN.lock().unwrap_or_else(|p| p.into_inner());
    seen.retain(|(_, t, _)| t.elapsed() < Duration::from_secs(3600));
    seen.push((url, std::time::Instant::now(), v.clone()));
    Ok(v)
}

fn integrity_matches(bytes: &[u8], want: &str) -> bool {
    let Some(b64) = want.strip_prefix("sha512-") else { return false };
    let sum = ring::digest::digest(&ring::digest::SHA512, bytes);
    tripwire::base64_decode(b64).is_some_and(|w| w == sum.as_ref())
}

/// Reads the files of a .tgz (an npm download) into memory; paths lose their first folder ("package/").
pub fn untar_gz(gz: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let bad = || "the download is not a readable package".to_string();
    if gz.len() < 18 || gz[0] != 0x1f || gz[1] != 0x8b || gz[2] != 8 {
        return Err(bad());
    }
    let flags = gz[3];
    let mut at = 10;
    if flags & 4 != 0 {
        at += 2 + usize::from(*gz.get(at).ok_or_else(bad)?) + usize::from(*gz.get(at + 1).ok_or_else(bad)?) * 256;
    }
    for bit in [8, 16] {
        if flags & bit != 0 {
            at += gz.get(at..).ok_or_else(bad)?.iter().position(|b| *b == 0).ok_or_else(bad)? + 1;
        }
    }
    if flags & 2 != 0 {
        at += 2;
    }
    let tar = miniz_oxide::inflate::decompress_to_vec_with_limit(gz.get(at..gz.len() - 8).ok_or_else(bad)?, 200 << 20).map_err(|_| bad())?;
    let (mut files, mut pos, mut long_name) = (Vec::new(), 0usize, None::<String>);
    while pos + 512 <= tar.len() && tar[pos] != 0 {
        let h = &tar[pos..pos + 512];
        let text = |r: std::ops::Range<usize>| String::from_utf8_lossy(&h[r]).trim_end_matches('\0').trim().to_string();
        let size = usize::from_str_radix(text(124..136).trim(), 8).map_err(|_| bad())?;
        let body = tar.get(pos + 512..pos + 512 + size).ok_or_else(bad)?;
        pos += 512 + size.div_ceil(512) * 512;
        let mut name = text(0..100);
        if h[345] != 0 && &h[257..262] == b"ustar" {
            name = format!("{}/{name}", text(345..500));
        }
        match h[156] {
            b'L' => long_name = Some(String::from_utf8_lossy(body).trim_end_matches('\0').to_string()),
            b'0' | 0 => {
                let name = long_name.take().unwrap_or(name);
                let rel = name.split_once('/').map_or(name.as_str(), |(_, r)| r);
                if !rel.is_empty() && !rel.split('/').any(|s| s == "..") && !rel.starts_with('/') {
                    files.push((rel.to_string(), body.to_vec()));
                }
            }
            _ => {}
        }
    }
    Ok(files)
}

/// What the advisory database says about each `(name, version)`: ids that name a real problem with it.
pub fn advisories(dir: &Path, src: &Sources, parts: &[(String, String)]) -> Result<Vec<Advisory>, String> {
    let mut out = Vec::new();
    for chunk in parts.chunks(500) {
        let q: Vec<Value> = chunk.iter().map(|(n, v)| json!({"package": {"name": n, "ecosystem": "npm"}, "version": v})).collect();
        let url = format!("{}/v1/querybatch", src.osv);
        let resp = agent(dir, &url)?
            .post(&url)
            .set("User-Agent", concat!("ergon/", env!("CARGO_PKG_VERSION")))
            .send_json(json!({"queries": q}))
            .map_err(|e| format!("advisory check: {e}"))?;
        let v: Value = serde_json::from_slice(&read_capped(resp, 8 << 20, "the advisory answer")?).map_err(|e| format!("advisory check: {e}"))?;
        for (i, r) in v["results"].as_array().into_iter().flatten().enumerate() {
            for a in r["vulns"].as_array().into_iter().flatten() {
                let id = a["id"].as_str().unwrap_or("").to_string();
                out.push(Advisory { malware: id.starts_with("MAL-"), id, package: chunk[i].0.clone() });
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_names_cannot_smuggle_paths_or_flags() {
        for ok in ["left-pad", "@scope/pkg-name", "a.b_c"] {
            assert!(is_package_name(ok), "{ok}");
        }
        for bad in ["", "../x", "-rf", "a b", "@scope", "@/x", "Upper", "a;b", "pkg@1.0.0", "a/b", ".hidden", "https://x.example/p.tgz"] {
            assert!(!is_package_name(bad), "{bad}");
        }
    }

    #[test]
    fn repository_addresses_in_every_npm_spelling_are_understood() {
        for u in ["git+https://github.com/acme/tool.git", "github:acme/tool", "git@github.com:acme/tool.git", "https://github.com/acme/tool/", "git://github.com/acme/tool.git"] {
            assert_eq!(github_repo(u), Some(("acme".into(), "tool".into())), "{u}");
        }
        assert_eq!(github_repo("https://gitlab.com/acme/tool"), None);
        assert_eq!(github_repo("https://github.com/acme"), None);
    }

    #[test]
    fn dates_turn_into_days() {
        let t = parse_time("2024-05-17T10:22:31.000Z").unwrap();
        assert_eq!(t / 1000, 1_715_941_351);
        assert_eq!(age(t + 40 * DAY_MS, Some("2024-05-17T10:22:31.000Z")), 40);
        assert_eq!(age(t, None), 0);
    }

    /// A .tgz the way npm makes one: names under "package/", a ustar header per file.
    pub(crate) fn tgz(files: &[(&str, &str)]) -> Vec<u8> {
        let mut tar = Vec::new();
        for (name, body) in files {
            let mut h = [0u8; 512];
            let full = format!("package/{name}");
            h[..full.len()].copy_from_slice(full.as_bytes());
            h[124..135].copy_from_slice(format!("{:011o}", body.len()).as_bytes());
            h[156] = b'0';
            h[257..262].copy_from_slice(b"ustar");
            tar.extend_from_slice(&h);
            tar.extend_from_slice(body.as_bytes());
            tar.resize(tar.len().div_ceil(512) * 512, 0);
        }
        tar.extend_from_slice(&[0u8; 1024]);
        let mut gz = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3];
        // Stored (uncompressed) deflate blocks keep the helper tiny; the reader does not care.
        for (i, chunk) in tar.chunks(60_000).enumerate() {
            let last = (i + 1) * 60_000 >= tar.len();
            gz.push(u8::from(last));
            gz.extend_from_slice(&(chunk.len() as u16).to_le_bytes());
            gz.extend_from_slice(&(!(chunk.len() as u16)).to_le_bytes());
            gz.extend_from_slice(chunk);
        }
        gz.extend_from_slice(&[0u8; 8]);
        gz
    }

    #[test]
    fn a_package_download_is_read_and_a_damaged_one_is_not() {
        let gz = tgz(&[("package.json", "{\"name\":\"x\"}"), ("lib/index.js", "console.log(1)")]);
        let files = untar_gz(&gz).unwrap();
        assert_eq!(files.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), ["package.json", "lib/index.js"]);
        assert_eq!(files[1].1, b"console.log(1)");
        assert!(untar_gz(&gz[..gz.len() / 2]).is_err());
        assert!(untar_gz(b"not a download at all, just text").is_err());
    }

    #[test]
    fn a_download_that_does_not_match_its_checksum_is_refused() {
        let sum = ring::digest::digest(&ring::digest::SHA512, b"abc");
        let good = format!("sha512-{}", b64(sum.as_ref()));
        assert!(integrity_matches(b"abc", &good));
        assert!(!integrity_matches(b"abd", &good));
        assert!(!integrity_matches(b"abc", "sha1-xyz"));
    }

    pub(crate) fn b64(bytes: &[u8]) -> String {
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for c in bytes.chunks(3) {
            let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
            for i in 0..4 {
                out.push(if i <= c.len() { T[((n >> (18 - 6 * i)) & 63) as usize] as char } else { '=' });
            }
        }
        out
    }
}
