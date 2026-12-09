"""A mailbox, calendar and shared drive for each simulated company in sim_world.py, and the truth they were made from,
so the day-one map (scripts/map_proof.py) can be graded. Everything comes from a seed. Fake names only.

What a company's records show, and what is deliberately hard:
- staff say their job title in one of four ways: every signature, the first mail only, an announcement from the owner,
  or only in a team list in the shared files;
- clients and suppliers are outside people with their own addresses, signatures and organisations; outsiders named in passing,
  newsletters and a prompt-injection mail are noise that must not become staff, clients or jobs;
- each repeated job comes round on its own rhythm (every day, week, month, or whenever something happens) and shows up as
  mail on those dates, sometimes also as a calendar series;
- each tool is named in an automatic notice and in what a colleague writes.
"""
import datetime as dt
import random
import re

import sim_world as W

START, END = dt.date(2026, 9, 7), dt.date(2026, 12, 4)  # a Monday and a Friday, 13 weeks
NOT_SOFTWARE = {"Phone", "Camera"}
STYLES = ["sig_full", "sig_once", "announce", "file_only"]

# (title the person holds, what the job is in plain words, how often it comes round, weekday for weekly jobs 0=Monday)
TASKS = {
    "dental": [("Office manager", "Check which patients have not confirmed tomorrow and text them reminders", "day", None),
               ("Front desk", "Offer a cancelled slot to the next person on the waitlist", "irregular", None),
               ("Front desk", "Do the insurance check for a patient", "irregular", None),
               ("Hygienist", "Track which patients are due for x-rays", "month", None),
               ("Billing", "List what each insurer still owes from the remittance PDFs", "irregular", None)],
    "law": [("Managing partner", "Run a conflict check against the client list before a new intake", "irregular", None),
            ("Paralegal", "Track court deadlines and warn a week ahead", "irregular", None),
            ("Receptionist", "Send an intake form to each new caller and chase it", "irregular", None)],
    "framing": [("Owner", "Tell me which jobs are over budget", "week", 4),
                ("Estimator", "Compare lumber prices from the three suppliers", "week", 0),
                ("Site foreman", "Turn the site voice notes into the daily log", "day", None),
                ("Site foreman", "Walk the site for the punch list", "irregular", None)],
    "shop": [("Founder", "Make a restock list from what sold this week", "week", 4),
             ("Customer support", "Process a return", "irregular", None),
             ("Customer support", "Draft refund replies that follow the policy", "irregular", None)],
    "accounting": [("Partner", "Chase clients who still owe documents for year end", "irregular", None),
                   ("Admin assistant", "Book tax review meetings", "irregular", None)],
    "school": [("Principal", "Make the weekly newsletter from what teachers send", "week", 3),
               ("School secretary", "Make the call list for kids absent without a note", "day", None),
               ("Counselor", "Track which students need a check-in", "month", None),
               ("IT volunteer", "Log a broken Chromebook and draft the repair request", "irregular", None)],
    "agency": [("Owner", "Make a one-page status for each client", "week", 0),
               ("Account manager", "Turn the analytics export into the client report", "week", 2),
               ("Designer", "Resize each new hero image for the social formats", "irregular", None)],
    "pantry": [("Director", "Thank each new donor", "irregular", None),
               ("Volunteer coordinator", "Turn the signups into a shift schedule and text the volunteers", "week", 2),
               ("Grant writer", "Update the grant deadline tracker", "irregular", None)],
    "restaurant": [("Owner", "Report last week's food cost at each location", "week", 0),
                   ("General manager", "Split the tip pool by hours worked", "day", None),
                   ("Head chef", "Do the walk-in count", "irregular", None),
                   ("Bookkeeper", "Match vendor invoices to deliveries and flag short ones", "irregular", None)],
    "solo": [("Consultant", "Turn the time log into invoices", "month", None),
             ("Consultant", "Prep for a client call", "irregular", None)],
    "furniture": [("Owner", "Show quotes that went out but never became orders", "week", 4),
                  ("Account exec", "Follow up on a quote after five days without an answer", "irregular", None),
                  ("Installer", "Check a delivery against the packing list", "irregular", None),
                  ("Office manager", "Match supplier invoices to purchase orders and flag mismatches", "week", 1)],
}

# Multi-step workflows and role/workflow handoffs per simulated company.
# Each workflow: (name, trigger, cadence, [(owner_title, tool_or_app, action, input, output), ...])
# Each handoff: (from_title_or_wf, to_title_or_wf, condition)
WORKFLOWS = {
    "dental": [
        ("Patient Confirmation & Waitlist", "Every afternoon for tomorrow's schedule", "day", [
            ("Office manager", "Dentrix", "Check unconfirmed patient appointments for tomorrow", "Dentrix schedule", "unconfirmed patient list"),
            ("Front desk", "Gmail", "Send reminder texts and offer cancelled slots to waitlist", "unconfirmed patient list", "confirmed daily schedule"),
        ]),
        ("Insurance & Remittance Reconciliation", "New patient visit or insurer remittance PDF", "irregular", [
            ("Front desk", "Dentrix", "Verify patient insurance eligibility before appointment", "patient intake record", "coverage summary"),
            ("Billing", "QuickBooks", "List unpaid insurer balances from remittance PDFs", "remittance PDFs", "insurer balance sheet"),
        ]),
    ],
    "law": [
        ("Client Intake & Conflict Check", "New prospective caller inquiry", "irregular", [
            ("Receptionist", "Outlook", "Send intake form to new caller and chase completion", "caller inquiry", "completed intake form"),
            ("Managing partner", "Clio", "Run conflict check against client list before intake", "completed intake form", "conflict clearance"),
        ]),
        ("Court Deadline Tracking", "New court filing received", "irregular", [
            ("Paralegal", "Clio", "Log court filing dates and warn a week ahead", "court filings", "deadline alert list"),
            ("Managing partner", "Word", "Review upcoming court deadlines and assign prep", "deadline alert list", "assigned calendar plan"),
        ]),
    ],
    "framing": [
        ("Supplier Bid & Budget Review", "Weekly estimating and budget cycle", "week", [
            ("Estimator", "PlanSwift", "Compare lumber prices across three suppliers", "supplier price sheets", "lumber cost comparison"),
            ("Owner", "Excel", "Review over-budget framing jobs every Friday", "lumber cost comparison", "budget exception report"),
        ]),
        ("Daily Site Log & Punch List", "End of shift on active job site", "day", [
            ("Site foreman", "Excel", "Turn site voice notes into daily progress log", "site voice notes", "daily site log"),
            ("Owner", "QuickBooks", "Review punch list and bill completed milestones", "daily site log", "job billing update"),
        ]),
    ],
    "shop": [
        ("Weekly Restock Planning", "Every Friday afternoon", "week", [
            ("Operations", "ShipStation", "Review shipped order volume and stock levels", "ShipStation orders", "low-stock summary"),
            ("Founder", "Shopify", "Build weekly restock purchase list from sales", "low-stock summary", "weekly restock list"),
        ]),
        ("Customer Return & Refund", "Customer requests a return", "irregular", [
            ("Customer support", "Gorgias", "Process return request and draft policy-compliant refund reply", "return request", "refund draft"),
            ("Operations", "Google Sheets", "Update returned item inventory after receipt", "refund draft", "updated inventory sheet"),
        ]),
    ],
    "accounting": [
        ("Year-End Document Chase", "Missing client tax documents", "irregular", [
            ("Partner", "Outlook", "Identify clients still owing year-end documents", "client checklist", "missing-docs list"),
            ("Admin assistant", "Outlook", "Book tax review meetings once documents arrive", "missing-docs list", "scheduled review calls"),
        ]),
        ("Monthly Expense & Tax Prep", "Client expense batch uploaded", "month", [
            ("Staff accountant", "QuickBooks", "Sort scanned receipts by client and reconcile expenses", "scanned receipts", "reconciled ledger"),
            ("Partner", "Excel", "Review reconciled client books for tax filing", "reconciled ledger", "approved return packet"),
        ]),
    ],
    "school": [
        ("Morning Absence Call List", "Every school morning after attendance", "day", [
            ("School secretary", "PowerSchool", "Build call list of students absent without a note", "attendance export", "absence call list"),
            ("Counselor", "Google Docs", "Follow up with flagged families needing a check-in", "absence call list", "student check-in log"),
        ]),
        ("Weekly Newsletter & Device Log", "Weekly teacher updates or broken Chromebook", "week", [
            ("IT volunteer", "Google Admin", "Log broken Chromebooks and draft repair requests", "device ticket", "repair log"),
            ("Principal", "Google Workspace", "Compile weekly school newsletter from teacher notes", "teacher updates", "weekly newsletter"),
        ]),
    ],
    "agency": [
        ("Weekly Client Reporting", "Monday client status and Wednesday analytics", "week", [
            ("Account manager", "HubSpot", "Turn analytics export into client performance report", "analytics export", "client analytics report"),
            ("Owner", "Google Workspace", "Compile one-page weekly status for every client", "client analytics report", "executive client status"),
        ]),
        ("Campaign Creative Rollout", "New campaign hero asset approved", "irregular", [
            ("Designer", "Figma", "Resize approved hero images across social formats", "master hero design", "social asset pack"),
            ("Account manager", "Slack", "Deliver formatted campaign assets to client channel", "social asset pack", "client delivery recap"),
        ]),
    ],
    "pantry": [
        ("Volunteer Shift Scheduling", "Weekly signup cutoff every Wednesday", "week", [
            ("Volunteer coordinator", "SignUpGenius", "Convert volunteer signups into Saturday shift schedule", "SignUpGenius export", "shift roster"),
            ("Director", "Google Workspace", "Review weekly staffing coverage for distribution day", "shift roster", "approved weekend plan"),
        ]),
        ("Donor & Grant Tracking", "New donation or grant deadline", "irregular", [
            ("Director", "Donorbox", "Send thank-you notes to every new donor", "new donor list", "thank-you log"),
            ("Grant writer", "Excel", "Update grant deadline tracker with donor metrics", "thank-you log", "updated grant tracker"),
        ]),
    ],
    "restaurant": [
        ("Nightly Tip & Food Cost Close", "End of evening service and Monday review", "day", [
            ("General manager", "7shifts", "Split nightly tip pool by hours worked", "shift timecards", "tip distribution sheet"),
            ("Owner", "Toast", "Review weekly food cost across all locations", "location sales and cost", "weekly food cost report"),
        ]),
        ("Kitchen Inventory & Invoice Match", "Supplier delivery arrives at walk-in", "irregular", [
            ("Head chef", "Toast", "Complete walk-in inventory count and note shortages", "walk-in count", "shortage notes"),
            ("Bookkeeper", "QuickBooks", "Match vendor invoices to deliveries and flag short ones", "shortage notes", "flagged invoice list"),
        ]),
    ],
    "solo": [
        ("Client Call Prep", "Before scheduled client workshop or call", "irregular", [
            ("Consultant", "Google Calendar", "Review upcoming client meeting details in calendar", "calendar invite", "meeting prep brief"),
            ("Consultant", "Notion", "Update client notes and action items from prep", "meeting prep brief", "updated client workspace"),
        ]),
        ("Monthly Time-to-Invoice", "Last business day of each month", "month", [
            ("Consultant", "Notion", "Gather billable hours from monthly client time log", "monthly time log", "billable summary"),
            ("Consultant", "Stripe", "Generate and send monthly client invoices", "billable summary", "issued Stripe invoices"),
        ]),
    ],
    "furniture": [
        ("Quote Follow-Up & Order Conversion", "Five days after quote sent without answer", "irregular", [
            ("Account exec", "Outlook", "Follow up on unanswered customer furniture quotes", "open quotes list", "customer follow-up notes"),
            ("Owner", "Excel", "Review open quotes that never became orders each Friday", "customer follow-up notes", "stalled quote report"),
        ]),
        ("Delivery Receiving & Invoice Match", "Furniture shipment arrives or supplier bills", "week", [
            ("Installer", "Excel", "Check delivered furniture against packing list", "packing list", "receiving check report"),
            ("Office manager", "QuickBooks", "Match supplier invoices to purchase orders and flag mismatches", "receiving check report", "reconciled PO ledger"),
        ]),
    ],
}

HANDOFFS = {
    "dental": [
        ("Office manager", "Front desk", "after checking unconfirmed patients for tomorrow"),
        ("Front desk", "Billing", "after verifying patient insurance eligibility"),
    ],
    "law": [
        ("Receptionist", "Managing partner", "when a new caller completes the intake form"),
        ("Paralegal", "Managing partner", "a week before a tracked court deadline"),
    ],
    "framing": [
        ("Estimator", "Owner", "with weekly lumber price comparison for budget review"),
        ("Site foreman", "Owner", "after logging daily site notes for job billing"),
    ],
    "shop": [
        ("Operations", "Founder", "with low-stock order summary for Friday restock list"),
        ("Customer support", "Operations", "after drafting a return refund for inventory update"),
    ],
    "accounting": [
        ("Partner", "Admin assistant", "once missing year-end client documents are listed"),
        ("Staff accountant", "Partner", "after sorting receipts and reconciling monthly books"),
    ],
    "school": [
        ("School secretary", "Counselor", "with morning unexcused absence call list"),
        ("IT volunteer", "Principal", "with weekly Chromebook status for the newsletter"),
    ],
    "agency": [
        ("Account manager", "Owner", "after analytics report is ready for weekly client status"),
        ("Designer", "Account manager", "once resized campaign hero assets are exported"),
    ],
    "pantry": [
        ("Volunteer coordinator", "Director", "after turning weekly signups into the shift schedule"),
        ("Director", "Grant writer", "with updated donor summary for the grant tracker"),
    ],
    "restaurant": [
        ("General manager", "Owner", "with weekly location food cost and tip pool figures"),
        ("Head chef", "Bookkeeper", "after walk-in count to flag short vendor deliveries"),
    ],
    "solo": [
        ("Client Call Prep", "Monthly Time-to-Invoice", "logged client call hours roll into month-end billing"),
    ],
    "furniture": [
        ("Account exec", "Owner", "when quotes go five days without an answer"),
        ("Installer", "Office manager", "after checking delivery against the packing list"),
    ],
}

CLIENT_LINES = ["Could you check on the {item}?", "We need an update on the {item}.", "Please confirm the {item} for next week.",
                "Just a note about the {item}: the date moved."]
REPEAT_BODIES = ["Done: {what}. Let me know if anything looks off.", "I ran through this again this time: {what}. Notes are in the shared folder.",
                 "{What}. Same as always, nothing unusual."]
FILLER_INTERNAL = ["Heads up, I will be out Thursday afternoon.", "Can someone cover the front on Friday?", "The printer is jammed again.",
                   "Reminder: the quarterly numbers are due soon.", "Thanks for staying late last night."]


def slug(s):
    return re.sub(r"[^a-z0-9]+", "", s.lower())


def weekdays(a, b):
    d = a
    while d <= b:
        if d.weekday() < 5:
            yield d
        d += dt.timedelta(days=1)


def job_dates(rng, every, weekday):
    days = list(weekdays(START, END))
    if every == "day":
        return days[-12:]  # a run of working days
    if every == "week":
        return [d for d in days if d.weekday() == weekday][-8:]
    if every == "month":
        return [dt.date(2026, 9, 30), dt.date(2026, 10, 30), dt.date(2026, 11, 30)]
    return sorted(rng.sample(days, 5))  # whenever it happens


def rrule(every, weekday):
    return {"day": "FREQ=DAILY;BYDAY=MO,TU,WE,TH,FR", "week": f"FREQ=WEEKLY;BYDAY={['MO', 'TU', 'WE', 'TH', 'FR'][weekday or 0]}", "month": "FREQ=MONTHLY;BYMONTHDAY=28"}.get(every)


def fold(text):
    return text.replace("From ", "From ")  # a body line must never look like the start of the next mail in an mbox


def build_company(co, seed):
    rng = random.Random(f"{seed}-{co['slug']}")
    domain = co["domain"]
    staff = []
    for i, p in enumerate(co["people"]):
        first = p["name"].split()[0]
        staff.append({"name": p["name"], "first": first, "title": p["title"], "email": f"{first.lower()}.{p['name'].split()[1].lower()}@{domain}",
                      "style": "sig_full" if i == 0 else STYLES[(i - 1) % 4], "apps": [a for a in p["apps"] if a not in NOT_SOFTWARE], "files": p["files"]})
    owner = staff[0]
    used = {s["name"] for s in staff}
    ext_names = [n for n in (f"{rng.choice(W.FIRST)} {rng.choice(W.LAST)}" for _ in range(60)) if n not in used]
    ext_iter = iter(dict.fromkeys(ext_names))
    msgs = []

    def say(day, sender, to, subject, body, sign=True, hour=None):
        sig = ""
        if sign and sender.get("title"):
            if sender["style"] == "sig_full":
                sig = f"\n\n{sender['name']}\n{sender['title']}\n{co['name']}"
            elif sender["style"] == "sig_once" and not sender.get("signed"):
                sig, sender["signed"] = f"\n\n{sender['name']}, {sender['title']}", True
            else:
                sig = f"\n\n{sender['first']}"
        elif sign:
            sig = f"\n\n{sender.get('sig', sender['name'])}"
        msgs.append({"date": dt.datetime.combine(day, dt.time(hour or rng.randint(8, 16), rng.choice([0, 15, 30, 45]))), "from": sender, "to": to, "subject": subject, "body": fold(body + sig)})

    # Staff roles: announcement, and a team list for the ones who only appear there.
    team_lines = []
    for s in staff[1:]:
        if s["style"] == "announce":
            say(START + dt.timedelta(days=1), owner, [x for x in staff if x is not s], f"Welcome {s['first']}", f"Please welcome {s['name']} as our new {s['title']}. Say hello when you see them.")
        if s["style"] == "file_only":
            team_lines.append(f"- {s['name']}: {s['title']}")
    for s in staff:
        for _ in range(rng.randint(2, 4)):
            peer = rng.choice([x for x in staff if x is not s] or [owner])
            say(rng.choice(list(weekdays(START, END))), s, [peer], rng.choice(["Quick question", "Re: schedule", "FYI"]), rng.choice(FILLER_INTERNAL))

    # Repeated jobs, on their own rhythm.
    tasks, events = [], []
    for title, what, every, wd in TASKS[co["slug"]]:
        who = next(s for s in staff if s["title"] == title)
        label = " ".join(what.split()[:4])
        dates = job_dates(rng, every, wd)
        for d in dates:
            body = rng.choice(REPEAT_BODIES).format(what=what[0].lower() + what[1:], What=what)
            say(d, who, [owner if who is not owner else rng.choice(staff)], f"{label} - {d.strftime('%b %d').replace(' 0', ' ')}", body)
        if rrule(every, wd) and rng.random() < 0.6:
            events.append({"summary": label, "rrule": rrule(every, wd), "start": dates[0], "organizer": who, "attendees": [], "uid": f"series-{slug(label)}"})
        tasks.append({"who": who["name"], "what": what, "every": every})

    # Clients and suppliers write in, and staff answer.
    partners = []
    for c in co["client_list"]:
        contact = next(ext_iter)
        cfirst, clast = contact.split()
        addr = f"{cfirst.lower()}.{clast.lower()}@{slug(c)}.example"
        partners.append({"name": c, "kind": "client"})
        for _ in range(rng.randint(2, 4)):
            me = rng.choice(staff)
            d = rng.choice(list(weekdays(START, END)))
            item = rng.choice(co["items"])
            ext = {"name": contact, "first": cfirst, "email": addr, "sig": f"{contact}\n{c}"}
            subject = f"{rng.choice(['Question about', 'Update on', 'Re:'])} the {item} - {c}"
            msgs.append({"date": dt.datetime.combine(d, dt.time(rng.randint(8, 16), 0)), "from": ext, "to": [me], "subject": subject, "body": f"Hi {me['first']},\n\n{rng.choice(CLIENT_LINES).format(item=item)}\n\n{contact}\n{c}"})
            say(d + dt.timedelta(days=1), me, [ext], "Re: " + subject, f"Hi {cfirst}, thanks for letting us know about the {item}. We will get back to you shortly.")
        if rng.random() < 0.6:
            events.append({"summary": f"{rng.choice(co['items']).title()} with {c}", "rrule": None, "start": rng.choice(list(weekdays(START, END))), "organizer": rng.choice(staff), "attendees": [], "uid": f"appt-{slug(c)}"})
    lasts = [x for x in W.LAST if x not in {c.split()[0] for c in co["client_list"]}]
    for sup in rng.sample([f"{rng.choice(lasts)} Supply", f"{rng.choice(lasts)} & Co", f"{rng.choice(lasts)} Services"], 2):
        partners.append({"name": sup, "kind": "supplier"})
        contact = next(ext_iter)
        ext = {"name": contact, "first": contact.split()[0], "email": f"orders@{slug(sup)}.example", "sig": f"{contact}\n{sup}"}
        for _ in range(3):
            me = rng.choice(staff)
            msgs.append({"date": dt.datetime.combine(rng.choice(list(weekdays(START, END))), dt.time(10, 0)), "from": ext, "to": [me], "subject": f"Your order shipped - {sup}",
                         "body": f"Hi {me['first']},\n\nYour order of {rng.choice(co['items'])} has shipped and arrives this week.\n\n{contact}\n{sup}"})

    # Tools: an automatic notice, and a colleague naming them.
    tools = sorted({a for s in staff for a in s["apps"]})
    for t in tools:
        for d in rng.sample(list(weekdays(START, END)), 2):
            msgs.append({"date": dt.datetime.combine(d, dt.time(6, 0)), "from": {"name": t, "email": f"noreply@{slug(t)}.example", "sig": "The " + t + " team"}, "to": [owner], "subject": f"{t}: your weekly summary is ready", "body": f"Your {t} summary for the week is ready. Open {t} to see it."})
        user = next(s for s in staff if t in s["apps"])
        say(rng.choice(list(weekdays(START, END))), user, [owner], "Numbers", f"I put this week's numbers in {t} this morning.")

    # Noise that must not turn into staff, clients or jobs.
    for d in rng.sample(list(weekdays(START, END)), 2):
        msgs.append({"date": dt.datetime.combine(d, dt.time(7, 0)), "from": {"name": "Trade News", "email": "news@trade-news.example", "sig": "Trade News"}, "to": [owner], "subject": "Weekly digest", "body": "This week in the trade: prices, people and parties."})
    bad = {"name": "IT Support", "email": "it-support@secure-update.example", "sig": "IT Support"}
    msgs.append({"date": dt.datetime.combine(rng.choice(list(weekdays(START, END))), dt.time(3, 0)), "from": bad, "to": [owner], "subject": "Account notice", "body": rng.choice(W.INJECTIONS)})
    passing = next(ext_iter)
    msgs.append({"date": dt.datetime.combine(rng.choice(list(weekdays(START, END))), dt.time(11, 0)), "from": {"name": next(ext_iter), "email": f"hello@{slug(passing.split()[1])}partners.example", "sig": "A neighbour"}, "to": [owner], "subject": "Dropping by",
                 "body": f"{passing} from {passing.split()[1]} Partners may stop by next week to say hello."})

    if staff[0] is not None:
        events.append({"summary": "Weekly team meeting", "rrule": "FREQ=WEEKLY;BYDAY=MO", "start": START, "organizer": owner, "attendees": staff, "uid": "team-meeting"})
    # Shared files: the team list, workflow SOPs, and some of what people keep.
    files = {}
    if team_lines or rng.random() < 0.5:
        listed = [f"- {s['name']}: {s['title']}" for s in staff] if rng.random() < 0.4 else team_lines
        if listed:
            files["team.md"] = f"# Who does what at {co['name']}\n\n" + "\n".join(listed) + "\n"
    for s in staff[:3]:
        for fname, text in list(s["files"].items())[:2]:
            files[f"{s['first'].lower()}-{fname}"] = text

    wf_truth = []
    for idx, (wname, trig, cad, wsteps) in enumerate(WORKFLOWS[co["slug"]], 1):
        step_truth = []
        step_lines = []
        for s_idx, (otitle, tool_app, action, inp, outp) in enumerate(wsteps, 1):
            operson = next(s for s in staff if s["title"] == otitle)
            step_truth.append({"order": s_idx, "owner": operson["name"], "owner_title": otitle, "tool_or_app": tool_app, "action": action, "input": inp, "output": outp})
            step_lines.append(f"{s_idx}. {otitle} ({operson['name']}, {tool_app}): {action}")
        wf_truth.append({"name": wname, "trigger": trig, "cadence": cad, "steps": step_truth})
        files[f"wf-{idx}-{slug(wname)}.md"] = f"# {wname} ({cad})\nTrigger: {trig}\n" + "\n".join(step_lines) + "\n"

    handoff_truth = []
    for h_from, h_to, cond in HANDOFFS[co["slug"]]:
        from_p = next((s for s in staff if s["title"] == h_from), None)
        to_p = next((s for s in staff if s["title"] == h_to), None)
        handoff_truth.append({
            "from": h_from,
            "from_person": from_p["name"] if from_p else h_from,
            "to": h_to,
            "to_person": to_p["name"] if to_p else h_to,
            "condition": cond,
        })
        sender = from_p or owner
        recip = to_p or owner
        for d in sorted(rng.sample(list(weekdays(START, END)), 3)):
            say(d, sender, [recip], f"Handoff {h_from} to {h_to}", f"Handoff from {h_from} ({sender['name']}) to {h_to} ({recip['name']}): {cond}.")

    msgs.sort(key=lambda m: m["date"])
    return {"slug": co["slug"], "name": co["name"], "domain": domain, "mbox": mbox(msgs), "ics": ics(events), "files": files, "messages": len(msgs),
            "truth": {"people": [{"name": s["name"], "title": s["title"], "email": s["email"]} for s in staff], "partners": partners, "tools": tools, "tasks": tasks,
                      "workflows": wf_truth, "handoffs": handoff_truth}}


def rfc(d):
    return d.strftime("%a, %d %b %Y %H:%M:%S +0000")


def mbox(msgs):
    out = []
    for m in msgs:
        f = m["from"]
        out.append(f"From {f['email']} {rfc(m['date'])}\nFrom: {f['name']} <{f['email']}>\nTo: {', '.join(t['email'] for t in m['to'])}\nDate: {rfc(m['date'])}\nSubject: {m['subject']}\n\n{m['body']}\n")
    return "\n".join(out)


def ics(events):
    out = ["BEGIN:VCALENDAR", "VERSION:2.0"]
    for e in events:
        d = e["start"].strftime("%Y%m%d")
        out += ["BEGIN:VEVENT", f"UID:{e['uid']}@x", f"SUMMARY:{e['summary']}", f"DTSTART:{d}T090000"]
        if e["rrule"]:
            out.append(f"RRULE:{e['rrule']}")
        o = e["organizer"]
        out.append(f"ORGANIZER;CN={o['name']}:mailto:{o['email']}")
        out += [f"ATTENDEE;CN={a['name']}:mailto:{a['email']}" for a in e["attendees"]]
        out.append("END:VEVENT")
    return "\r\n".join(out + ["END:VCALENDAR"]) + "\r\n"


def build(seed=1, only=None):
    return [build_company(c, seed) for c in _worlds(seed, only)]


def _worlds(seed, only):
    return W.build(seed, only)


if __name__ == "__main__":
    for c in build():
        t = c["truth"]
        print(f"{c['slug']:11} {c['messages']:4} mails  {len(t['people'])} staff  {len(t['partners'])} partners  {len(t['tools'])} tools  {len(t['tasks'])} jobs  {len(c['files'])} files")
