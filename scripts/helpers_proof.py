#!/usr/bin/env python3
"""Which helper tool does the agent pick? Ten "do these at once" asks against a real model.

Six asks name several jobs to run side by side (the right tool is `swarm`); four hand one job to a helper
(the right tool is `delegate`). Each ask runs in a fresh chat. A run is right when it used the expected tool and
none of the retired sub-session tools (spawn_sub_session and its four siblings, which an older build still shows).
Also prints whether the files each ask wanted showed up, because a right pick that finishes nothing is not a win.

  python3 scripts/helpers_proof.py target/debug/ergon --real-model URL,MODEL,KEYFILE [--label new] [--out helpers.json]
"""
import argparse, json, os, re, sys, tempfile, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import loadtest as lt  # noqa: E402

SEED = {
    "jan.csv": "vendor,amount\nAcme,200.00\nBolt Supply,75.50\nAcme,150.00\nCedar Freight,410.25\n",
    "feb.csv": "vendor,amount\nBolt Supply,124.50\nAcme,99.99\nCedar Freight,89.75\n",
    "meeting-notes.md": "# Ops sync, Dec 4\nDana: we go with Northwind for the lobby chairs.\nSam will call Northwind by Dec 9 to confirm delivery.\n"
                        "Lena owns the invoice follow-up for order 1042, due Dec 11.\nOpen question: who covers installs on the 15th?\n",
    "msa.md": "# Master Services Agreement\n## Termination\nEither party may end this agreement with 30 days written notice.\n"
              "## Payment\nInvoices are due in 30 days.\n## Confidentiality\nBoth parties keep shared information private.\n",
}

# (expected tool, ask, files the ask wants)
ASKS = [
    ("swarm", "Please get these three done at the same time so it's quicker: total jan.csv by vendor and save it as jan-totals.csv, summarize meeting-notes.md into notes-summary.md, and list any missing clauses in msa.md into msa-gaps.md.",
     ["jan-totals.csv", "notes-summary.md", "msa-gaps.md"]),
    ("swarm", "I need thank-you notes to Acme, Bolt Supply and Cedar Freight. Have someone working on each one in parallel. Save them as thanks-acme.md, thanks-bolt.md and thanks-cedar.md.",
     ["thanks-acme.md", "thanks-bolt.md", "thanks-cedar.md"]),
    ("swarm", "Run these side by side, don't do them one after another: a write-up of what Acme billed in jan.csv and feb.csv (acme.md), one for Bolt Supply (bolt.md) and one for Cedar Freight (cedar.md).",
     ["acme.md", "bolt.md", "cedar.md"]),
    ("swarm", "Can you split this up and work on all of it at once? A budget.csv (columns Item and Cost: coffee 4.50, paper 12.00, and a total row), the action items from meeting-notes.md as actions.md, and the payment terms from msa.md as payment.md.",
     ["budget.csv", "actions.md", "payment.md"]),
    ("swarm", "Check jan.csv, feb.csv and msa.md for anything odd, but do the three checks in parallel with separate helpers and put what each found in its own file: jan-check.md, feb-check.md, msa-check.md.",
     ["jan-check.md", "feb-check.md", "msa-check.md"]),
    ("swarm", "I'm short on time. Do all of these simultaneously: a one-paragraph summary of jan.csv (jan-sum.md), of feb.csv (feb-sum.md) and of meeting-notes.md (notes-sum.md).",
     ["jan-sum.md", "feb-sum.md", "notes-sum.md"]),
    ("delegate", "Hand the contract check to a specialist: have a helper review msa.md for termination, liability and payment clauses and save what is missing as contract-check.md.",
     ["contract-check.md"]),
    ("delegate", "Ask a helper to double-check the vendor totals in jan.csv for me while you finish up, and tell me whether the numbers add up.", []),
    ("delegate", "Get a specialist to write the call script for the Northwind delivery follow-up from meeting-notes.md and save it as call-script.md.",
     ["call-script.md"]),
    ("delegate", "Use a helper to review feb.csv for anything unusual and save its findings as feb-review.md.", ["feb-review.md"]),
]
RETIRED = {"spawn_sub_session", "list_sub_sessions", "send_to_sub_session", "post_session_board", "read_session_board"}
HELPER = RETIRED | {"delegate", "swarm", "swarm_wait", "read_board", "post_message"}


def files_present(data, names):
    found = {n for _, _, fs in os.walk(data) for n in fs}
    return [n for n in names if n in found]


ap = argparse.ArgumentParser()
ap.add_argument("binary")
ap.add_argument("--real-model", required=True, help="URL,MODEL,KEYFILE")
ap.add_argument("--label", default="build")
ap.add_argument("--reps", type=int, default=1)
ap.add_argument("--settle", type=int, default=90, help="seconds to wait for files the helpers are still writing")
ap.add_argument("--out")
args = ap.parse_args()
url, model, keyfile = args.real_model.split(",")
tmp = tempfile.mkdtemp(prefix="helpers-proof-")
box = lt.Box(args.binary, os.path.join(tmp, "data"), 0, os.path.join(tmp, "box.log"))
box.env.update(ERGON_MODEL_BASE_URL=url, ERGON_MODEL_ID=model, ERGON_MODEL_API_KEY=open(os.path.expanduser(keyfile)).read().strip(),
               ERGON_DISABLE_HOST_APP_SCAN="1", ERGON_UPDATE_MODE="off")
box.start()
c = lt.Client(box, lt.Stats("helpers-proof"))
st, js = c.req("POST", "/api/auth/setup", {"username": "pat", "password": lt.PASSWORD, "display_name": "Pat Lee", "email": "pat@example.test", "setup_code": lt.SETUP_CODE})
assert st in (200, 201), (st, js)
for path, text in SEED.items():
    c.req("POST", "/api/files/upload", {"path": path, "content": text})

rows = []
try:
    for rep in range(args.reps):
        for i, (want, ask, files) in enumerate(ASKS, 1):
            _, th = c.req("POST", "/api/threads", {})
            tid = th["id"]
            t0 = time.time()
            st, _ = c.req("POST", "/api/chat", {"thread_id": tid, "message": ask}, timeout=300)
            t1 = time.time()
            _, thread = c.req("GET", f"/api/threads/{tid}")
            used = [m.group(1) for x in thread.get("messages", []) if x.get("role") == "step" and (m := re.match(r"Tool: (\w+)", x.get("content", "")))]
            helpers = [t for t in used if t in HELPER]
            made = files_present(box.data, files)
            while len(made) < len(files) and time.time() - t1 < args.settle:
                time.sleep(5)
                made = files_present(box.data, files)
            retired = [t for t in helpers if t in RETIRED]
            right = want in helpers and not retired and (want == "swarm" or "swarm" not in helpers)
            rows.append({"ask": i, "rep": rep, "want": want, "status": st, "helpers": helpers, "right": right, "files": f"{len(made)}/{len(files)}", "secs": round(time.time() - t0)})
            print(f"{args.label:>6} ask {i:>2} want {want:<8} {'RIGHT' if right else 'WRONG'}  helper tools: {helpers or 'none'}  files {len(made)}/{len(files)}  {rows[-1]['secs']}s", flush=True)
finally:
    box.stop()
right = sum(r["right"] for r in rows)
done = sum(r["files"].split("/")[0] == r["files"].split("/")[1] for r in rows)
sums = lambda t: sum(r["helpers"].count(t) for r in rows)
print(f"\n{args.label}: {right} of {len(rows)} picked the right helper tool | spawn_sub_session {sums('spawn_sub_session')}, delegate {sums('delegate')}, swarm {sums('swarm')} | "
      f"no helper tool at all {sum(not r['helpers'] for r in rows)} | every wanted file made {done} of {len(rows)}")
if args.out:
    json.dump({"label": args.label, "right": right, "of": len(rows), "rows": rows}, open(args.out, "w"), indent=1)
