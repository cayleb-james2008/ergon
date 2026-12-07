#!/usr/bin/env python3
"""First-ask check: messy, typical first requests against a real model.

A company box with Microsoft 365 set up (nobody signed in) gets varied first asks, each in a
fresh thread. For every one this prints the reply, the sign-in button (if any) and the steps shown,
and flags a reply that gives up: asks for details it could look up, or only reports what is missing.

  python3 scripts/first_asks.py target/release/ergon --real-model URL,MODEL,KEYFILE
"""
import argparse, json, os, re, sys, tempfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import loadtest as lt  # noqa: E402

ASKS = [
    "Hey there, could you show me what you can do? First, install Outlook. I'll log in. Then showcase your full control and build me an Ergon native warehouse schedule for next week and add it to the database.",
    "can u check my outlook and tell me whats urgent",
    "pull my calendar for tomorrow, then make a packing list from the orders sheet",
    "Set me up with email. Then put the install schedule into our database",
    "whats on my plate this week? look at my mail and the jobs",
    "i need a weekly delivery schedule in the company db and send a heads up to the crew",
    "start with Microsoft 365 sign in, then show me the warehouse board",
    "make me a quote for the Ridgeway job using whatever you can find",
]
GIVE_UP = re.compile(r"did not provide|didn't provide|if you provide|please provide|can't .* without|cannot .* without|isn't signed in yet, so i can't", re.I)

ap = argparse.ArgumentParser()
ap.add_argument("binary")
ap.add_argument("--real-model", required=True, help="URL,MODEL,KEYFILE")
ap.add_argument("--only", type=int, default=0, help="run just ask N (1-based)")
args = ap.parse_args()
url, model, keyfile = args.real_model.split(",")
tmp = tempfile.mkdtemp(prefix="first-asks-")
box = lt.Box(args.binary, os.path.join(tmp, "data"), 0, os.path.join(tmp, "box.log"))
box.env.update(ERGON_MODEL_BASE_URL=url, ERGON_MODEL_ID=model, ERGON_MODEL_API_KEY=open(os.path.expanduser(keyfile)).read().strip(),
               ERGON_DISABLE_HOST_APP_SCAN="1", ERGON_UPDATE_MODE="off")
box.start()
c = lt.Client(box, lt.Stats("first-asks"))
st, js = c.req("POST", "/api/auth/setup", {"username": "pat", "password": lt.PASSWORD, "display_name": "Pat Lee", "email": "pat@example.test", "setup_code": lt.SETUP_CODE})
assert st in (200, 201), (st, js)
st, js = c.req("POST", "/api/plugins/oauth/apps", {"provider": "microsoft", "client_id": "stand-in-app"})
assert st == 200, (st, js)
for path, text in {"orders.csv": "job,item,qty,due\nRidgeway,oak desk,4,2026-12-14\nHarbor,chair,12,2026-12-15\n", "jobs.md": "# Jobs\n- Ridgeway: install Dec 14\n- Harbor: install Dec 15\n"}.items():
    c.req("POST", "/api/files/upload", {"path": path, "content": text})

bad = 0
try:
    for i, ask in enumerate(ASKS, 1):
        if args.only and i != args.only:
            continue
        st, js = c.req("POST", "/api/chat", {"thread_id": "main", "message": ask}, timeout=240)
        msgs = js.get("messages", []) if isinstance(js, dict) else []
        at = max((k for k, m in enumerate(msgs) if m.get("role") == "user" and m.get("content") == ask), default=-1)
        turn = msgs[at + 1:]
        reply = "\n".join(str(m.get("content", "")) for m in turn if m.get("role") == "assistant")
        cards = [x.get("kind") for m in turn for x in (m.get("ui_cards") or m.get("cards") or [])]
        steps = [t.get("text") for m in turn for t in (m.get("thoughts") or [])]
        signin = "SetupWizardCard" in cards
        gave_up = bool(GIVE_UP.search(reply)) or not reply.strip()
        want_button = bool(re.search(r"outlook|mail|calendar|microsoft", ask, re.I))
        bad += gave_up or signin != want_button
        print(f"\n=== {i}. {ask}\n[{st}] sign-in button: {signin} | cards: {cards} | steps: {len(steps)}\n{reply[:900]}\n-> {'GAVE UP' if gave_up else 'ok'}")
finally:
    box.stop()
print(f"\n{bad} of {len(ASKS) if not args.only else 1} first asks need work")
sys.exit(1 if bad else 0)
