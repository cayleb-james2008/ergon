#!/usr/bin/env python3
"""Real-model proof of the online-lead workflow, timed against doing it by hand.

  python3 scripts/leads_proof.py BINARY --key-file PATH [--out DIR]

Starts a fresh Ergon (demo mode), the stand-in vendor website, and a mailbox that catches what
Ergon sends. Four made-up leads arrive in different styles. For each one the script times the
agent from email-arrived to ready-for-approval, checks the ticket numbers against the vendor
website's own prices, checks nothing left before approval, then approves like a phone tap and
checks the ticket was filed and the reply sent. Writes DIR/leads-proof.json. The key is read from
the file and handed to the server in memory; it is never printed or written.
"""
import argparse, http.client, json, os, socket, socketserver, subprocess, sys, tempfile, threading, time, urllib.request

BASE = "https://opencode.ai/inference/go/openai/v1"
HERE = os.path.dirname(os.path.abspath(__file__))
SENT = []

LEADS = [  # label, from, subject, body, expected status, expected total in cents
    ("direct email, known school", "kdoyle@maplegrove-schools.example", "New website quote request",
     "Hi,\n\nWe need 40 stackable chairs and 2 whiteboards for the cafeteria by August 15. Could you send a quote?\n\nKaren Doyle\nMaple Grove Regional High School", "waiting", 40 * 6800 + 2 * 37000),
    ("website form, email inside the form", "forms@website-leads.example", "Website inquiry: gym seating",
     "Name: Tom Reyes\nEmail: treyes@westbrook-athletics.example\nOrganization: Westbrook Athletic Boosters\nPhone: 860-555-0171\nMessage: We would like to add 2 bleacher sections to the gym before the winter season, needed by December 1. Please quote.", "waiting", 2 * (1425000 + 210000)),
    ("library on a different price list", "director@cedarhill-library.example", "Request a quote: shelving",
     "Hello, this is Priya Nair at Cedar Hill Public Library. We are looking at 6 library shelving units and 4 whiteboards for the new reading room, needed by March 1. What would that run?", "waiting", 6 * (52000 + 9500) + 4 * (33500 + 6000)),
    ("unknown sender, no quantity", "sam@brookfield-academy.example", "New lead: desks",
     "Hi, I'm Sam at a small academy and we need new desks for our classrooms. How much are they?", "needs_info", None),
]


class Mailbox(socketserver.StreamRequestHandler):
    def handle(self):
        say = lambda l: self.wfile.write((l + "\r\n").encode())
        say("220 catcher")
        while line := self.rfile.readline():
            c = line.decode(errors="replace").strip().upper()
            if c.startswith("EHLO"):
                say("250-x"); say("250 AUTH PLAIN LOGIN")
            elif c.startswith("AUTH"):
                say("235 ok")
            elif c == "DATA":
                say("354 go")
                raw = b""
                while (p := self.rfile.readline()) and p != b".\r\n":
                    raw += p
                SENT.append(raw.decode(errors="replace"))
                say("250 queued")
            elif c == "QUIT":
                say("221 bye"); break
            else:
                say("250 ok")


def free_port():
    s = socket.socket(); s.bind(("127.0.0.1", 0)); p = s.getsockname()[1]; s.close(); return p


def call(port, method, path, body=None):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=300)
    c.request(method, path, json.dumps(body) if body is not None else None, {"Content-Type": "application/json"})
    r = c.getresponse(); raw = r.read().decode()
    try:
        return r.status, json.loads(raw)
    except ValueError:
        return r.status, raw


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary"); ap.add_argument("--key-file", required=True)
    ap.add_argument("--out", default=os.path.join(HERE, "..", "evidence", "leads"))
    ap.add_argument("--base", default=BASE); ap.add_argument("--model", default="deepseek-v4.1-flash")
    a = ap.parse_args()
    key = open(a.key_file).read().strip()
    os.makedirs(a.out, exist_ok=True)
    tmp = tempfile.mkdtemp(prefix="leads-proof-")
    app, pport, mport = free_port(), free_port(), free_port()
    mb = socketserver.ThreadingTCPServer(("127.0.0.1", mport), Mailbox); mb.daemon_threads = True
    threading.Thread(target=mb.serve_forever, daemon=True).start()
    portal = subprocess.Popen([sys.executable, os.path.join(HERE, "mock_portal.py"), str(pport)])
    env = dict(os.environ, ERGON_DATA_DIR=tmp, ERGON_MODEL_BASE_URL=a.base, ERGON_MODEL_ID=a.model, ERGON_MODEL_API_KEY=key,
               ERGON_NO_AUTO_MODEL="1", ERGON_LOG_STDERR="0", ERGON_DISABLE_SCHEDULER="1", ERGON_DEMO_MODE="1", ERGON_MAIL_SEND="on", ERGON_ALLOW_LOCAL_CONNECTORS="1")
    srv = subprocess.Popen([a.binary, "--no-open", "--host", "127.0.0.1", "--port", str(app), "--data", tmp], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    results, ok = [], True
    try:
        for _ in range(100):
            try:
                socket.create_connection(("127.0.0.1", app), 1).close(); socket.create_connection(("127.0.0.1", pport), 1).close(); break
            except OSError:
                time.sleep(0.2)
        portal_url = f"http://127.0.0.1:{pport}"
        st, _ = call(app, "POST", "/api/desk/demo/seed", {"portal_url": portal_url, "smtp": {"host": "127.0.0.1", "port": mport, "security": "plain_loopback_test", "username": "u", "password": "p", "from": "estimating@demo-furnishings.example"}})
        assert st == 201, (st, _)
        call(app, "POST", "/api/active-person", {"id": "dana-whitfield"})
        for label, frm, subj, body, want, total in LEADS:
            before_tickets = len(call(pport, "GET", "/api/tickets")[1]["tickets"]); before_mail = len(SENT)
            t0 = time.time()
            st, v = call(app, "POST", "/api/desk/inbound", {"from": frm, "to": "dana@demo-furnishings.example", "subject": subj, "body": body})
            ready = time.time() - t0
            case = v.get("case", {}) if isinstance(v, dict) else {}
            checks = {"status": case.get("status") == want,
                      "total": total is None or case.get("total_cents") == total,
                      "held_not_sent": len(call(pport, "GET", "/api/tickets")[1]["tickets"]) == before_tickets and len(SENT) == before_mail}
            pend = [d for d in call(app, "GET", "/api/decisions")[1]["decisions"] if d["status"] == "pending"]
            t1 = time.time()
            for d in pend:
                call(app, "POST", f"/api/decisions/{d['id']}/approve")
            approve = time.time() - t1
            if want == "waiting":
                checks["ticket_filed"] = len(call(pport, "GET", "/api/tickets")[1]["tickets"]) == before_tickets + 1
                checks["reply_sent"] = len(SENT) == before_mail + 1 and (f"${total/100:,.2f}" in SENT[-1])
            else:
                checks["asked_not_priced"] = len(SENT) == before_mail + 1 and "$" not in (SENT[-1].split("\r\n\r\n", 1)[-1])
            first = (case.get("reply") or {}).get("body", "").lower().split("\n\n")
            checks["greeted_once"] = len(first) < 2 or not first[1].startswith(("hi ", "hello ", "dear "))
            ok &= all(checks.values())
            results.append({"lead": label, "ready_seconds": round(ready, 1), "approve_seconds": round(approve, 1), "checks": checks, "steps": case.get("steps"), "total_cents": case.get("total_cents"), "status": case.get("status"), "reply": case.get("reply", {}).get("body")})
            print(f"{'PASS' if all(checks.values()) else 'FAIL'}  {label}: ready in {ready:.1f}s, approvals applied in {approve:.1f}s {[k for k, x in checks.items() if not x]}", flush=True)
    finally:
        srv.terminate(); portal.terminate(); mb.shutdown()
    json.dump({"model": a.model, "results": results, "all_passed": ok}, open(os.path.join(a.out, "leads-proof.json"), "w"), indent=2)
    sys.exit(0 if ok else 1)


main()
