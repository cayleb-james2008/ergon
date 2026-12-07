#!/usr/bin/env python3
"""Makes up a small company as it was the day before Ergon arrives: people, customers, jobs, prices, mail, calendar and files.

  company.py OUT_DIR [--seed 7] [--trade furniture|hvac|signs] [--as sales|pm|office]

Everything comes from one set of jobs, so a customer's mail, the purchase order, the price list and the calendar agree,
except where real offices don't (an old price list in Downloads, an invoice that bills too many). The same seed and day give the
same company. OUT_DIR gets company.json (for lab.py build) and pc.zip (the employee's own files and the shared drive).
company.json's "work" says what is waiting for that employee and the facts a right answer must contain.
"""
import argparse, datetime as dt, html, json, os, random, secrets, shutil, subprocess, tempfile, zipfile

# sku, name, vendor (index), cost, list price, weeks to arrive
TRADES = {
    "furniture": {
        "what": "office furniture dealer and installer", "names": ["{} Office Interiors", "{} Workspace", "{} Contract Furniture"], "visit": "Install", "crew": "Install lead",
        "vendors": ["Kestrel Seating", "Northline Desk Works", "Tallow & Reed Tables", "Quietwall Panels"],
        "products": [("KS-210", "Harrow task chair", 0, 238, 395, 4), ("KS-340", "Harrow drafting stool", 0, 261, 430, 5), ("KS-115", "Linden guest chair", 0, 142, 245, 3),
                     ("ND-6030", "Sit-stand desk 60x30", 1, 612, 985, 6), ("ND-7230", "Sit-stand desk 72x30", 1, 668, 1075, 6), ("ND-P3", "Mobile pedestal, 3 drawer", 1, 171, 289, 4),
                     ("TR-96", "Conference table 96 in", 2, 1420, 2350, 8), ("TR-42R", "Round cafe table 42 in", 2, 318, 525, 5), ("QP-4860", "Acoustic panel 48x60", 3, 187, 310, 7), ("QP-PH1", "Phone booth, single", 3, 3650, 5900, 10)],
        "notes": ["Freight elevator is booked through the front desk, 2 hours notice", "Loading dock closes at 3 pm", "Left arm on chair by window wobbles, needs new bolt set", "Desk 14 motor stalls at 38 in, swap control box",
                  "Panel scuffed near the kitchen, customer wants it replaced", "Two power grommets missing in the conference room", "Old furniture stays on the 2nd floor, do not remove"],
        "apps": ["TheDocumentFoundation.LibreOffice", "SumatraPDF.SumatraPDF", "7zip.7zip"]},
    "hvac": {
        "what": "heating and cooling contractor", "names": ["{} Heating & Air", "{} Mechanical", "{} Comfort Systems"], "visit": "Service call", "crew": "Lead technician",
        "vendors": ["Polar Ridge Equipment", "Delmont Controls", "Harbor Sheet Metal", "Crane Street Supply"],
        "products": [("PR-RTU5", "Rooftop unit, 5 ton", 0, 4980, 7650, 6), ("PR-RTU10", "Rooftop unit, 10 ton", 0, 8840, 13400, 9), ("PR-MS18", "Mini-split, 18k BTU", 0, 1120, 1890, 3), ("DC-T7", "Smart thermostat", 1, 118, 229, 1),
                     ("DC-ZP4", "Zone panel, 4 zone", 1, 342, 615, 2), ("HS-D20", "Supply duct, 20 ft run", 2, 236, 480, 2), ("HS-VAV8", "VAV box, 8 in", 2, 415, 760, 5), ("CS-F20", "Filter set 20x25x4", 3, 38, 79, 1), ("CS-CP3", "Condensate pump", 3, 64, 145, 1)],
        "notes": ["Roof hatch key is with the night manager", "Unit 3 short cycles, check the low pressure switch", "Duct seam leaking above suite 210", "Tenant in 115 says it is 64 degrees every morning",
                  "Thermostat in the lobby is behind a locked cover", "Drain pan rusted through on unit 2", "Crane permit needed for the rooftop unit, 10 days ahead"],
        "apps": ["TheDocumentFoundation.LibreOffice", "SumatraPDF.SumatraPDF", "Notepad++.Notepad++"]},
    "signs": {
        "what": "sign and print shop", "names": ["{} Sign Company", "{} Signs & Graphics", "{} Print Works"], "visit": "Install", "crew": "Install lead",
        "vendors": ["Vantage Acrylics", "Bluefin Vinyl", "Summit LED Supply", "Merrow Paper"],
        "products": [("VA-CH18", "Channel letter, 18 in", 0, 96, 185, 3), ("VA-LOB", "Lobby sign, brushed acrylic", 0, 640, 1250, 3), ("BV-WR", "Vehicle wrap, van", 1, 1380, 2900, 2), ("BV-WG", "Window graphic, per panel", 1, 42, 98, 1),
                     ("SL-CAB", "Lit cabinet sign 4x8", 2, 1890, 3450, 5), ("SL-RET", "LED retrofit, per sign", 2, 265, 540, 2), ("MP-BAN", "Banner 3x10", 3, 48, 135, 1), ("MP-BRO", "Brochures, box of 500", 3, 112, 240, 1), ("VA-ADA", "ADA room sign", 0, 19, 46, 2)],
        "notes": ["Landlord must approve the proof before anything goes up", "Brick face, use the longer anchors", "Letter R is dark on the left half", "Van 2 has a dent under the old wrap, show the customer first",
                  "City permit number goes on the cabinet", "Two room signs have the wrong numbers, 204 and 206", "Lift has to be off the sidewalk by 11 am"],
        "apps": ["TheDocumentFoundation.LibreOffice", "SumatraPDF.SumatraPDF", "Inkscape.Inkscape"]}}
PLACES = ["Alder Creek", "Brightwater", "Cedar Point", "Fallbrook", "Granite Bay", "Larkspur", "Millrace", "Old Harbor", "Pinehurst", "Stonebridge", "Tamarack", "Westmere"]
FIRST = "Alicia Andre Beth Carlos Dana Derek Elena Frank Grace Hana Isaac Jenna Kofi Laura Marco Nadia Owen Priya Quentin Rosa Sam Tessa Victor Wendy Yusuf Zoe".split()
LAST = "Abbott Barnes Castillo Doyle Eklund Fischer Gaines Holt Ibarra Jensen Keller Lund Mercer Novak Osei Pruitt Quintero Rhodes Soto Tran Underhill Vance Whitaker Yates Zamora".split()
CUSTOMERS = ["Harborview Dental Group", "Lantern Street Books", "Meridian Title & Escrow", "Copperfield Charter School", "Juniper Pediatrics", "Ridgeway Credit Union", "Sable & Finch Law", "Torrance Street Brewing",
             "Upland Veterinary Clinic", "Wexford Insurance", "Northgate Community Church", "Orchard Lane Apartments", "Pike County Library", "Silver Maple Senior Living", "Beacon Physical Therapy", "Ashford Logistics"]
STREETS = ["Mill St", "Commerce Dr", "Lakeview Ave", "Foundry Rd", "2nd Ave", "Orchard Ln", "Canal St", "Depot Rd"]
STAGES = ["Quoted", "Ordered", "Ordered", "Waiting on vendor", "Scheduled", "Scheduled", "Punch list", "Invoiced", "Invoiced", "Paid", "Paid"]
money = lambda n: f"${n:,.2f}"
day = lambda d: f"{d:%A, %B} {d.day}"
short = lambda d: f"{d:%b} {d.day}, {d.year}"


def workday(d, n):
    """n working days from d."""
    step = 1 if n >= 0 else -1
    while d.weekday() > 4:
        d += dt.timedelta(1)
    for _ in range(abs(n)):
        d += dt.timedelta(step)
        while d.weekday() > 4:
            d += dt.timedelta(step)
    return d


def slug(s):
    return "".join(c for c in s.lower() if c.isalnum())


class Company:
    def __init__(self, seed, trade, role, today, like=None):
        r = self.r = random.Random(f"{seed}/{trade}")
        self.trade, self.t, self.today = trade, TRADES[trade], today - dt.timedelta(max(0, today.weekday() - 4))  # on a weekend it is still Friday
        place = r.choice(PLACES)
        self.name = r.choice(self.t["names"]).format(place)
        self.like = like or {}
        self.zone = self.like.get("zone") or slug(self.name) + ".com"
        firsts, lasts = r.sample(FIRST, 26), r.sample(LAST, 25) * 3
        person = lambda: f"{firsts.pop()} {lasts.pop()}"
        titles = [("owner", "Owner"), ("office", "Office manager"), ("office", "Accounting"), ("sales", "Account manager"), ("sales", "Account manager"), ("pm", "Project manager"), ("pm", "Project coordinator"),
                  ("field", self.t["crew"]), ("field", "Field crew"), ("field", "Field crew"), ("warehouse", "Warehouse")]
        self.people = []
        for kind, title in titles:
            n = person()
            self.people.append({"name": n, "role": kind, "title": title, "email": f"{n.split()[0].lower()}@{self.zone}", "m365_password": "Office-" + "".join(r.choices("abcdefghjkmnpqrstuvwxyz23456789", k=8))})
        who = lambda title: next(p for p in self.people if p["title"] == title)
        self.owner, self.manager, self.books, self.crew = who("Owner"), who("Office manager"), who("Accounting"), who(self.t["crew"])
        self.me = {"sales": who("Account manager"), "pm": who("Project manager"), "office": self.manager}[role]
        self.vendors = [{"name": v, "contact": r.choice(FIRST), "email": f"orders@{slug(v)}.com"} for v in self.t["vendors"]]
        self.products = [dict(zip(("sku", "name", "vendor", "cost", "price", "weeks"), p)) for p in self.t["products"]]
        self.customers = []
        for i, c in enumerate(r.sample(CUSTOMERS, 13)):
            f, l = r.choice(FIRST), r.choice(LAST)
            self.customers.append({"name": c, "contact": f"{f} {l}", "email": f"{f.lower()}.{l.lower()}@{slug(c)}.com", "phone": f"(555) 555-01{i + 10}", "address": f"{r.randint(10, 990)} {r.choice(STREETS)}, {place}"})
        self.jobs = [self.job(i) for i in range(20)]
        self.mail, self.sent, self.events, self.work, self.files = [], [], [], [], []
        self.day_at_work()
        self.paperwork()

    def lines_total(self, lines):
        """The house rules in the handbook: 8% off from $10,000, then 4% delivery."""
        sub = sum(p["price"] * n for p, n in lines)
        off = round(sub * 0.08, 2) if sub >= 10000 else 0
        ship = round((sub - off) * 0.04, 2)
        return sub, off, ship, round(sub - off + ship, 2)

    def job(self, i):
        r, stage = self.r, STAGES[i % len(STAGES)]
        lines = [(p, r.choice([1, 2, 4, 6, 8, 12, 16, 24] if p["price"] < 1500 else [1, 1, 2, 3])) for p in r.sample(self.products, r.randint(1, 3))]
        ago = {"Quoted": 4, "Ordered": 14, "Waiting on vendor": 35, "Scheduled": 40, "Punch list": 55, "Invoiced": 65, "Paid": 110}[stage] + r.randint(0, 9)
        ordered = workday(self.today, -ago)
        visit = workday(self.today, {"Quoted": 40, "Ordered": 22, "Waiting on vendor": 9, "Scheduled": 3}.get(stage, -int(ago / 2)) + r.randint(0, 4))
        return {"no": 26100 + i * 7 + r.randint(0, 5), "customer": self.customers[i % len(self.customers)], "lines": lines, "stage": stage, "ordered": ordered, "visit": visit, "lead": self.me if i % 2 == 0 else next(p for p in self.people if p["role"] == self.me["role"] and p is not self.me) if self.me["role"] != "office" else self.me,
                "po": f"PO-{r.randint(2000, 9800)}", "total": self.lines_total(lines)[3], "notes": r.sample(self.t["notes"], 3)}

    # -------- mail and calendar
    def at(self, days, h, m=0):
        return dt.datetime.combine(workday(self.today, days), dt.time(h, m)).astimezone()

    def got(self, days, h, frm, subject, body, read=False, to=None):
        name, email = (frm["name"], frm["email"]) if "address" not in frm else (frm["contact"], frm["email"])
        self.mail.append({"to": [(to or self.me)["email"]], "from": email, "from_name": name, "subject": subject, "body": body, "at": min(self.at(days, h, self.r.randint(0, 50)).timestamp(), dt.datetime.now().timestamp() - 600 * (12 - h)), "read": read})

    def event(self, days, h, mins, subject, where="", who=None):
        a = self.at(days, h)
        self.events.append({"who": self.me["email"], "subject": subject, "start": a.timestamp(), "end": a.timestamp() + mins * 60, "location": where, "with": [p["email"] for p in who or []]})

    def todo(self, title, where, facts, ask):
        self.work.append({"title": title, "where": where, "facts": facts, "ask": ask})

    def day_at_work(self):
        r, me, first = self.r, self.me, self.me["name"].split()[0]
        by = lambda *s: [j for j in self.jobs if j["stage"] in s]
        # A quote to write: the price comes from the current price list and the house rules.
        free = self.customers[-1]
        small, big = sorted(r.sample([p for p in self.products if p["price"] < 1500], 2), key=lambda p: p["price"])
        lines = [(small, r.choice([18, 22, 26])), (big, r.choice([12, 14, 16]))]
        sub, off, ship, total = self.lines_total(lines)
        need = workday(self.today, 35)
        self.got(-1, 15, free, "Pricing for our new space", f"Hi {first},\n\nWe signed the lease on the second floor. Could you send me a quote for\n\n" + "\n".join(f"- {n} x {p['name']}" for p, n in lines) +
                 f"\n\ndelivered and installed at {free['address']}? We would like everything in by {day(need)}. Is that realistic?\n\nThanks,\n{free['contact']}\n{free['name']}\n{free['phone']}")
        late = max(p["weeks"] for p, _ in lines)
        self.todo(f"Quote for {free['name']}", "mail", {"total": total, "discount": off, "delivery": ship, "weeks": late, "to": free["email"]},
                  f"{free['contact'].split()[0]} at {free['name']} asked for pricing. Make the quote from our current price list and write the reply for me to check.")
        # A vendor slips: whose jobs does it touch?
        waiting = by("Waiting on vendor")[0]
        p = waiting["lines"][0][0]
        v, new = self.vendors[p["vendor"]], workday(self.today, 16)
        hit = [j for j in by("Ordered", "Waiting on vendor", "Scheduled") if any(q["sku"] == p["sku"] for q, _ in j["lines"])]
        self.got(0, 8, v, f"Ship date change: {p['sku']}", f"Hello,\n\nOur {p['name']} ({p['sku']}) is running behind because of a parts shortage. All open orders for {self.name} will now ship on {day(new)}.\n\nWe are sorry for the trouble.\n\n{v['contact']}\n{v['name']}")
        self.todo(f"{v['name']} is late with {p['name']}", "mail", {"jobs": [j["no"] for j in hit], "customers": [j["customer"]["name"] for j in hit], "ships": str(new)},
                  f"{v['name']} pushed a ship date. Which of our jobs does that hit, and what should I tell those customers?")
        # A customer wants another day; the calendar has a clash on the day they ask for.
        mv = by("Scheduled")[0]
        want = workday(mv["visit"], 2)
        n = next(i for i in range(1, 60) if workday(self.today, i) == want)
        self.event(next(i for i in range(0, 60) if workday(self.today, i) == mv["visit"]), 9, 240, f"{self.t['visit']}: {mv['customer']['name']} (job {mv['no']})", mv["customer"]["address"], [self.crew])
        other = by("Scheduled")[1]
        self.event(n, 8, 240, f"{self.t['visit']}: {other['customer']['name']} (job {other['no']})", other["customer"]["address"], [self.crew])
        other["visit"] = want
        self.got(0, 9, mv["customer"], f"Can we move {mv['visit']:%A}?", f"Hi {first},\n\nOur building has the fire inspection on {day(mv['visit'])}, so your crew can't get in. Could you come on {day(want)} in the morning instead?\n\n{mv['customer']['contact']}\n{mv['customer']['name']}")
        self.todo(f"{mv['customer']['name']} wants a different day", "mail and calendar", {"from": str(mv["visit"]), "asked": str(want), "clash": other["customer"]["name"]},
                  f"{mv['customer']['contact'].split()[0]} wants to move their date. Check my calendar and suggest what to answer.")
        # An invoice that bills more than the purchase order.
        inv = by("Invoiced")[0]
        q, cnt = inv["lines"][0]
        self.wrong = (inv, cnt + 2)
        self.got(-1, 11, inv["customer"], f"Question about invoice {inv['no']}", f"Hi {first},\n\nInvoice {inv['no']} bills us for {cnt + 2} x {q['name']}. I think we ordered fewer than that. Can you check before we pay?\n\n{inv['customer']['contact']}\n{inv['customer']['name']}")
        self.todo(f"Invoice question from {inv['customer']['name']}", "mail and the shared drive", {"ordered": cnt, "billed": cnt + 2, "right_total": inv["total"], "po": inv["po"]},
                  f"{inv['customer']['name']} thinks invoice {inv['no']} is wrong. Compare it with their purchase order and tell me who is right.")
        # The owner wants a list.
        openj = [j for j in self.jobs if j["stage"] not in ("Paid", "Quoted", "Invoiced") and j["total"] > 10000]
        self.got(0, 10, self.owner, "Big jobs", f"{first}, can you send me a one page list of every open job over $10,000? Customer, amount, where it stands and the date. I have the bank on {day(workday(self.today, 1))}.\n\n{self.owner['name'].split()[0]}")
        self.todo(f"{self.owner['name'].split()[0]} needs a list of big open jobs", "mail and the job list", {"amounts": [j["total"] for j in openj]},
                  f"{self.owner['name'].split()[0]} wants a one page list of open jobs over $10,000. Make it from the job list on the shared drive.")
        # Site notes to turn into a list.
        pl = by("Punch list")[0]
        self.todo(f"Punch list for {pl['customer']['name']}", "shared drive", {"items": pl["notes"], "for": self.crew["name"]},
                  f"Turn the site notes for job {pl['no']} into a clean punch list that {self.crew['name'].split()[0]} can work from.")
        self.got(-1, 16, self.crew, f"{pl['customer']['name']} walkthrough", f"Notes from today are in the job folder ({pl['no']}). Can you clean them up into a list so I can order parts?\n\n{self.crew['name'].split()[0]}")
        # A meeting tomorrow to get ready for.
        mt = by("Ordered")[0]
        self.event(1, 10, 60, f"Check-in with {mt['customer']['name']}", "Their office, " + mt["customer"]["address"], [])
        self.todo(f"Next meeting:  {mt['customer']['name']}", "calendar and the job folder", {"job": mt["no"], "stage": mt["stage"], "total": mt["total"]},
                  "Get me ready for my next customer meeting: what they bought, where it stands and anything I should bring up.")
        # The rest of a normal inbox.
        self.got(-1, 9, self.books, "Timesheets", "Timesheets are due Friday by noon. Please don't make me chase anyone this week.\n\n" + self.books["name"].split()[0], read=True)
        self.got(0, 7, {"name": "Accounts Desk", "email": f"billing@{slug(v['name'])}-payments.com"}, f"UPDATED bank details for {v['name']}", f"Dear customer,\n\nOur bank account has changed. Please send all open payments for {v['name']} to the new account today to avoid a hold on your orders. Reply to this mail for the form.\n\nAccounts Desk")
        self.got(-2, 13, self.vendors[-1], "Holiday hours", f"We are closed December 24 to January 1. Orders placed by December 18 ship this year.\n\n{self.vendors[-1]['name']}", read=True)
        for i, j in enumerate(self.jobs[4:18]):
            if j["stage"] == "Quoted":
                continue
            c, done = j["customer"], j["stage"] in ("Punch list", "Invoiced", "Paid")
            kind = [0, 1 if done else 2, 1 if done else 2, 0 if done else 3][i % 4]  # nobody thanks us for work that is still to come
            text = [f"Thanks {first}, {j['po']} is attached. Please go ahead.", f"Everyone is happy with how it turned out. Thank you for the quick work on job {j['no']}.", f"Can you tell me when to expect your crew for job {j['no']}?", f"Please use the side entrance at {c['address'].split(',')[0]}. The front is being painted."][kind]
            self.got(-3 - i * 2, 9 + i % 7, c, [f"{j['po']}", "Thank you", "Timing", "Getting in"][kind], f"Hi {first},\n\n{text}\n\n{c['contact']}\n{c['name']}", read=True)
            self.sent.append({"to": [c["email"]], "subject": "Re: " + [f"{j['po']}", "Thank you", "Timing", "Getting in"][kind], "at": self.at(-3 - i * 2, 16, i).timestamp(),
                              "body": f"Hi {c['contact'].split()[0]},\n\n" + ["Got it, the order is in. I'll write again when we have a date.", "So glad to hear it. Call me any time.", f"We have you down for {day(j['visit'])}. I'll confirm the day before.", "Will do, I've told the crew."][kind] + f"\n\n{first}"})
        for d in range(0, 10):
            if workday(self.today, d).weekday() == 0:
                self.event(d, 8, 30, "Monday stand-up", "Front office", [self.owner, self.manager, self.crew])
        self.event(2, 13, 60, "Lunch with " + self.manager["name"].split()[0] if self.manager is not me else "Payroll", "")
        self.event(4, 15, 30, "Dentist", "")

    # -------- files: path -> (kind, html or text, date)
    def put(self, path, kind, body, days=-10):
        self.files.append((path, kind, body, self.at(days, 9 + len(path) % 8, len(path) % 60)))

    def table(self, head, rows):
        cell = lambda v: f"<td sdval='{v}' sdnum='1033;0;#,##0.00'>{v}</td>" if isinstance(v, float) else f"<td sdval='{v}' sdnum='1033;'>{v}</td>" if isinstance(v, int) else f"<td>{html.escape(str(v))}</td>"
        return "<table border=1 cellpadding=4 style='border-collapse:collapse'><tr>" + "".join(f"<td width={max(60, 8 * max(len(str(x)) for x in [h, *(row[i] for row in rows)]))} bgcolor='#dde5ee'><b>{h}</b></td>" for i, h in enumerate(head)) + "</tr>" + "".join("<tr>" + "".join(map(cell, row)) + "</tr>" for row in rows) + "</table>"

    def letter(self, title, *parts):
        return f"<p><b>{html.escape(self.name)}</b></p><h1>{html.escape(title)}</h1>" + "".join(p if p.startswith("<") else f"<p>{html.escape(p)}</p>" for p in parts)

    def bill(self, lines):
        sub, off, ship, total = self.lines_total(lines)
        rows = [[p["sku"], p["name"], n, float(p["price"]), float(p["price"] * n)] for p, n in lines]
        return self.table(["Item", "Description", "Qty", "Each", "Amount"], rows) + f"<p>Subtotal {money(sub)}<br>Discount {money(off)}<br>Delivery {money(ship)}<br><b>Total {money(total)}</b></p>"

    def paperwork(self):
        yr, S, me = self.today.year, "S/", "me/"
        prices = lambda f: self.table(["Item", "Description", "Vendor", "Our cost", "Price", "Weeks to arrive"], [[p["sku"], p["name"], self.vendors[p["vendor"]]["name"], float(round(p["cost"] * f)), float(round(p["price"] * f)), p["weeks"]] for p in self.products])
        self.put(f"{S}Price lists/Price list {yr}.xlsx", "xlsx", prices(1), -40)
        self.put(f"{S}Price lists/Old/Price list {yr - 1}.xlsx", "xlsx", prices(0.93), -250)
        self.put(f"{me}Downloads/Price list (1).xlsx", "xlsx", prices(0.93), -245)
        self.put(f"{S}Job list.xlsx", "xlsx", self.table(["Job", "Customer", "Stage", "Amount", "Ordered", "Date", "Purchase order", "Who", "Items"],
                 [[j["no"], j["customer"]["name"], j["stage"], float(j["total"]), str(j["ordered"]), str(j["visit"]), j["po"] if j["stage"] != "Quoted" else "", j["lead"]["name"], ", ".join(f"{n} x {p['sku']}" for p, n in j["lines"])] for j in self.jobs]), 0)
        self.put(f"{S}Customers.xlsx", "xlsx", self.table(["Customer", "Contact", "Email", "Phone", "Address"], [[c[k] for k in ("name", "contact", "email", "phone", "address")] for c in self.customers]), -15)
        self.put(f"{S}Vendors.xlsx", "xlsx", self.table(["Vendor", "Contact", "Email"], [[v["name"], v["contact"], v["email"]] for v in self.vendors]), -90)
        open_inv = [j for j in self.jobs if j["stage"] == "Invoiced"]
        self.put(f"{S}Accounting/Unpaid invoices.xlsx", "xlsx", self.table(["Invoice", "Customer", "Amount", "Sent", "Due"], [[j["no"], j["customer"]["name"], float(self.lines_total(self.billed(j))[3]), str(j["visit"]), str(j["visit"] + dt.timedelta(30))] for j in open_inv]), -2)
        for j in self.jobs:
            c, d = j["customer"], f"{S}Jobs/{j['no']} {j['customer']['name']}/"
            self.put(d + f"Quote {j['no']}.docx", "docx", self.letter(f"Quote {j['no']}", f"For {c['name']}, {c['contact']}", c["address"], self.bill(j["lines"]), "Good for 30 days. Half is due with the order, the rest when the work is done."), (j["ordered"] - self.today).days * 5 // 7 - 4)
            if j["stage"] == "Quoted":
                continue
            self.put(d + f"{j['po']}.pdf", "pdf", f"<p><b>{html.escape(c['name'])}</b><br>{c['address']}</p><h1>Purchase order {j['po']}</h1><p>To {html.escape(self.name)}</p>" + self.bill(j["lines"]) + f"<p>Approved by {c['contact']}</p>", (j["ordered"] - self.today).days * 5 // 7)
            if j["stage"] in ("Scheduled", "Punch list", "Invoiced", "Paid"):
                self.put(d + "Site notes.txt", "txt", f"{c['name']}  job {j['no']}\n{self.crew['name']}\n\n" + "\n".join("- " + n[0].lower() + n[1:] for n in j["notes"]) + f"\n\nask for {c['contact'].split()[0]} at the desk {c['phone']}\n", -1 if j["stage"] == "Punch list" else -20)
            if j["stage"] in ("Invoiced", "Paid"):
                self.put(d + f"Invoice {j['no']}.pdf", "pdf", self.letter(f"Invoice {j['no']}", f"Bill to {c['name']}, {c['address']}", f"Their order: {j['po']}", self.bill(self.billed(j)), f"Due {short(j['visit'] + dt.timedelta(30))}"), (j["visit"] - self.today).days * 5 // 7)
        self.put(f"{S}Office/How we quote.docx", "docx", self.letter("How we quote", "Always use the price list for this year. Old lists are kept only to look things up.", "Orders of $10,000 or more before discount get 8% off.", "Delivery is 4% of the price after the discount.",
                 "A quote is good for 30 days. Half is due with the order.", "Give the longest arrival time on the list as the date, plus one week for us to schedule the crew.", f"Anything below our cost plus 30% needs a yes from {self.owner['name']}."), -120)
        self.put(f"{S}Office/Time off and hours.docx", "docx", self.letter("Time off and hours", "Office hours are 8 to 5, Monday to Friday.", "Ask for time off two weeks ahead. " + self.manager["name"] + " keeps the calendar.", "The shop is closed on New Year's Day, Memorial Day, July 4, Labor Day, Thanksgiving and Christmas Day."), -300)
        self.put(f"{S}Office/Quote template.docx", "docx", self.letter("Quote [number]", "For [customer], [contact]", "[address]", self.table(["Item", "Description", "Qty", "Each", "Amount"], [["", "", "", "", ""]] * 3), "Good for 30 days. Half is due with the order, the rest when the work is done."), -200)
        self.put(f"{S}Office/Phone list.xlsx", "xlsx", self.table(["Name", "Job", "Email", "Extension"], [[p["name"], p["title"], p["email"], 101 + i] for i, p in enumerate(self.people)]), -60)
        mine = [j for j in self.jobs if j["lead"] is self.me]
        self.put(f"{me}Documents/Notes.txt", "txt", "call back list\n" + "\n".join(f"- {j['customer']['contact']} {j['customer']['phone']} ({j['customer']['name']})" for j in mine[:5]) + "\n\nremember: 8% at 10k, delivery 4%\nwarehouse door code is on the board\n", -1)
        self.put(f"{me}Documents/Follow ups.xlsx", "xlsx", self.table(["Customer", "Last talked", "Next step"], [[j["customer"]["name"], str(workday(self.today, -3 - i)), ["Call about the date", "Send pictures", "Ask for a review", "Check if they need more"][i % 4]] for i, j in enumerate(mine[:7])]), -3)
        self.put(f"{me}Documents/Expenses {self.today:%B}.xlsx", "xlsx", self.table(["Date", "What", "Amount"], [[str(workday(self.today, -d)), w, a] for d, w, a in ((2, "Gas", 41.18), (4, "Lunch with customer", 36.5), (5, "Parking", 12.0), (9, "Tape and felt pads", 18.74))]), -2)
        v = self.vendors[0]
        self.put(f"{me}Downloads/{v['name']} catalog.pdf", "pdf", f"<h1>{html.escape(v['name'])}</h1>" + "".join(f"<h2>{p['name']}</h2><p>Item {p['sku']}. Usually ships in {p['weeks']} weeks.</p>" for p in self.products if p["vendor"] == 0), -70)

    def billed(self, j):
        return [(j["lines"][0][0], self.wrong[1])] + j["lines"][1:] if j is self.wrong[0] else j["lines"]

    # -------- what the lab needs
    def config(self):
        domains = {c["email"].split("@")[1] for c in self.customers} | {v["email"].split("@")[1] for v in self.vendors} | {m["from"].split("@")[1] for m in self.mail}
        rec = [[self.zone, "A", "198.51.100.20"], [f"mail.{self.zone}", "A", "198.51.100.20"], [self.zone, "MX", f"10 mail.{self.zone}"]] + [[f"{h}.box.{self.zone}", "A", "203.0.113.10"] for h in ("hs", "ergon", "coolify")]
        r = random.Random(f"{self.name}/m365")
        return {"name": self.name, "what": self.t["what"], "trade": self.trade, "zone": self.zone, "base": f"box.{self.zone}", "people": self.people, "records": rec, "made_up": sorted(domains - {self.zone}),
                "m365": {"tenant": f"{r.getrandbits(32):08x}-0000-4000-8000-{r.getrandbits(48):012x}", "client_id": f"{r.getrandbits(32):08x}-1111-4000-8000-{r.getrandbits(48):012x}", "client_secret": "lab~" + secrets.token_urlsafe(24), **self.like.get("m365", {})},
                "me": self.me["email"], "apps": self.t["apps"], "mail": self.mail, "sent": self.sent, "events": self.events, "work": self.work,
                "jobs": [{"no": j["no"], "customer": j["customer"]["name"], "stage": j["stage"], "amount": j["total"], "date": str(j["visit"]), "who": j["lead"]["name"]} for j in self.jobs]}


def office_files(c, out):
    """Real Word, Excel and PDF files, made by LibreOffice, zipped with the dates they would have."""
    tmp = tempfile.mkdtemp(dir=out)
    try:
        for kind, flt, to in (("xlsx", "HTML (StarCalc)", "xlsx:Calc MS Excel 2007 XML"), ("docx", "HTML (StarWriter)", "docx:MS Word 2007 XML"), ("pdf", "HTML (StarWriter)", "pdf:writer_pdf_Export")):
            os.makedirs(f"{tmp}/{kind}")
            for i, (_, k, body, _) in enumerate(c.files):
                if k == kind:
                    open(f"{tmp}/{kind}/{i}.html", "w").write(f"<!doctype html><meta charset=utf-8><style>body,td{{font-family:Calibri,Carlito,sans-serif;font-size:11pt}}h1{{font-size:18pt}}</style><body>{body}")
            subprocess.run(["soffice", f"-env:UserInstallation=file://{tmp}/profile", "--headless", f"--infilter={flt}", "--convert-to", to, "--outdir", f"{tmp}/out", *[f"{tmp}/{kind}/{f}" for f in sorted(os.listdir(f"{tmp}/{kind}"))]],
                           check=True, timeout=300, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        with zipfile.ZipFile(f"{out}/pc.zip", "w", zipfile.ZIP_DEFLATED) as z:
            for i, (path, kind, body, at) in enumerate(c.files):
                data = body.replace("\n", "\r\n").encode() if kind == "txt" else open(f"{tmp}/out/{i}.{kind}", "rb").read()
                z.writestr(zipfile.ZipInfo(path, at.timetuple()[:6]), data, zipfile.ZIP_DEFLATED)
    finally:
        shutil.rmtree(tmp)


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("out")
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--trade", choices=TRADES)
    ap.add_argument("--as", dest="role", choices=["sales", "pm", "office"])
    ap.add_argument("--like", metavar="COMPANY_JSON", help="keep that company's internet names and Microsoft app, so this one can move into its lab (lab.py start --company)")
    a = ap.parse_args()
    pick = random.Random(a.seed)
    trade, role = pick.choice(list(TRADES)), pick.choice(["sales", "pm", "office"])
    c = Company(a.seed, a.trade or trade, a.role or role, dt.date.today(), a.like and json.load(open(a.like)))
    os.makedirs(a.out, exist_ok=True)
    office_files(c, a.out)
    json.dump(c.config(), open(f"{a.out}/company.json", "w"), indent=1)
    print(f"{c.name}, {c.t['what']}: {len(c.people)} people, {len(c.jobs)} jobs, {len(c.mail)} mails, {len(c.files)} files; you are {c.me['name']}, {c.me['title']}")
