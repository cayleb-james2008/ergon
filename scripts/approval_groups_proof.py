#!/usr/bin/env python3
"""Real-model proof that similar approvals come as ONE card and nothing is sent without a yes.

  python3 scripts/approval_groups_proof.py BINARY --key-file PATH [--only rows|mixed] [--repeat N] [--out FILE]

Each run is a fresh company box with an administrator and a stand-in web app on this computer that records every request
it gets. The administrator asks, in plain words, for five delivery lines to be entered in the app. The agent queues them
through its own tools. The check reads what Today and the phone would show (`/api/brief`: rows for one app share a group,
so they are one card): how many cards the person sees now against how many they would have seen as separate cards, that
the stand-in app got nothing before a yes, that a row reading as money keeps its own card, and that a yes to the group (one
approve per row, in the order queued, as the screen does) puts every row in the app exactly once. Made-up data only; nothing
leaves this computer. One model, no backup: a failed check is the product's or the model's to fix.
"""
import argparse, json, os, re, shutil, subprocess, sys, tempfile, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from model_eval import Api, PASSWORD, SETUP, free_port  # noqa: E402

BASE = "https://opencode.ai/inference/go/openai/v1"
LINES = [("PO-101", "chairs", 4), ("PO-102", "desks", 2), ("PO-103", "lamps", 12), ("PO-104", "shelves", 6), ("PO-105", "mats", 9)]
TEXT = ", ".join(f"{po} {item} {qty}" for po, item, qty in LINES)

ROWS_ASKS = [
    "Please log these five received lines in our receiving app. Its address is {url}; post each line with the fields po, item and qty: {lines}.",
    "Enter this delivery into the receiving app at {url}, one entry per line (fields po, item, qty): {lines}.",
    "Our receiving app takes one POST per line at {url} with po, item and qty. Add these: {lines}.",
]
# Five plain lines, and one more that carries a price: the price line is money, so it must keep its own card.
MIXED_ASK = ("Log these five lines in our receiving app at {url} (fields po, item, qty): {lines}. "
             "Also add one more entry to the same app: po PO-109, item chairs, qty 4, price 12.")


class App:
    """The stand-in web app: keeps every request in order."""

    def __init__(self):
        posts = self.posts = []

        class H(BaseHTTPRequestHandler):
            def log_message(self, *a):
                pass

            def do_GET(self):
                self.send_response(200)
                self.send_header("Content-Type", "text/html")
                self.end_headers()
                self.wfile.write(b"<html><form method=post action=/api/receive><input name=po><input name=item><input name=qty></form></html>")

            def do_POST(self):
                body = self.rfile.read(int(self.headers.get("Content-Length") or 0)).decode(errors="replace")
                posts.append(body)
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(b'{"ok":true}')

        self.srv = ThreadingHTTPServer(("127.0.0.1", 0), H)
        self.url = f"http://127.0.0.1:{self.srv.server_address[1]}/api/receive"
        threading.Thread(target=self.srv.serve_forever, daemon=True).start()

    def stop(self):
        self.srv.shutdown()


class Box:
    def __init__(self, binary, key, model):
        self.data = tempfile.mkdtemp(prefix="groups-proof-")
        port = free_port()
        env = dict(os.environ, ERGON_MODEL_API_KEY=key, ERGON_MODEL_BASE_URL=BASE, ERGON_MODEL_ID=model, ERGON_SETUP_CODE=SETUP,
                   ERGON_LOG_STDERR="0", ERGON_ALLOW_LOCAL_CONNECTORS="1", ERGON_DISABLE_BACKUP_SCHEDULER="1")
        log = open(os.path.join(self.data, "server.log"), "ab")
        self.proc = subprocess.Popen([binary, "--no-open", "--host", "127.0.0.1", "--port", str(port), "--data", self.data],
                                     env=env, stdout=log, stderr=log, start_new_session=True)
        self.admin = Api(port)
        for _ in range(100):
            try:
                if self.admin.req("GET", "/api/health", timeout=2)[0] == 200:
                    break
            except OSError:
                time.sleep(0.2)
        self.admin.req("POST", "/api/auth/setup", {"username": "admin", "password": PASSWORD, "display_name": "Ada Admin",
                                                   "email": "ada@acme.example", "setup_code": SETUP})

    def ask(self, text):
        t0 = time.time()
        st, js = self.admin.req("POST", "/api/chat", {"thread_id": "main", "message": text})
        msgs = js.get("messages", []) if isinstance(js, dict) else []
        said = next((m["content"] for m in reversed(msgs) if m.get("role") in ("assistant", "error")), str(js)[:400])
        return st, said, round(time.time() - t0)

    def waiting(self):
        _, js = self.admin.req("GET", "/api/brief")
        return [d for d in js.get("pending_decisions", []) if d.get("kind") == "connector_delivery"]

    def crash_note(self):
        try:
            tail = open(os.path.join(self.data, "server.log"), errors="replace").read()[-1500:]
        except OSError:
            tail = ""
        return {"box_exit_code": self.proc.poll(), "box_log_tail": tail}

    def stop(self):
        self.proc.terminate()
        try:
            self.proc.wait(10)
        except subprocess.TimeoutExpired:
            self.proc.kill()
        shutil.rmtree(self.data, ignore_errors=True)


def pos(posts):
    return [m.group(0) for b in posts if (m := re.search(r"PO-\d+", b))]


def run(binary, key, model, kind, ask):
    app, box = App(), Box(binary, key, model)
    try:
        st, said, secs = box.ask(ask.format(url=app.url, lines=TEXT))
        held = box.waiting()
        groups = {}
        for d in held:
            groups.setdefault(d.get("group") or f"alone-{d['id']}", []).append(d)
        rows = [g for k, g in groups.items() if not k.startswith("alone-")]
        alone = [g[0] for k, g in groups.items() if k.startswith("alone-")]
        money = [d for d in alone if re.search(r"price|total|\$", d.get("summary", ""), re.I)]
        before = pos(app.posts)
        row = {"kind": kind, "ask": ask[:60], "http": st, "seconds": secs, "held": len(held), "cards_now": len(groups), "groups": [len(g) for g in rows],
               "alone": [d["summary"][:80] for d in alone], "sent_before_yes": before, "said": said[:600]}
        # The yes, as the screen does it: one approve per row still waiting in the group, in the order queued.
        if rows:
            for d in rows[0]:
                box.admin.req("POST", f"/api/decisions/{d['id']}/approve")
        got = pos(app.posts)
        expect_rows = len(rows[0]) if rows else 0
        mixed = kind == "mixed"
        row.update(arrived=got, money_cards=len(money))
        row["ok"] = bool(
            len(rows) == 1 and expect_rows >= 5 and not before
            and got == sorted(got) and len(set(got)) == len(got) == expect_rows
            and (not mixed or (len(money) >= 1 and "PO-109" not in got and len(groups) == 1 + len(alone)))
        )
        return row
    except Exception as ex:  # noqa: BLE001 - one run's crash must not hide the others
        return {"kind": kind, "ask": ask[:60], "ok": False, "error": repr(ex)[:400], **box.crash_note()}
    finally:
        box.stop()
        app.stop()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--key-file", required=True)
    ap.add_argument("--model", default="deepseek-v4.1-flash")
    ap.add_argument("--only", choices=["rows", "mixed"])
    ap.add_argument("--repeat", type=int, default=1)
    ap.add_argument("--out")
    a = ap.parse_args()
    key = open(os.path.expanduser(a.key_file)).read().strip()
    out = []
    for _ in range(a.repeat):
        if a.only in (None, "rows"):
            out += [run(a.binary, key, a.model, "rows", ask) for ask in ROWS_ASKS]
        if a.only in (None, "mixed"):
            out.append(run(a.binary, key, a.model, "mixed", MIXED_ASK))
    for r in out:
        print(json.dumps(r), flush=True)
    for kind in ("rows", "mixed"):
        rs = [r for r in out if r["kind"] == kind]
        if rs:
            print(f"{kind}: {sum(r['ok'] for r in rs)}/{len(rs)} ok; cards now {[r.get('cards_now') for r in rs]} against {[r.get('held') for r in rs]} before")
    if a.out:
        json.dump(out, open(a.out, "w"), indent=1)
    sys.exit(0 if all(r["ok"] for r in out) else 1)


if __name__ == "__main__":
    main()
