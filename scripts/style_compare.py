#!/usr/bin/env python3
"""Answer-style check: the same typical asks with the plain style off and on, on a real model.

Prints both answers for each ask with word and sentence-length counts, so a person can read them
side by side and see whether the plain style is shorter, clearer and still complete.

  python3 scripts/style_compare.py target/release/ergon --real-model URL,MODEL,KEYFILE
"""
import argparse, os, re, sys, tempfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import loadtest as lt  # noqa: E402

FILES = {
    "orders.csv": "job,item,qty,due,status\nRidgeway,oak desk,4,2026-12-14,ready\nHarbor,chair,12,2026-12-15,open\nMaple School,desk,22,2026-12-18,open\n",
    "receiving.md": "# Receiving a delivery\nCheck the packing slip against the PO. Count the boxes. Note damage on the driver's copy before signing. Put the goods on the right line. Log it in the board.\n",
    "meeting.md": "# Monday meeting\nHarbor panels are short by 2. Maple School delivery moved to Friday. Ruth owns the Harbor re-order. Sam will call the carrier about the pallet.\n",
}
ASKS = [
    "how do I receive a delivery here? give me the steps",
    "what's the status of my jobs this week?",
    "summarize the monday meeting",
    "which orders are open and what's due first?",
    "I need to tell the crew the Maple School delivery moved. what should I do?",
    "walk me through adding a new job to the board",
    "is Harbor going to be late?",
    "explain what you can do for me, short",
]

def words(t): return len(re.findall(r"\w+", t))
def avg_sentence(t):
    s = [x for x in re.split(r"[.!?\n]+", t) if x.strip()]
    return round(sum(words(x) for x in s) / max(1, len(s)), 1)

def run(binary, real, plain, runs):
    url, model, keyfile = real.split(",")
    tmp = tempfile.mkdtemp(prefix="style-")
    box = lt.Box(binary, os.path.join(tmp, "data"), 0, os.path.join(tmp, "box.log"))
    box.env.update(ERGON_MODEL_BASE_URL=url, ERGON_MODEL_ID=model, ERGON_MODEL_API_KEY=open(os.path.expanduser(keyfile)).read().strip(),
                   ERGON_DISABLE_HOST_APP_SCAN="1", ERGON_UPDATE_MODE="off", ERGON_PLAIN_STYLE="1" if plain else "0")
    box.start()
    out = []
    try:
        c = lt.Client(box, lt.Stats("style"))
        st, js = c.req("POST", "/api/auth/setup", {"username": "pat", "password": lt.PASSWORD, "display_name": "Pat Lee", "email": "pat@example.test", "setup_code": lt.SETUP_CODE})
        assert st in (200, 201), (st, js)
        for p, t in FILES.items():
            c.req("POST", "/api/files/upload", {"path": p, "content": t})
        for ask in ASKS * runs:
            st, js = c.req("POST", "/api/threads", {})
            assert st in (200, 201), (st, js)
            tid = js.get("id") or js.get("thread", {}).get("id")
            st, js = c.req("POST", "/api/chat", {"thread_id": tid, "message": ask}, timeout=240)
            msgs = js.get("messages", []) if isinstance(js, dict) else []
            at = max((k for k, m in enumerate(msgs) if m.get("role") == "user" and m.get("content") == ask), default=-1)
            out.append("\n".join(str(m.get("content", "")) for m in msgs[at + 1:] if m.get("role") == "assistant"))
    finally:
        box.stop()
    return out

ap = argparse.ArgumentParser()
ap.add_argument("binary")
ap.add_argument("--real-model", required=True)
ap.add_argument("--runs", type=int, default=3)
a = ap.parse_args()
before, after = run(a.binary, a.real_model, False, a.runs), run(a.binary, a.real_model, True, a.runs)
tb = ta = 0
for ask, b, n in zip(ASKS * a.runs, before, after):
    tb, ta = tb + words(b), ta + words(n)
    print(f"\n=== {ask}\n--- OFF ({words(b)} words, {avg_sentence(b)} per sentence)\n{b}\n--- ON ({words(n)} words, {avg_sentence(n)} per sentence)\n{n}")
print(f"\nTOTAL words off {tb}, on {ta}")
