#!/usr/bin/env python3
"""Stand-in for the separate website an estimator files lead tickets on (demo data only).

Run:  python3 scripts/mock_portal.py [port]      (default 18490)
Pages: /  tickets and order changes filed so far, /new  the form a person fills by hand.
API:   GET /api/accounts?q=  /api/catalog?q=  /api/history?account=   POST /api/tickets   GET, POST /api/changes
       (/api/changes stands in for the manufacturer's page where an order change is filed)
"""
import html, json, sys, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse

ACCOUNTS = [
    {"id": "A-1042", "org": "Maple Grove Regional High School", "domain": "maplegrove-schools.example", "district": "Maple Grove Regional", "price_list": "STATE-2026", "tax_exempt": True, "ship_to": "200 School St, Maple Grove, CT", "terms": "Net 30", "rep": "Joe Marino"},
    {"id": "A-0877", "org": "Westbrook Athletic Boosters", "domain": "westbrook-athletics.example", "district": "Westbrook Public Schools", "price_list": "STATE-2026", "tax_exempt": True, "ship_to": "15 Field Rd, Westbrook, CT", "terms": "Net 30", "rep": "Joe Marino"},
    {"id": "A-1190", "org": "Cedar Hill Public Library", "domain": "cedarhill-library.example", "district": "Cedar Hill", "price_list": "MUNI-2026", "tax_exempt": True, "ship_to": "4 Library Ln, Cedar Hill, MA", "terms": "Net 45", "rep": "Joe Marino"},
]
CATALOG = [  # price_cents is each, per price list; install_cents is per unit
    {"sku": "CH-STK", "desc": "Stackable classroom chair", "tags": "chair chairs seating classroom", "price_cents": {"STATE-2026": 6800, "MUNI-2026": 7400}, "install_cents": 0, "lead_days": 21},
    {"sku": "DK-ADJ", "desc": "Adjustable student desk", "tags": "desk desks student classroom", "price_cents": {"STATE-2026": 14200, "MUNI-2026": 15500}, "install_cents": 1800, "lead_days": 28},
    {"sku": "SH-LIB", "desc": "Library shelving unit (7 ft, double-faced)", "tags": "shelving shelf shelves library", "price_cents": {"STATE-2026": 48500, "MUNI-2026": 52000}, "install_cents": 9500, "lead_days": 35},
    {"sku": "BL-15", "desc": "Telescopic bleacher section (15 row)", "tags": "bleacher bleachers gym athletic seating", "price_cents": {"STATE-2026": 1425000, "MUNI-2026": 1510000}, "install_cents": 210000, "lead_days": 70},
    {"sku": "AU-SEAT", "desc": "Upholstered auditorium seat", "tags": "auditorium seat seats theater", "price_cents": {"STATE-2026": 23500, "MUNI-2026": 25500}, "install_cents": 4500, "lead_days": 56},
    {"sku": "WB-48", "desc": "Whiteboard 4x8 ft", "tags": "whiteboard whiteboards board", "price_cents": {"STATE-2026": 31000, "MUNI-2026": 33500}, "install_cents": 6000, "lead_days": 14},
]
TICKETS = [
    {"id": "TKT-1000", "account_id": "A-1042", "project": "Library and classroom refresh", "status": "closed", "total_cents": 2108000, "filed": "2026-09-14"},
]
REQUIRED = ["account_id", "contact", "email", "lines", "ship_to", "need_by"]
CHANGES = []  # order changes filed on the manufacturer's page
CHANGE_REQUIRED = ["order_id", "changes", "new_total_cents"]


def match(row, q, fields):
    q = q.lower().strip()
    return bool(q) and any(q in str(row[f]).lower() or str(row[f]).lower() in q for f in fields if row[f])


STYLE = """:root{color-scheme:light dark;--page:#f1f3f7;--panel:#fff;--ink:#12161c;--muted:#465162;--line:#d5dae2;--open:#d9eab8;--open-fg:#27400a;--shut:#dae0e9}
@media(prefers-color-scheme:dark){:root{--page:#181c22;--panel:#1e232a;--ink:#eceff3;--muted:#b2bac6;--line:#37404b;--open:#2f4519;--open-fg:#d3ea9f;--shut:#323a45}}
body{margin:0;padding:24px 16px;font:15px/22px Geist,ui-sans-serif,system-ui,sans-serif;background:var(--page);color:var(--ink)}main{max-width:780px;margin:0 auto}
h1{font-size:26px;line-height:32px;font-weight:500;margin:0 0 4px}p{margin:0 0 20px;color:var(--muted)}a{color:inherit}
ul{list-style:none;margin:0;padding:0;background:var(--panel);border:1px solid var(--line);border-radius:12px}
li{display:grid;grid-template-columns:1fr auto;gap:2px 16px;padding:14px 16px;border-top:1px solid var(--line)}li:first-child{border:0}
b{font-size:16px;font-weight:500;overflow-wrap:anywhere}small{font-size:13px;color:var(--muted)}.end{text-align:right;font-variant-numeric:tabular-nums}
span{justify-self:end;align-self:start;padding:0 8px;border-radius:999px;font-size:13px;background:var(--shut)}span.open{background:var(--open);color:var(--open-fg)}"""


def page(title, body):
    return (f"<!doctype html><html lang=en><meta charset=utf-8><meta name=viewport content='width=device-width,initial-scale=1'>"
            f"<title>{title}</title><style>{STYLE}</style><main><h1>State Contract Vendor Portal</h1>{body}</main></html>")


def tickets_page():
    names = {a["id"]: a["org"] for a in ACCOUNTS}
    e = lambda v: html.escape(str(v))
    rows = "".join(
        f"<li><b>{e(t.get('project') or t['id'])}</b><span class='{'open' if t['status'] == 'open' else ''}'>{e(t['status'].capitalize())}</span>"
        f"<small>{e(t['id'])}, {e(names.get(t['account_id'], t['account_id']))}, filed {e(t['filed'])}</small><div class=end>${t['total_cents']/100:,.2f}</div></li>"
        for t in reversed(TICKETS))
    what = lambda c: ", ".join("%s %s to %s" % (x["name"], x["from"], x["to"]) for x in c["changes"])
    changes = "".join(
        f"<li><b>{e(c['order_id'])}: {e(what(c))}</b><span class=open>Filed</span>"
        f"<small>{e(c['id'])}, {e(c['customer'])}, version {e(c['from_version'])} to {e(c['to_version'])}</small><div class=end>${c['new_total_cents']/100:,.2f}</div></li>"
        for c in reversed(CHANGES))
    more = f"<p>Order changes filed so far.</p><ul>{changes}</ul>" if CHANGES else ""
    return page("Tickets", f"<p>Quote tickets filed so far. <a href=/new>File a new ticket</a></p><ul>{rows}</ul>{more}")


class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def send(self, code, body, ctype="application/json"):
        data = (body if isinstance(body, str) else json.dumps(body)).encode()
        self.send_response(code)
        self.send_header("Content-Type", ctype + "; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        u = urlparse(self.path)
        q = parse_qs(u.query)
        one = lambda k: q.get(k, [""])[0]
        if u.path == "/":
            return self.send(200, tickets_page(), "text/html")
        if u.path == "/new":
            return self.send(200, page("New ticket", "<p><a href=/>Back to tickets</a></p><p>Account, contact, items, ship-to and need-by date are all required. (Filing by hand: look the account up, then each item's price, then type it all in.)</p>"), "text/html")
        if u.path == "/api/accounts":
            e, o = one("email"), one("org")
            hit = [a for a in ACCOUNTS if (e and e.lower().endswith("@" + a["domain"])) or match(a, o, ["org"])]
            return self.send(200, {"accounts": hit})
        if u.path == "/api/catalog":
            return self.send(200, {"items": [i for i in CATALOG if match(i, one("q"), ["tags", "desc"]) or any(w in i["tags"].split() for w in one("q").lower().split())]})
        if u.path == "/api/history":
            return self.send(200, {"tickets": [t for t in TICKETS if t["account_id"] == one("account")]})
        if u.path == "/api/tickets":
            return self.send(200, {"tickets": TICKETS})
        if u.path == "/api/changes":
            return self.send(200, {"changes": CHANGES})
        self.send(404, {"error": "not found"})

    def do_POST(self):
        path = urlparse(self.path).path
        if path not in ("/api/tickets", "/api/changes"):
            return self.send(404, {"error": "not found"})
        try:
            t = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        except ValueError:
            return self.send(400, {"error": "bad json"})
        if path == "/api/changes":
            missing = [k for k in CHANGE_REQUIRED if not t.get(k)]
            if missing:
                return self.send(422, {"error": "missing fields", "missing": missing})
            c = {**t, "id": f"CHG-{1001 + len(CHANGES)}", "filed": time.strftime("%Y-%m-%d")}
            CHANGES.append(c)
            return self.send(201, {"change_id": c["id"], "status": "filed"})
        missing = [k for k in REQUIRED if not t.get(k)]
        if missing:
            return self.send(422, {"error": "missing fields", "missing": missing})
        t = {**t, "id": f"TKT-{1001 + len(TICKETS) - 1}", "status": "open", "filed": time.strftime("%Y-%m-%d"), "total_cents": int(t.get("quote_total_cents", 0))}
        TICKETS.append(t)
        self.send(201, {"ticket_id": t["id"], "status": "open"})


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 18490
    srv = ThreadingHTTPServer(("127.0.0.1", port), H)
    print(srv.server_address[1], flush=True)  # the port really bound, so a caller can ask for 0 and never race for a free one
    srv.serve_forever()
