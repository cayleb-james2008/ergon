#!/usr/bin/env python3
"""Own-files check: questions whose answer sits in the person's uploaded files, on a real model.

The box also has the sample warehouse board. Each ask lists words the right answer must contain
(taken from the uploaded files); a reply that leans on the sample board alone fails.

  python3 scripts/own_files_check.py target/release/ergon --real-model URL,MODEL,KEYFILE [--runs 3]
"""
import argparse, os, sys, tempfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import loadtest as lt  # noqa: E402

FILES = {
    "orders.csv": "job,item,qty,due,status\nRidgeway,oak desk,4,2026-12-14,ready\nHarbor,chair,12,2026-12-15,open\nMaple School,desk,22,2026-12-18,open\n",
    "prices.csv": "item,unit_price\noak desk,640\nchair,120\ndesk,410\n",
}
# ask -> words that must all appear (case-insensitive)
ASKS = [
    ("which orders are open and what's due first?", ["harbor", "12-15"]),
    ("is Harbor going to be late?", ["12-15"]),
    ("what is the Ridgeway order worth?", ["2560"]),
    ("what do I owe the crew this week, jobs and dates?", ["ridgeway", "12-14"]),
    ("list every order with its due date", ["ridgeway", "harbor", "maple", "12-18"]),
]

ap = argparse.ArgumentParser()
ap.add_argument("binary")
ap.add_argument("--real-model", required=True)
ap.add_argument("--runs", type=int, default=2)
ap.add_argument("--only", type=int, default=0, help="run just ask N (1-based)")
a = ap.parse_args()
url, model, keyfile = a.real_model.split(",")
tmp = tempfile.mkdtemp(prefix="ownfiles-")
box = lt.Box(a.binary, os.path.join(tmp, "data"), 0, os.path.join(tmp, "box.log"))
box.env.update(ERGON_MODEL_BASE_URL=url, ERGON_MODEL_ID=model, ERGON_MODEL_API_KEY=open(os.path.expanduser(keyfile)).read().strip(),
               ERGON_DISABLE_HOST_APP_SCAN="1", ERGON_UPDATE_MODE="off")
box.start()
fails = total = 0
try:
    c = lt.Client(box, lt.Stats("ownfiles"))
    st, js = c.req("POST", "/api/auth/setup", {"username": "pat", "password": lt.PASSWORD, "display_name": "Pat Lee", "email": "pat@example.test", "setup_code": lt.SETUP_CODE})
    assert st in (200, 201), (st, js)
    for p, t in FILES.items():
        c.req("POST", "/api/files/upload", {"path": p, "content": t})
    for run in range(a.runs):
        for n, (ask, need) in enumerate(ASKS, 1):
            if a.only and n != a.only:
                continue
            st, js = c.req("POST", "/api/threads", {})
            assert st in (200, 201), (st, js)
            tid = js.get("id") or js.get("thread", {}).get("id")
            st, js = c.req("POST", "/api/chat", {"thread_id": tid, "message": ask}, timeout=240)
            msgs = js.get("messages", []) if isinstance(js, dict) else []
            at = max((k for k, m in enumerate(msgs) if m.get("role") == "user" and m.get("content") == ask), default=-1)
            reply = "\n".join(str(m.get("content", "")) for m in msgs[at + 1:] if m.get("role") == "assistant")
            missing = [w for w in need if w.lower() not in reply.lower().replace(",", "")]
            if not reply.strip():
                print(f"\n!! EMPTY REPLY: status {st}, raw {str(js)[:1500]}")
                print(open(os.path.join(tmp, "box.log"), errors="replace").read()[-2500:])
            total += 1
            fails += bool(missing)
            print(f"\n=== run {run + 1}: {ask}\n{reply[:700]}\n-> {'MISSING ' + str(missing) if missing else 'ok'}")
finally:
    box.stop()
print(f"\n{fails} of {total} answers missed what the uploaded files say")
sys.exit(1 if fails else 0)
