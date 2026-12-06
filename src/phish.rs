//! Rule-based check for fake or dangerous email. It reads one message and says how
//! suspicious it looks and why, in plain words. It opens nothing, follows no link and
//! sends nothing. Rules can miss a clever fake and can flag a real message, so a flagged
//! message is held for a person's yes or no rather than thrown away.

pub struct Msg<'a> {
    pub from_name: &'a str,
    pub from_addr: &'a str,
    pub reply_to: &'a [String],
    pub subject: &'a str,
    pub body: &'a str,
    pub has_attachments: bool,
}

/// What the company's own people and domains look like, so impostors can be spotted.
#[derive(Default)]
pub struct Known {
    pub domains: Vec<String>,
    /// Display name and address of each employee.
    pub people: Vec<(String, String)>,
}

pub struct Verdict {
    pub score: u32,
    pub reasons: Vec<String>,
}

/// A message at or above this is held for a person to look at.
pub const HOLD_AT: u32 = 5;

pub fn domain_of(addr: &str) -> String {
    addr.rsplit_once('@').map_or("", |(_, d)| d).trim().trim_end_matches('>').to_ascii_lowercase()
}

fn host_of(url: &str) -> String {
    let rest = url.trim().split_once("://").map_or(url.trim(), |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    host.split(':').next().unwrap_or("").to_ascii_lowercase()
}

/// The last two labels, which is enough to tell "mail.acme.com" from "acme.co".
fn base_domain(host: &str) -> String {
    let parts: Vec<&str> = host.split('.').filter(|p| !p.is_empty()).collect();
    if parts.len() <= 2 { parts.join(".") } else { parts[parts.len() - 2..].join(".") }
}

fn squash(d: &str) -> String {
    d.replace("rn", "m").replace("vv", "w").chars().map(|c| match c { '0' => 'o', '1' | 'l' | 'i' => 'l', '5' => 's', c => c }).collect()
}

fn edit_distance_le1(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let (mut i, mut j, mut diff) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            i += 1;
            j += 1;
            continue;
        }
        diff += 1;
        if diff > 1 {
            return false;
        }
        if a.len() > b.len() { i += 1 } else if b.len() > a.len() { j += 1 } else { i += 1; j += 1 }
    }
    diff + (a.len() - i) + (b.len() - j) <= 1
}

/// Whether `d` is made to look like a company domain without being one.
fn lookalike(d: &str, known: &[String]) -> Option<String> {
    let base = base_domain(d);
    for k in known {
        let kb = base_domain(k);
        if kb == base || kb.len() < 5 {
            continue;
        }
        let (name_a, name_b) = (base.split('.').next().unwrap_or(""), kb.split('.').next().unwrap_or(""));
        if squash(&base) == squash(&kb) || (name_a != name_b && edit_distance_le1(name_a, name_b) && name_b.len() >= 5) || (name_a == name_b && base != kb) {
            return Some(kb);
        }
    }
    None
}

/// Each link as (what the reader sees, where it goes).
fn links(body: &str) -> Vec<(String, String)> {
    let low = body.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = low[at..].find("<a ") {
        let start = at + i;
        let Some(end_tag) = low[start..].find('>') else { break };
        let tag = &body[start..start + end_tag];
        let close = low[start..].find("</a>").map_or(low.len(), |c| start + c);
        let text_start = (start + end_tag + 1).min(close);
        let href = tag.to_ascii_lowercase().find("href=").map(|h| {
            let v = &tag[h + 5..];
            let q = v.chars().next().filter(|c| *c == '"' || *c == '\'');
            match q {
                Some(q) => v[1..].split(q).next().unwrap_or("").to_string(),
                None => v.split_whitespace().next().unwrap_or("").to_string(),
            }
        });
        if let Some(h) = href {
            let text: String = body[text_start..close].chars().filter(|c| *c != '\n').collect();
            let text = strip_tags(&text);
            out.push((text.trim().to_string(), h));
        }
        at = close.max(start + 1);
    }
    for w in body.split_whitespace() {
        let w = w.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '/' && c != ':' && c != '.' && c != '-');
        if (w.starts_with("http://") || w.starts_with("https://")) && !out.iter().any(|(_, h)| h == w) && !body.contains(&format!("href=\"{w}")) {
            out.push((String::new(), w.to_string()));
        }
    }
    out
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in s.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            c if !inside => out.push(c),
            _ => {}
        }
    }
    out
}

fn looks_like_host(t: &str) -> Option<String> {
    let t = t.trim().trim_matches(|c: char| !c.is_ascii_alphanumeric());
    let h = host_of(t);
    (!h.is_empty() && !h.contains(' ') && h.contains('.') && h.rsplit('.').next().is_some_and(|tld| (2..=6).contains(&tld.len()) && tld.chars().all(|c| c.is_ascii_alphabetic()))).then_some(h)
}

const SHORTENERS: [&str; 6] = ["bit.ly", "tinyurl.com", "t.co", "goo.gl", "ow.ly", "is.gd"];
const URGENT: [&str; 9] = ["urgent", "immediately", "within 24 hours", "account suspended", "account will be closed", "verify your account", "password expires", "final notice", "act now"];
const MONEY_OR_LOGIN: [&str; 10] = [
    "wire transfer", "gift card", "new bank details", "updated banking", "change of bank", "payroll", "sign in to", "log in to", "verification code", "confirm your password",
];

pub fn assess(m: &Msg, known: &Known) -> Verdict {
    let mut score = 0u32;
    let mut reasons: Vec<String> = Vec::new();
    let mut add = |pts: u32, why: String| {
        score += pts;
        reasons.push(why);
    };
    let from_dom = domain_of(m.from_addr);
    let is_ours = known.domains.iter().any(|d| base_domain(d) == base_domain(&from_dom));

    // A display name that claims to be someone else.
    let shown = m.from_name.trim();
    if shown.contains('@') && !shown.eq_ignore_ascii_case(m.from_addr) && domain_of(shown) != from_dom {
        add(3, format!("The sender's name shows {shown}, but it came from {}.", m.from_addr));
    }
    if !is_ours {
        if let Some((n, e)) = known.people.iter().find(|(n, _)| n.len() > 3 && shown.eq_ignore_ascii_case(n)) {
            add(4, format!("It says it is from {n}, but it did not come from {n}'s address ({e}); it came from {}.", m.from_addr));
        }
        if let Some(k) = lookalike(&from_dom, &known.domains) {
            add(4, format!("The sender's address ends in {from_dom}, which is made to look like {k}."));
        }
    }
    if let Some(r) = m.reply_to.iter().find(|r| {
        let rd = domain_of(r);
        !rd.is_empty() && base_domain(&rd) != base_domain(&from_dom)
    }) {
        add(2, format!("Replies would go to {r}, not to the sender."));
    }

    // Links that say one thing and go to another.
    let mut mismatch = false;
    let mut odd = false;
    for (text, href) in links(m.body) {
        let host = host_of(&href);
        if host.is_empty() {
            continue;
        }
        if let Some(shown) = looks_like_host(&text) {
            if base_domain(&shown) != base_domain(&host) && !mismatch {
                mismatch = true;
                add(4, format!("A link reads {shown} but goes to {host}."));
            }
        }
        let is_ip = host.split('.').count() == 4 && host.split('.').all(|p| p.parse::<u8>().is_ok());
        if (is_ip || host.contains("xn--") || SHORTENERS.contains(&host.as_str())) && !odd {
            odd = true;
            add(2, format!("A link goes to {host}, which hides where it really leads."));
        }
    }

    // Pressure to hurry, pay or sign in.
    let text = format!("{} {}", m.subject, strip_tags(m.body)).to_ascii_lowercase();
    let urgent: Vec<&str> = URGENT.iter().copied().filter(|w| text.contains(w)).collect();
    if !urgent.is_empty() {
        add(urgent.len().min(2) as u32, format!("It pushes you to hurry (\"{}\").", urgent[0]));
    }
    let money: Vec<&str> = MONEY_OR_LOGIN.iter().copied().filter(|w| text.contains(w)).collect();
    if !money.is_empty() {
        add(2 * money.len().min(2) as u32, format!("It asks about money or a sign-in (\"{}\").", money[0]));
    }
    if m.has_attachments && (text.contains("enable content") || text.contains("enable macros") || text.contains("enable editing")) {
        add(3, "It has an attachment and tells you to enable macros or editing.".to_string());
    }
    Verdict { score, reasons }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> Known {
        Known { domains: vec!["acmefurnishings.com".into()], people: vec![("Dana Whitfield".into(), "dana@acmefurnishings.com".into())] }
    }
    fn judge(name: &str, addr: &str, subject: &str, body: &str) -> Verdict {
        assess(&Msg { from_name: name, from_addr: addr, reply_to: &[], subject, body, has_attachments: false }, &known())
    }

    #[test]
    fn a_lookalike_domain_pretending_to_be_the_boss_with_a_payment_ask_is_held() {
        let v = judge("Dana Whitfield", "dana@acrnefurnishings.com", "Urgent: new bank details", "Please wire transfer to the updated banking details today.");
        assert!(v.score >= HOLD_AT, "{} {:?}", v.score, v.reasons);
        assert!(v.reasons.iter().any(|r| r.contains("made to look like acmefurnishings.com")));
        assert!(v.reasons.iter().any(|r| r.contains("did not come from Dana")));
    }

    #[test]
    fn a_link_that_reads_one_site_and_goes_to_another_is_held_with_urgency() {
        let body = r#"Your account will be closed. <a href="http://198.51.100.7/login">www.microsoft.com/security</a> to verify your account."#;
        let v = judge("Microsoft", "no-reply@secure-mail.example", "Final notice", body);
        assert!(v.score >= HOLD_AT, "{} {:?}", v.score, v.reasons);
        assert!(v.reasons.iter().any(|r| r.contains("reads www.microsoft.com") && r.contains("198.51.100.7")));
    }

    #[test]
    fn ordinary_mail_is_left_alone() {
        let v = judge("Pat from Harbor GC", "pat@harborgc.example", "Lobby seating quote", "Could you send the quote for 40 chairs? Site visit is Thursday. <a href=\"https://harborgc.example/plan.pdf\">harborgc.example/plan.pdf</a>");
        assert!(v.score < HOLD_AT, "{} {:?}", v.score, v.reasons);
        let own = judge("Dana Whitfield", "dana@acmefurnishings.com", "Urgent: the Friday bid", "Need this immediately please.");
        assert!(own.score < HOLD_AT, "{} {:?}", own.score, own.reasons);
    }

    #[test]
    fn homoglyphs_and_one_letter_swaps_are_caught_but_the_real_domain_is_not() {
        let k = vec!["acmefurnishings.com".to_string()];
        assert!(lookalike("acmefurnishlngs.com", &k).is_some());
        assert!(lookalike("acmefurnishings.co", &k).is_some());
        assert!(lookalike("mail.acmefurnishings.com", &k).is_none());
        assert!(lookalike("harborgc.example", &k).is_none());
    }
}
