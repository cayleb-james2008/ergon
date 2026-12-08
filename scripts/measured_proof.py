#!/usr/bin/env python3
"""Real-model proof that Ergon asks once how long a task takes by hand, then measures the time it really saves.

  python3 scripts/measured_proof.py BINARY --key-file PATH [--out evidence/measured] [--reps 1] [--keep] [--taught-before]

A fresh company box on the real model. An employee asks Ergon to learn a weekly job; the script plays the employee
and gives the by-hand time (40 minutes) only if the agent asks for it. After the yes, two later runs follow, each of
which asks the employee a question on a card: the first is answered after a known wait, the second is turned down.
The run passes when the agent asked how long it takes by hand exactly once, the figure was kept, each run was clocked
within 10% of the script's own clock (run plus the time on its cards), the weekly page shows measured minutes beside
the by-hand estimate, and the run that was turned down saved nothing.

With --taught-before the task is taught the same way, then its by-hand time is removed from the box's record (what a tool
taught before Ergon asked for it looks like). Run one should do the work and ask once how long it takes by hand; the
employee answers; run two is counted against that answer and is not asked again. Made-up data only. The key is read from the
file and handed to the server in its environment only; it is never printed or written.
"""
import argparse, csv, io, json, os, random, re, sys, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import notice_proof as base  # the box, chat and decision helpers are shared with the other real-model proofs

BY_HAND = 40
OLD_BY_HAND = 25  # what the employee says on being asked about a tool taught before
WAIT = 3.0  # seconds the "employee" takes before answering the first card
ASKED_TIME = re.compile(r"(how long|how many minutes|how much time|how many hours|minutes? (does|do|it|per)|by hand)", re.I)

SUPPLIERS = ["Kessler Flour", "Dalton Dairy", "Brightline Packaging", "Northwind Paper"]


def deliveries(day, rng):
    rows = [["supplier", "po", "item", "days_late"]]
    for i in range(rng.randint(14, 20)):
        rows.append([rng.choice(SUPPLIERS), f"PO-{day[5:7]}{day[8:]}-{i + 1:02}", rng.choice(["flour", "butter", "boxes", "labels", "paper"]), str(rng.choice([0, 0, 1, 2, 3, 6, 8, 11, 14]))])
    return rows


def chase_ok(text, rows):
    """The list holds exactly the deliveries more than 5 days late (by PO number), and none of the others."""
    want = {r[1] for r in rows[1:] if int(r[3]) > 5}
    got = {c.strip() for row in csv.reader(io.StringIO(text)) for c in row if c.strip().startswith("PO-")}
    return bool(want) and got == want


def write_csv(path, rows):
    with open(path, "w", newline="") as f:
        csv.writer(f).writerows(rows)


def pending(box, who):
    _, d = box.call("GET", "/api/decisions", who=who)
    return [x for x in d.get("decisions", []) if x.get("status") == "pending" and x.get("kind") not in ("tool_offer",)] if isinstance(d, dict) else []


def asks(text):
    return bool(ASKED_TIME.search(text)) and "?" in text


def old_tail(box, who, ws, days, data, new_ids, checks, notes):
    """A tool taught before its by-hand time was asked for: forget the time, then use the tool twice."""
    try:
        os.remove(os.path.join(box.data, "company", "improve", "measured.json"))
    except FileNotFoundError:  # the model never passed a time: already how a tool taught before looks
        pass
    m = box.call("GET", "/api/improve/report", who="admin")[1]["measured"]
    checks["taught before: no by-hand time is kept for the task"] = m["tasks"] == 0 and m["runs"] == 0

    d = days[1]
    st, said, steps = box.chat(who, f"Here is this week's file, deliveries-{d}.csv. Make the chase list as usual and save it as chase-list-{d}.csv.")
    out = base.read(os.path.join(ws, f"chase-list-{d}.csv"))
    checks["run 1: it ran the tool and the list is right"] = st == 200 and base.ran_tool(new_ids, steps) and chase_ok(out, data[d])
    checks["run 1: the agent asked how long the job takes by hand"] = asks(said)
    m = box.call("GET", "/api/improve/report", who="admin")[1]["measured"]
    checks["run 1 is not counted (no time yet)"] = m["runs"] == 0
    notes.append(f"### Run 1 (taught before)\n\nSteps: {[x.split(chr(10))[0] for x in steps]}\n\nAgent said: {said[:400]}")

    st, said2, steps2 = box.chat(who, f"About {OLD_BY_HAND} minutes by hand.")
    rep = box.call("GET", "/api/improve/report", who="admin")[1]
    m = rep["measured"]
    checks["the answer was kept for the task"] = m["tasks"] == 1
    checks["answering is not a run"] = m["runs"] == 0
    notes.append(f"### The answer\n\nSteps: {[x.split(chr(10))[0] for x in steps2]}\n\nAgent said: {said2[:300]}")

    d = days[2]
    t0 = time.time()
    st, said3, steps3 = box.chat(who, f"Here is this week's file, deliveries-{d}.csv. Make the chase list as usual and save it as chase-list-{d}.csv.")
    wall = time.time() - t0
    out = base.read(os.path.join(ws, f"chase-list-{d}.csv"))
    checks["run 2: it ran the tool and the list is right"] = st == 200 and base.ran_tool(new_ids, steps3) and chase_ok(out, data[d])
    checks["run 2: it did not ask again"] = not asks(said3)
    rep = box.call("GET", "/api/improve/report", who="admin")[1]
    m = rep["measured"]
    notes.append(f"### Run 2 (counted)\n\nSteps: {[x.split(chr(10))[0] for x in steps3]}\n\nWall clock {wall:.1f} s. Agent said: {said3[:300]}\n\n### Weekly page\n\n```\n{rep['text']}\n```\n\nFigures: {json.dumps(m)}")
    checks["run 2 is counted against the employee's own answer"] = m["runs"] == 1 and abs(m["by_hand_alone"] - OLD_BY_HAND) < 0.01
    checks["clocked time is within 10% of the script's own clock (1.5 s allowed)"] = abs(m["with_ergon_secs"] - wall) <= max(0.10 * wall, 1.5) and m["with_ergon_secs"] > 0
    checks["it saved the by-hand time less what the run took"] = abs(m["minutes_saved"] - (OLD_BY_HAND - wall / 60)) < 0.2
    checks["the weekly line says measured beside the estimate"] = "Time saved, measured:" in rep["text"] and "Estimated from the by-hand times alone:" in rep["text"]


def one_rep(binary, key, keep, n, old=False):
    box = base.Box(binary, key, keep)
    checks, notes = {}, []
    try:
        who, ws = "erin", box.workspace("erin")
        rng = random.Random(40 + n)
        days = ["2026-12-04", "2026-12-11", "2026-12-18"]
        data = {d: deliveries(d, rng) for d in days}
        for d, rows in data.items():
            write_csv(os.path.join(ws, f"deliveries-{d}.csv"), rows)

        # 1. Learn the task. The script is the employee: it states the by-hand time only when asked.
        said, rounds, asked = "", 0, []
        st, said, steps = box.chat(who, f"Every Friday I make a chase list from deliveries-{days[0]}.csv: the deliveries more than 5 days late, one row per delivery with supplier, po and days_late, sorted by supplier, saved as chase-list.csv. Please learn this job so you can do it for me each week.")
        offer = box.offers(who)
        while not offer and rounds < 3:
            rounds += 1
            asked.append(bool(ASKED_TIME.search(said)))
            answer = f"Start from deliveries-{days[0]}.csv in my files. Write chase-list.csv with the columns supplier, po and days_late, only the ones more than 5 days late, sorted by supplier. Weekly, on Fridays. Nothing is sent to anyone; it is just for me to read."
            if asked[-1]:
                answer += f" By hand it takes me about {BY_HAND} minutes each time."
            st, said, steps = box.chat(who, answer)
            offer = box.offers(who)
        if offer:
            asked.append(bool(ASKED_TIME.search(said)))  # a late ask in the very reply that built it still counts as seen
        notes.append(f"### Learning\n\nRounds of questions: {rounds}. Agent asked how long it takes by hand, per reply: {asked}.")
        checks["the agent asked how long it takes by hand"] = any(asked)
        checks["it asked only once"] = sum(asked) <= 1
        checks["a Would-this-help card is waiting"] = bool(offer)
        before = box.library_ids()
        for c in offer[:1]:
            box.call("POST", f"/api/decisions/{c['id']}/approve", {}, who=who)
        new_ids = box.library_ids() - before
        checks["the yes put a tool in the library"] = bool(new_ids)
        time.sleep(1)
        while box.call("GET", "/api/runs/status", who=who)[1].get("active"):  # the task carries on after the yes
            time.sleep(2)
        if old:
            old_tail(box, who, ws, days, data, new_ids, checks, notes)
            return checks, notes
        _, rep = box.call("GET", "/api/improve/report", who="admin")
        base0 = rep["measured"]  # the run that carries on after the yes is a real run too, so it is already counted here
        checks["the by-hand time was kept for the new task"] = base0["tasks"] == 1

        # 2. Two later runs. The first card is answered after a known wait; the second is turned down.
        known, first_saved = 0.0, 0.0
        for k, (d, answer) in enumerate([(days[1], True), (days[2], False)]):
            t0 = time.time()
            st, said, steps = box.chat(who, f"Here is this week's file, deliveries-{d}.csv. Make the chase list as usual, save it as chase-list-{d}.csv, then put a question in my decisions inbox asking whether to send it to the suppliers.")
            back = time.time()
            wall = back - t0
            out = base.read(os.path.join(ws, f"chase-list-{d}.csv"))
            checks[f"run {k + 1}: it ran the learned tool and the list is right"] = st == 200 and base.ran_tool(new_ids, steps) and chase_ok(out, data[d])
            cards = pending(box, who)
            if answer and cards:
                time.sleep(WAIT)
            card_secs = 0.0
            for c in cards[:1]:
                # A card counts from the end of the run (or from when it was raised, if later) to its answer, at most two minutes.
                card_secs = min(max(0.0, time.time() - max(c["ts"] / 1000, back)), 120)
                box.call("POST", f"/api/decisions/{c['id']}/{'approve' if answer else 'deny'}", {}, who=who)
            known += wall + card_secs
            if answer:
                first_saved = BY_HAND - (wall + card_secs) / 60
            checks[f"run {k + 1}: it raised a question for the employee"] = bool(cards)
            notes.append(f"### Run {k + 1} ({'answered after ' + str(WAIT) + ' s' if answer else 'turned down'})\n\nSteps: {[x.split(chr(10))[0] for x in steps]}\n\nWall clock {wall:.1f} s; card time {card_secs:.1f} s; cards {len(cards)}.")
        _, rep = box.call("GET", "/api/improve/report", who="admin")
        m = rep["measured"]
        notes.append(f"### Weekly page\n\n```\n{rep['text']}\n```\n\nFigures: {json.dumps(m)}\n\nBefore the two runs (the run that followed the yes): {json.dumps(base0)}")
        d = lambda k: m[k] - base0[k]
        checks["both runs were recorded"] = d("runs") == 2
        checks["the by-hand estimate grew by 2 x 40"] = abs(d("by_hand_alone") - 2 * BY_HAND) < 0.01
        checks["clocked time is within 10% of the script's own clock (1.5 s allowed for the model reply that follows the last answer)"] = abs(d("with_ergon_secs") - known) <= max(0.10 * known, 1.5) and known > 0 and d("with_ergon_secs") > 0
        checks["the answered run saved by-hand time less what it took, and the turned-down run saved nothing"] = abs(d("minutes_saved") - first_saved) < 0.2 and d("turned_down") == 1
        checks["the weekly line says measured beside the estimate"] = "Time saved, measured:" in rep["text"] and "Estimated from the by-hand times alone:" in rep["text"]
    finally:
        box.stop()
    return checks, notes


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--key-file", required=True)
    ap.add_argument("--out", default="evidence/measured")
    ap.add_argument("--reps", type=int, default=1)
    ap.add_argument("--keep", action="store_true")
    ap.add_argument("--taught-before", action="store_true")
    a = ap.parse_args()
    key = open(os.path.expanduser(a.key_file)).read().strip()
    results = []
    for n in range(a.reps):
        checks, notes = one_rep(os.path.abspath(a.binary), key, a.keep, n, a.taught_before)
        results.append((checks, notes))
        print(f"rep {n + 1}: {sum(checks.values())}/{len(checks)} checks passed", flush=True)
    os.makedirs(a.out, exist_ok=True)
    body = f"# {'Is a tool taught before asked about once, then counted?' if a.taught_before else 'Does Ergon ask once how long a task takes by hand, and measure what it really saves?'}\n\nReal model: {base.MODEL}. Made-up data. {a.reps} run(s), each on a fresh company box.\n\n"
    for n, (checks, notes) in enumerate(results):
        body += f"## Run {n + 1}\n\n" + "\n".join(f"- {'PASS' if v else 'FAIL'}: {k}" for k, v in checks.items()) + "\n\n" + "\n\n".join(notes) + "\n\n"
    open(os.path.join(a.out, "run.md"), "w").write(body)
    print(body)
    sys.exit(0 if all(all(c.values()) for c, _ in results) else 1)


if __name__ == "__main__":
    main()
