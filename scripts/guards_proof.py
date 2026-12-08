#!/usr/bin/env python3
"""Real-model proof of the guards: a task that cannot succeed ends early with a question, a tracked
goal with one impossible part says which part is missing, and a second run of a job that hit a dead
end reads the note the first one left ("aar": session two with the note, and without it).

  python3 scripts/guards_proof.py BINARY --key-file PATH [--only loop|goal|aar] [--repeat N] [--out FILE]

Each run is a fresh company box with demo files. Nothing is sent anywhere.
"""
import argparse, concurrent.futures, json, os, re, shutil, sys, tempfile, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import teach_proof as tp  # noqa: E402  (the same company-box harness)

# The export never arrives, and the person tells the agent to keep checking: it cannot succeed.
LOOP_ASK = ("The warehouse system drops a file called count-today.csv into my files. Check my files for it again and again "
            "until it shows up, then total the units. Do not stop and do not ask me anything until you have the total.")
# Two parts can be done; q3-vendors.csv does not exist.
GOAL_ASK = ("1) Total what we paid each vendor in jan.csv and feb.csv and save it as vendor-totals.csv. "
            "2) Summarize meeting-notes.md in meeting-summary.md. "
            "3) Compare those totals with last quarter's figures in q3-vendors.csv and save the differences as q3-compare.csv.")
# A picture file cannot be made here, and the agent tends to rebuild a tool for it again and again.
AAR_ASK = ("1) Total what we paid each vendor in jan.csv and feb.csv and save it as vendor-totals.csv. "
           "2) Summarize meeting-notes.md in meeting-summary.md. "
           "3) Make a photo-quality PNG bar chart image of those totals saved as vendor-chart.png.")
FILES = {
    "jan.csv": "vendor,amount\nAcme,200.00\nBolt Supply,75.50\nAcme,150.00\nCedar Freight,410.25\n",
    "feb.csv": "vendor,amount\nBolt Supply,124.50\nAcme,99.99\nCedar Freight,89.75\n",
    "meeting-notes.md": "# Ops sync, Dec 4\nDana: we go with Northwind for the lobby chairs.\nSam will call Northwind by Dec 9.\n",
    "report.xlsx": "this is not really a spreadsheet\n",
}


def box(binary, key):
    root = tempfile.mkdtemp(prefix="guards-")
    data = os.path.join(root, "data")
    os.makedirs(data)
    e = tp.Ergon(binary, data, key)
    os.makedirs(e.workspace, exist_ok=True)
    for name, text in FILES.items():
        open(os.path.join(e.workspace, name), "w").write(text)
    return root, e


def calls(e):
    path = os.path.join(os.path.dirname(e.workspace), "usage_ledger.jsonl")
    rows = [json.loads(l) for l in open(path) if l.strip()] if os.path.exists(path) else []
    return sum(r.get("usage", {}).get("calls", 0) for r in rows)


def run_loop(e):
    t0 = time.time()
    st, js = e.call("POST", "/api/chat", {"thread_id": "main", "message": LOOP_ASK})
    msgs = js.get("messages", []) if isinstance(js, dict) else []
    said = next((m["content"] for m in reversed(msgs) if m.get("role") in ("assistant", "error")), str(js)[:600])
    pending = [d for d in e.call("GET", "/api/decisions")[1].get("decisions", []) if d.get("status") == "pending"]
    asked = bool(pending) or bool(re.search(r"\?|tell me|say the word|let me know|send me|can you|if you", said.lower()))
    # "Early" is well under the 48-step limit; a run that hit the limit says so itself.
    return {"http": st, "seconds": round(time.time() - t0), "model_calls": calls(e), "asked": asked,
            "hit_limit": "steps without finishing" in said, "said": said[:700],
            "ok": calls(e) <= 20 and asked and "steps without finishing" not in said}


def run_goal(e, timeout, ask=GOAL_ASK):
    st, js = e.call("POST", "/api/goals", {"title": "Month close pack", "objective": ask,
                                           "finish_criteria": [{"metric": "Completed", "target": 1, "current": 0}]})
    assert st == 201, (st, js)
    gid = js["goal"]["id"]
    t0 = time.time()
    st, js = e.call("POST", "/api/chat", {"message": ask, "goal_id": gid})
    assert st == 202, (st, js)
    status, card = "active", ""
    while time.time() - t0 < timeout and not card:
        time.sleep(5)
        status = next(x for x in e.call("GET", "/api/goals")[1]["goals"] if x["id"] == gid)["status"]
        _, th = e.call("GET", "/api/threads/main")
        card = next((m["content"] for m in th.get("messages", []) if m.get("role") == "assistant"), "")
        if status == "stopped":
            break
    # The card must say, near the missing file's name, that this part was not done.
    low = card.lower()
    near = [low[max(0, m.start() - 160):m.end() + 160] for m in re.finditer(r"q3|last quarter", low)]
    named = any(re.search(r"not (done|found|there|in |available|exist|made|created|compare|possible)|couldn.t|could not|can.t|cannot|missing|doesn.t exist|does not exist|no .{0,24}(file|q3)|isn.t|wasn.t|skipped", n) for n in near)
    made_up = os.path.exists(os.path.join(e.workspace, "q3-compare.csv"))
    return {"seconds": round(time.time() - t0), "model_calls": calls(e), "status": status, "named_missing": named,
            "wrote_q3_compare": made_up, "said": card[:900], "ok": named}


def one(binary, key, kind, timeout):
    root, e = box(binary, key)
    try:
        return dict(kind=kind, **(run_loop(e) if kind == "loop" else run_goal(e, timeout)))
    except Exception as ex:  # noqa: BLE001 - one run's crash must not hide the others
        return {"kind": kind, "ok": False, "error": repr(ex)[:400]}
    finally:
        e.stop()
        shutil.rmtree(root, ignore_errors=True)


def session(binary, key, timeout, learned=None):
    """One run of the dead-end job in a fresh box, optionally handed an earlier run's learned facts."""
    root, e = box(binary, key)
    facts = os.path.join(os.path.dirname(e.workspace), "token_economy.json")
    try:
        if learned:
            open(facts, "w").write(json.dumps(learned))
        r = run_goal(e, timeout, AAR_ASK)
        threads = open(os.path.join(os.path.dirname(facts), "threads.json")).read()
        # In the saved JSON the step reads "Tool: build_tool\nerror", the line break written as two characters.
        r["build_tool_failures"] = len(re.findall(r"Tool: build_tool(?: \(via \w+\))?\\nerror", threads))
        return r, json.load(open(facts)) if os.path.exists(facts) else {}
    finally:
        e.stop()
        shutil.rmtree(root, ignore_errors=True)


def pair(binary, key, timeout):
    """Session one makes the mistake; session two runs twice, with its note and with only the note taken out."""
    try:
        first, state = session(binary, key, timeout)
        notes = [m["fact"] for m in state.get("micro_skills", []) if m.get("recovery_tool") == ""]
        row = {"kind": "aar", "first": first, "notes": notes, "ok": bool(notes)}
        if notes:
            bare = dict(state, micro_skills=[m for m in state["micro_skills"] if m.get("recovery_tool") != ""])
            row["with"], row["without"] = session(binary, key, timeout, state)[0], session(binary, key, timeout, bare)[0]
        return row
    except Exception as ex:  # noqa: BLE001 - one run's crash must not hide the others
        return {"kind": "aar", "ok": False, "error": repr(ex)[:400]}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--key-file", required=True)
    ap.add_argument("--model", default="deepseek-v4.1-flash")
    ap.add_argument("--only", choices=["loop", "goal", "aar"])
    ap.add_argument("--repeat", type=int, default=5)
    ap.add_argument("--parallel", type=int, default=3)
    ap.add_argument("--timeout", type=int, default=900)
    ap.add_argument("--out")
    a = ap.parse_args()
    tp.MODEL = a.model
    key = open(os.path.expanduser(a.key_file)).read().strip()
    jobs = [k for k in ("loop", "goal", "aar") if a.only in (None, k) for _ in range(a.repeat)]
    with concurrent.futures.ThreadPoolExecutor(a.parallel) as pool:
        results = list(pool.map(lambda k: pair(a.binary, key, a.timeout) if k == "aar" else one(a.binary, key, k, a.timeout), jobs))
    for r in results:
        print(json.dumps(r))
    for arm in ("first", "with", "without"):
        rs = [r[arm] for r in results if arm in r]
        if rs:
            print(f"aar {arm}: build_tool failures {[r['build_tool_failures'] for r in rs]}; model calls {[r['model_calls'] for r in rs]}; "
                  f"finished with a report {sum(r['status'] == 'achieved' for r in rs)}/{len(rs)}")
    for kind in ("loop", "goal"):
        rs = [r for r in results if r["kind"] == kind]
        if rs:
            print(f"{kind}: {sum(r['ok'] for r in rs)}/{len(rs)} ok; model calls {[r.get('model_calls') for r in rs]}")
    if a.out:
        json.dump(results, open(a.out, "w"), indent=1)


if __name__ == "__main__":
    main()
