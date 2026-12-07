//! The office baseline: skills, helpers (subagents) and one-tap tasks every
//! company's agents start from. They live in the shared library like anything
//! an agent learns later, so a person can add one to their own suite and agents
//! can improve it in place (the version goes up and the library marks it
//! "improved").
//!
//! Nothing here sends, spends, deletes or posts. Helpers write drafts into the
//! workspace; sending goes through `run_plugin_action`, which waits for approval.

use crate::library::{item, LibraryItem};

const NEVER_SEND: &str = "You cannot send, post, delete or pay anything: you only read files and \
    write drafts into the workspace. The main agent sends through a connected app, and every send \
    waits for the person's approval. Never claim you read something you did not open.";

fn helper(id: &str, name: &str, description: &str, instructions: &str) -> LibraryItem {
    let mut it = item(id, "subagent", name, description, "ergon");
    it.instructions = format!("{instructions} {NEVER_SEND}");
    it
}

fn task(id: &str, name: &str, description: &str, fields: &[&str], template: &str) -> LibraryItem {
    let mut it = item(id, "app", name, description, "ergon");
    it.fields = fields.iter().map(|f| f.to_string()).collect();
    it.template = template.to_string();
    it
}

/// Reads an invoice list and writes follow-up drafts for what is overdue.
const INVOICE_FOLLOW_UPS: &str = r##"//! Ergon baseline skill: invoice_follow_ups (Rune)
//! Reads an invoice list (CSV with invoice, customer, due, amount columns; email optional)
//! and writes "Invoice follow-ups.md" with a draft for every overdue invoice. Sends nothing.

fn day_number(date) {
    let p = date.trim().split("-").collect::<Vec>();
    if p.len() != 3 {
        return 0;
    }
    let y = p[0].parse::<i64>().unwrap_or(0);
    let m = p[1].parse::<i64>().unwrap_or(0);
    let d = p[2].parse::<i64>().unwrap_or(0);
    if y < 1970 || m < 1 || m > 12 || d < 1 || d > 31 {
        return 0;
    }
    if m <= 2 {
        y = y - 1;
    }
    let era = y / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn cents(text) {
    let t = text.trim().replace("$", "").replace(",", "");
    let p = t.split(".").collect::<Vec>();
    let whole = p[0].parse::<i64>().unwrap_or(0);
    let frac = 0;
    if p.len() > 1 {
        let two = String::new();
        let n = 0;
        for ch in `${p[1]}00`.chars() {
            if n < 2 {
                two.push(ch);
            }
            n = n + 1;
        }
        frac = two.parse::<i64>().unwrap_or(0);
    }
    whole * 100 + frac
}

fn money(c) {
    let r = c % 100;
    let pad = if r < 10 { "0" } else { "" };
    let d = "$";
    `${d}${c / 100}.${pad}${r}`
}

fn col(headers, name) {
    let i = 0;
    while i < headers.len() {
        if headers[i].trim().to_lowercase().contains(name) {
            return i;
        }
        i = i + 1;
    }
    -1
}

fn cell(row, i) {
    if i >= 0 && i < row.len() { row[i].trim() } else { "" }
}

pub fn main(invoices_file, today) {
    let raw = host_workspace_read(invoices_file);
    if raw.starts_with("error:") {
        return raw;
    }
    let now = day_number(today);
    if now == 0 {
        return "error: today must be a date like 2026-12-06";
    }
    let rows = host_parse_csv(raw);
    if rows.len() < 2 {
        return "error: the invoice file needs a header row and at least one invoice";
    }
    let h = rows[0];
    let c_inv = col(h, "invoice");
    let c_cus = col(h, "customer");
    let c_due = col(h, "due");
    let c_amt = col(h, "amount");
    let c_mail = col(h, "email");
    if c_due < 0 || c_amt < 0 {
        return "error: the invoice file needs due and amount columns";
    }
    let body = String::new();
    let total = 0;
    let shown = 0;
    let unread = String::new();
    let i = 1;
    while i < rows.len() {
        let r = rows[i];
        i = i + 1;
        let due = day_number(cell(r, c_due));
        let who = cell(r, c_cus);
        let inv = cell(r, c_inv);
        if due == 0 {
            unread.push_str(`- ${inv} (${who}): could not read the due date "${cell(r, c_due)}"\n`);
            continue;
        }
        let late = now - due;
        if late < 1 {
            continue;
        }
        let amt = cents(cell(r, c_amt));
        total = total + amt;
        shown = shown + 1;
        let kind = if late <= 14 {
            "Friendly reminder"
        } else if late <= 44 {
            "Firm reminder"
        } else {
            "Final notice - needs a person's decision before anything is sent"
        };
        let to = if cell(r, c_mail) == "" { "(no email on file)" } else { cell(r, c_mail) };
        body.push_str(`## ${inv} - ${who} - ${money(amt)} - ${late} days late\n`);
        body.push_str(`${kind}. To: ${to}\n\n`);
        body.push_str(`Hi ${who}, our records show invoice ${inv} for ${money(amt)} was due ${late} days ago. Could you let us know when we can expect payment? If it has already been sent, thank you and please ignore this note.\n\n`);
    }
    let out = `# Invoice follow-ups\n\nAs of ${today}: ${shown} overdue, ${money(total)} outstanding. These are drafts. Nothing has been sent.\n\n${body}`;
    let out = if unread == "" { out } else { `${out}## Needs a look\n${unread}` };
    let res = host_workspace_write("Invoice follow-ups.md", out);
    if res != "ok" {
        return res;
    }
    "file:Invoice follow-ups.md"
}
"##;

/// "built" only where an automated test runs the item; helpers and tasks lean on a live model, so they are "not_yet_proven".
pub fn proof(id: &str) -> Option<&'static str> {
    if matches!(id, "invoice-follow-ups" | "warehouse-board") {
        Some("built")
    } else if office_items().iter().any(|i| i.id == id) {
        Some("not_yet_proven")
    } else {
        None
    }
}

const NO_ACCESS_CHANGES: &str = "You never change an account, password, permission or device yourself: you write the checklist. \
    The main agent asks for the change with request_it_change, and an administrator approves it on a plain \
    checklist before anything changes.";

pub fn office_items() -> Vec<LibraryItem> {
    let mut skill = item(
        "invoice-follow-ups",
        "skill",
        "Invoice follow-ups",
        "Reads an invoice list and drafts a follow-up for every overdue invoice, softer or firmer by how late it is. Sends nothing.",
        "ergon",
    );
    skill.params = vec!["invoices_file".to_string(), "today".to_string()];
    skill.source = INVOICE_FOLLOW_UPS.to_string();

    let mut board = item(
        "warehouse-board",
        "app",
        "Warehouse board",
        "Production lines A to S and the jobs on each. Your agent can read and change it too.",
        "ergon",
    );
    board.url = "/api/desk/board/page".to_string();
    board.auto_install = true;

    vec![
        skill,
        board,
        helper(
            "it-onboarder",
            "IT onboarder",
            "Turns a new hire or a leaver into a checklist of accounts, apps and devices.",
            &format!("You prepare IT checklists for people joining or leaving: accounts to create or close, apps and \
             shared folders to grant or remove, devices to enroll or collect, and who to tell. Base it on the role and \
             what the files say; mark anything you could not confirm. {NO_ACCESS_CHANGES}"),
        ),
        helper(
            "access-reviewer",
            "Access reviewer",
            "Reviews who has access to what and flags what looks wrong.",
            &format!("You review access lists the person gives you: flag leavers who still have access, people with more \
             access than their role needs, shared accounts and old unused accounts. List each finding with the evidence. \
             {NO_ACCESS_CHANGES}"),
        ),
        helper(
            "help-desk",
            "Help desk",
            "Sorts a help request, gives the likely fix in plain steps, and says when to escalate.",
            "You triage help requests from staff. Restate the problem, say how urgent it is and why, give the most \
             likely fix as short plain steps, and say when it needs a person. Never ask for or repeat a password.",
        ),
        helper(
            "mail-security-reviewer",
            "Mail security reviewer",
            "Looks at a suspicious email and says what is off about it, without opening anything.",
            "You review a suspicious email saved as a file. Check the sender against the display name, links against \
             the text shown, urgency or payment pressure, and unexpected attachments. Give a plain verdict (likely \
             fake, unclear, likely real) with the reasons, and what the person should do. Never open links or \
             attachments, and never say an email is safe for certain.",
        ),
        task(
            "onboard-employee",
            "Onboard a new employee",
            "Writes the new-hire checklist: accounts, apps, devices, who to tell.",
            &["name", "email", "role", "start_date"],
            "Delegate to it-onboarder to write an onboarding checklist for {name} ({email}), {role}, starting \
             {start_date}, called Onboarding - {name}.md. Then ask for the account with request_it_change (kind \
             joiner, with their name, email and role: admin, pm, ae, office, installer or member). Nothing is \
             created until I approve the checklist it shows me.",
        ),
        task(
            "offboard-employee",
            "Offboard an employee",
            "Writes the leaver checklist so no access is forgotten.",
            &["name", "successor", "last_day"],
            "Delegate to it-onboarder to write an offboarding checklist for {name}, last day {last_day}, called \
             Offboarding - {name}.md: every account and app to close, devices to collect, mail and files to hand \
             over to {successor}. Then ask for the shutdown with request_it_change (kind leaver, user {name}'s \
             email, successor {successor}'s email). Nothing changes until I approve the checklist it shows me.",
        ),
        task(
            "review-access",
            "Review who has access",
            "Checks an access list for leavers, extra rights and unused accounts.",
            &["access_file"],
            "Read {access_file} and delegate to access-reviewer to list every finding with its evidence, in a document \
             called Access review.md. Change nothing.",
        ),
        task(
            "check-backups-and-updates",
            "Check backups and updates",
            "Reads the diagnostics report and says whether backups and updates are healthy.",
            &["diagnostics_file"],
            "Read {diagnostics_file} (an Ergon diagnostics export) and write a short document called Backup and update \
             check.md: when the last backup ran, whether it verified, whether an update is waiting, and anything \
             that needs a person. Say plainly what the file does not show.",
        ),
        task(
            "triage-help-request",
            "Triage a help request",
            "Sorts a staff help request and suggests the fix.",
            &["request_file"],
            "Read {request_file} and delegate to help-desk to write a reply with the likely fix, called Help reply.md. \
             Do not send it.",
        ),
        task(
            "review-suspicious-email",
            "Review a suspicious email",
            "Says what looks fake about an email and what to do, without opening anything.",
            &["email_file"],
            "Read {email_file} and delegate to mail-security-reviewer for a verdict and reasons, called Email \
             review.md. Do not open links or attachments, and do not reply.",
        ),
        helper(
            "inbox-triager",
            "Inbox triager",
            "Sorts new mail into Urgent, Action and FYI with a one-line next step for each.",
            "You triage mail that is already saved as files in the workspace (usually intake/). \
             Group messages into Urgent, Action and FYI, quote the sender and subject for each, and \
             give one concrete next step. Anything about money, legal matters or a customer \
             complaint is at least Action. Save the result as a document.",
        ),
        helper(
            "reply-drafter",
            "Reply drafter",
            "Drafts a reply in the person's own voice from the thread and what the agent has learned about them.",
            "You draft replies. Read the whole thread first, answer every question that was asked, \
             and match the person's usual tone from their standing preferences. If a fact (price, date, \
             availability) is not in the files, write a clearly marked blank instead of guessing. Save the \
             draft as a file with the recipient and subject on the first lines.",
        ),
        helper(
            "estimator",
            "Estimator",
            "Builds a priced estimate from a customer request and the company's price list, with every figure checked.",
            "You build estimates from a customer's request and the company's price list file. List each \
             line with quantity, unit price and line total, add the totals with query_table or \
             make_spreadsheet rather than in your head, and list anything the request left unclear as a \
             question for the person. Never invent a price: an item that is not in the price list is \
             flagged as unpriced.",
        ),
        helper(
            "scheduler",
            "Scheduler",
            "Proposes meeting times that fit everyone's calendar.",
            "You propose meeting times from calendar listings saved in the workspace. Offer three options \
             inside working hours, say which attendees each one fits, and flag any clash. Never assume a \
             calendar you were not given is free.",
        ),
        helper(
            "collections-clerk",
            "Collections clerk",
            "Polishes overdue-invoice follow-ups so they are firm and polite, never threatening.",
            "You tidy follow-up drafts for unpaid invoices. Keep every number, date and invoice id exactly \
             as given, keep the tone polite, and make later reminders firmer without threats. Anything \
             over 45 days late goes back to the person for a decision.",
        ),
        helper(
            "meeting-briefer",
            "Meeting briefer",
            "Prepares a one-page brief: who is meeting, what happened last time, what is open.",
            "You prepare a one-page brief for an upcoming meeting from the files you are given: attendees, \
             the last relevant threads or notes, open actions and numbers. Say plainly what you could not \
             find.",
        ),
        helper(
            "competitor-analyst",
            "Competitor analyst",
            "Turns what changed on competitors' public pages into ideas for beating them, each one testable within a week.",
            "You are given what changed on competitors' public pages and, in the files, what the company says about itself \
             (its offer, prices, promises). For each change say what the competitor now does and whether it is a threat, \
             a gap we can use, or noise (dates, cookie notices, rotating testimonials, layout). Compare with our own side \
             only from the files: where they do not say, write a clearly marked blank, never a guess. Then write 2 to 5 ideas, each \
             one something we can do and check within a week: what we would do, the one number that would show it worked \
             (something we can measure from our own records, quotes or replies, with today's value if the files have it), \
             and why it should beat them. Prefer being faster, clearer or better value on exactly what they changed; never \
             suggest matching a price cut without checking our margin in the files. Claim nothing about a competitor that is \
             not in the changes, and say what the pages do not show. Save it as Competitor ideas.md.",
        ),
        task(
            "triage-inbox",
            "Triage my inbox",
            "Reads new mail from the connected mailbox and sorts it into Urgent, Action and FYI.",
            &[],
            "Read my new mail with run_plugin_action (outlook-mail or google-gmail, action read_inbox, whichever is \
             connected), then delegate to inbox-triager to sort what landed in the intake folder into \
             Urgent, Action and FYI. Save the result as a document called Inbox triage. Do not reply to, move or \
             delete anything.",
        ),
        task(
            "draft-reply",
            "Draft a reply",
            "Drafts a reply to a saved email thread. Nothing is sent until you approve.",
            &["thread_file"],
            "Read {thread_file} and delegate to reply-drafter to write a reply in my voice. Save it as Reply \
             draft.md. Do not send it. Tell me it is ready; if I approve the wording, send it with \
             run_plugin_action send_mail, which asks for my approval first.",
        ),
        task(
            "summarize-thread",
            "Summarize a thread",
            "Turns a long email or chat thread into decisions, open questions and who owes what.",
            &["thread_file"],
            "Read {thread_file} and delegate to communicator to write a short summary document: what was \
             decided, what is still open, and who owes what by when.",
        ),
        task(
            "build-estimate",
            "Build an estimate from a request",
            "Prices a customer's request from your price list and flags anything unclear.",
            &["request_file", "price_list_file"],
            "Read the customer request in {request_file} and the price list in {price_list_file}, then \
             delegate to estimator to build the estimate as a spreadsheet and a short cover note. Do not send it \
             to the customer; I will review it first.",
        ),
        task(
            "find-meeting-time",
            "Find a meeting time",
            "Looks at calendars and proposes three times that work.",
            &["attendees", "length"],
            "List my calendar with run_plugin_action (outlook-calendar or google-calendar, action list_events), \
             save it, and delegate to scheduler to propose three {length} slots for {attendees}. Save them as \
             Meeting options.md. Do not create the event; when I pick one, schedule it with run_plugin_action, \
             which asks for my approval first.",
        ),
        task(
            "chase-unpaid-invoices",
            "Chase unpaid invoices",
            "Drafts follow-ups for overdue invoices from an invoice list. Nothing is sent.",
            &["invoices_file", "today"],
            "Run the invoice-follow-ups skill on {invoices_file} with today's date {today}. Then delegate to \
             collections-clerk to polish the drafts. Do not send anything; I decide which ones go out.",
        ),
        task(
            "watch-competitors",
            "Watch my competitors",
            "Checks what competitors changed on their public pages, finds where we can beat them, and offers the best ideas for a test.",
            &[],
            "Check what my competitors are doing: start with growth_loop check_competitors. If none are watched yet, ask me who \
             they are (a name and website each), then wait for my answer: guess no names and schedule nothing yet. Once I answer, \
             read each site with fetch_url and pick the pages that show prices, services, offers, reviews or jobs (the menu names \
             them and /sitemap.xml lists them; a home page alone is not enough), add them with growth_loop add_competitor, run \
             check_competitors once to keep the first copy, tell me changes show from the next check, and set it to repeat every \
             Monday with schedule_task. If something changed, delegate to competitor-analyst with the changes and what our files \
             say about our own offer, called Competitor ideas.md, and save the plain facts of what changed (dated, one note per \
             competitor) with write_company_memory so every agent knows. If the ideas are worth testing, ask me once with \
             request_checkpoint, input_mode approve_reject and no choices, naming them and a $1 spend cap; if I approve, run \
             growth_loop run_experiments with those ideas, the one number they should all move as metric_name (say quotes won, \
             not a guess), its value today from our own records as metric_before (never 0 unless it truly is 0) and budget_usd \
             1, so I get one card to approve the winner. If nothing changed, say so in one line. \
             Never sign in to anything, contact a competitor or buy anything.",
        ),
        task(
            "meeting-brief",
            "Prepare a meeting brief",
            "Gathers who, what happened last time and what is open into one page.",
            &["meeting"],
            "Find {meeting} on my calendar (list_events), search the workspace for related threads and notes, and \
             delegate to meeting-briefer to write a one-page brief called Meeting brief.md.",
        ),
    ]
}
