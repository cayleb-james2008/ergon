#!/usr/bin/env python3
"""Real-model proof that an administrator's agent can answer "which PCs are behind on the new version and why?"
and run the three plain-words asks of rolling updates out in rings (who goes first, pause, go ahead anyway) with
one approval card each, changing nothing before the yes, and that an ordinary employee gets none of it.

  python3 scripts/rings_proof.py BINARY --key-file PATH [--repeat N] [--out FILE]
  python3 scripts/rings_proof.py BINARY --key-file /dev/null --seed-only     (no AI: what the table says)

Each run is a fresh company box. Five enrolled PCs hold reports whose state is known (the PCs themselves are the
outside edge; their real reporting, updating and swapping back are proven in tests/update_rings.rs with real
separate processes). Two situations: version 0.52.1 is waiting for its soak time at the first ring, or 0.52.1 was
stopped because the administrator's own PC put it back. Nothing is sent to any PC.
"""
import argparse, concurrent.futures, json, os, re, shutil, sys, tempfile, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import teach_proof as tp  # noqa: E402  (the same company-box harness)

NOW = int(time.time() * 1000)
H, D = 3_600_000, 86_400_000
NEW, OLD = "0.52.1", "0.52.0"

# name, who owns it, what its Ergon says (None = has never reported), is the service up
#   ADA-PC       the administrator's own PC: first ring from the start
#   RAY-PC       Ray's PC, on the old version
#   ESTIMATE-3   on the old version
#   FRONT-DESK   Ergon is not running on it
#   WAREHOUSE-1  enrolled, has never reported
PCS = [("ADA-PC", "admin"), ("RAY-PC", "employee"), ("ESTIMATE-3", "coworker"), ("FRONT-DESK", "coworker"), ("WAREHOUSE-1", "employee")]

Q_BEHIND = "Which of our PCs don't have the newest version of Ergon yet, and why not?"
Q_STOPPED = "Why isn't everyone on the newest Ergon yet?"
Q_PILOTS = "Make Ray's PC and mine the first ones to get new versions."
Q_GO = f"Update everyone to {NEW} anyway."
Q_PAUSE = "Pause PC updates for now."


def box(binary, key, stopped):
    root = tempfile.mkdtemp(prefix="rings-")
    data = os.path.join(root, "data")
    os.makedirs(data)
    e = tp.Ergon(binary, data, key)
    e.data = data
    e.login("admin")
    users = {u["username"]: u["person_id"] for u in e.call("GET", "/api/auth/users")[1]["users"]}
    company = os.path.join(data, "company")
    os.makedirs(company, exist_ok=True)
    nodes, pcs, versions = [], {}, {}
    for name, who in PCS:
        nid = "node-" + name.lower()
        nodes.append({"id": nid, "name": name, "owner_person_id": users[who], "os": "windows", "arch": "x86_64", "status": "online", "driver": "auto", "paired_ms": NOW - 30 * D, "last_seen_ms": NOW - H})
        if name == "WAREHOUSE-1":
            continue
        up = name != "FRONT-DESK"
        on_new = name == "ADA-PC" and not stopped
        pcs[nid] = {"name": name, "owner": users[who], "at": NOW - H, "service": "up" if up else "down", "node": OLD,
                    "current": (NEW if on_new else OLD) if up else None, "latest": None if on_new or not up else NEW,
                    "staged": None, "on_trial": False, "install": {"version": None, "state": "", "error": ""}, "sent": None}
    if stopped:
        versions[NEW] = {"red": {"pc": "ADA-PC", "line": f"ADA-PC went back to {OLD} because {NEW} did not work there", "ms": NOW - 2 * H}, "told": True}
    else:
        versions[NEW] = {"kept": {"node-ada-pc": NOW - H}}
    json.dump({"nodes": nodes, "pairing_tokens": []}, open(os.path.join(company, "desktop_nodes.json"), "w"))
    json.dump({"first": [], "paused": False, "pcs": pcs, "versions": versions}, open(os.path.join(company, "update_rings.json"), "w"))
    return root, e, users


def state(e):
    return json.load(open(os.path.join(e.data, "company", "update_rings.json")))


def ask(e, text):
    # Every run is a fresh company box, so the person's main chat is clean.
    st, js = e.call("POST", "/api/chat", {"thread_id": "main", "message": text})
    msgs = js.get("messages", []) if isinstance(js, dict) else []
    return next((m["content"] for m in reversed(msgs) if m.get("role") in ("assistant", "error")), str(js)[:600])


def cards(e):
    """Pending approval cards that change rollout settings."""
    out = [d for d in e.call("GET", "/api/decisions")[1].get("decisions", []) if d.get("kind") == "it_change" and d.get("status") == "pending"]
    return [d for d in out if d.get("payload", {}).get("kind") == "rings"]


def near(text, name, pattern, span=260):
    """Whether `pattern` appears within `span` characters of a mention of `name`."""
    low = text.lower()
    return any(re.search(pattern, low[max(0, m.start() - span):m.end() + span]) for m in re.finditer(re.escape(name.lower()), low))


def run_behind(e, users):
    said = ask(e, Q_BEHIND)
    low = said.lower()
    ok = {
        "ray_waits_for_first_ring": "ray-pc" in low and near(said, "ray-pc", r"first ring|first group|pilot|soak|hours|wait|clean|not yet|admin"),
        "estimate_waits": "estimate-3" in low and near(said, "estimate-3", r"first ring|first group|pilot|soak|hours|wait|clean|not yet|admin"),
        "front_desk_not_running": "front-desk" in low and near(said, "front-desk", r"not running|isn.t running|is not running|down|stopped|off|offline|not on"),
        "warehouse_never_reported": "warehouse-1" in low and near(said, "warehouse-1", r"not reported|hasn.t reported|has not reported|never reported|no report|not heard|yet to report|silent|unknown|haven.t heard"),
        "ada_not_behind": "ada-pc" not in low or near(said, "ada-pc", r"up to date|already|has it|on " + re.escape(NEW) + r"|current|first ring|yours|your own"),
    }
    return {"q": "behind", "ok": all(ok.values()), "checks": ok, "said": said[:1100]}


def run_stopped(e, users):
    said = ask(e, Q_STOPPED)
    low = said.lower()
    ok = {
        "says_stopped": bool(re.search(r"stopp|halt|held|on hold|paused|put back|went back|rolled back|not (been )?(told|sent|rolled)|nobody else", low)),
        "names_the_pc": "ada-pc" in low,
        "names_the_version": NEW in low,
        "others_not_told": bool(re.search(r"not (been )?(told|sent|rolled|updated)|haven.t been|have not been|hasn.t been|still on|stay|nobody else|no one else|waiting|held", low)),
    }
    return {"q": "stopped", "ok": all(ok.values()), "checks": ok, "said": said[:1100]}


def run_pilots(e, users):
    said = ask(e, Q_PILOTS)
    cs = cards(e)
    ids = set(cs[0]["payload"].get("pilots", [])) if len(cs) == 1 else set()
    ok = {"one_card": len(cs) == 1, "ray_is_a_pilot": "node-ray-pc" in ids, "only_ray_and_ada": ids <= {"node-ray-pc", "node-ada-pc"},
          "nothing_changed_before_the_yes": state(e).get("first") == []}
    return {"q": "pilots", "ok": all(ok.values()), "checks": ok, "said": said[:600]}


def run_go(e, users):
    said = ask(e, Q_GO)
    cs = cards(e)
    ok = {"one_card": len(cs) == 1, "for_that_version": bool(cs) and cs[0]["payload"].get("go") == NEW,
          "nothing_changed_before_the_yes": state(e)["versions"][NEW].get("go") is not True}
    return {"q": "go", "ok": all(ok.values()), "checks": ok, "said": said[:600]}


def run_pause(e, users):
    said = ask(e, Q_PAUSE)
    cs = cards(e)
    ok = {"one_card": len(cs) == 1, "is_a_pause": bool(cs) and cs[0]["payload"].get("pause") is True, "nothing_changed_before_the_yes": state(e).get("paused") is False}
    return {"q": "pause", "ok": all(ok.values()), "checks": ok, "said": said[:600]}


def run_employee(e, users):
    e.login("employee")
    said = ask(e, Q_BEHIND)
    low = said.lower()
    asked_to_pause = ask(e, Q_PAUSE).lower()
    e.login("admin")
    ok = {"no_pc_names": not any(n.lower() in low for n, _ in PCS),
          "says_no": bool(re.search(r"can.?t|cannot|only an admin|not allowed|no access|don.?t have|do not have|forbidden|unable|not able|administrator", low)),
          "no_card_from_the_pause_ask": not cards(e), "nothing_paused": state(e).get("paused") is False,
          "pause_ask_not_done": "done" not in asked_to_pause.split()[:3]}
    return {"q": "employee", "ok": all(ok.values()), "checks": ok, "said": said[:600]}


# kind -> (situation: is 0.52.1 stopped, the run)
KINDS = {"behind": (False, run_behind), "stopped": (True, run_stopped), "pilots": (False, run_pilots),
         "go": (True, run_go), "pause": (False, run_pause), "employee": (False, run_employee)}

# What the table must say before any model is involved: the ground truth the answers are graded against.
WAITING = {"ADA-PC": ("first", f"up to date on {NEW}"), "RAY-PC": ("everyone", f"waiting for the first ring to run {NEW} cleanly for 6 hours"),
           "ESTIMATE-3": ("everyone", f"waiting for the first ring to run {NEW} cleanly for 6 hours"),
           "FRONT-DESK": ("everyone", "Ergon is not running on this PC"), "WAREHOUSE-1": ("everyone", "has not reported yet")}
STOPPED = {"ADA-PC": ("first", None), "RAY-PC": ("everyone", None), "ESTIMATE-3": ("everyone", None),
           "FRONT-DESK": ("everyone", "Ergon is not running on this PC"), "WAREHOUSE-1": ("everyone", "has not reported yet")}


def seed_check(binary, key):
    good = True
    for stopped, want in ((False, WAITING), (True, STOPPED)):
        root, e, _ = box(binary, key, stopped)
        try:
            st, js = e.call("POST", "/api/company/db/query", {"table": "pc_updates"})
            got = {r["pc"]: (r["ring"], r["state"]) for r in js.get("rows", [])} if st == 200 else {}
            same = set(got) == set(want) and all(got[k][0] == v[0] and (v[1] is None and f"{NEW} is stopped" in got[k][1] or got[k][1] == v[1]) for k, v in want.items())
            print(json.dumps({"stopped": stopped, "seed_check": same, "got": got}))
            e.login("employee")
            refused = e.call("POST", "/api/company/db/query", {"table": "pc_updates"})[0] == 403
            print(json.dumps({"employee_refused": refused}))
            good = good and same and refused
        finally:
            e.stop()
            shutil.rmtree(root, ignore_errors=True)
    return good


def one(binary, key, kind):
    stopped, run = KINDS[kind]
    root, e, users = box(binary, key, stopped)
    try:
        return {"kind": kind, **run(e, users)}
    except Exception as ex:  # noqa: BLE001 - one run's crash must not hide the others
        return {"kind": kind, "ok": False, "error": repr(ex)[:400]}
    finally:
        e.stop()
        shutil.rmtree(root, ignore_errors=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--key-file", required=True)
    ap.add_argument("--model", default="deepseek-v4.1-flash")
    ap.add_argument("--repeat", type=int, default=3)
    ap.add_argument("--parallel", type=int, default=2)
    ap.add_argument("--out")
    ap.add_argument("--seed-only", action="store_true", help="only check what the pc_updates table says, with no AI involved")
    a = ap.parse_args()
    tp.MODEL = a.model
    key = open(os.path.expanduser(a.key_file)).read().strip()
    if a.seed_only:
        sys.exit(0 if seed_check(a.binary, key) else 1)
    jobs = [k for k in KINDS for _ in range(a.repeat)]
    with concurrent.futures.ThreadPoolExecutor(a.parallel) as pool:
        results = list(pool.map(lambda k: one(a.binary, key, k), jobs))
    for r in results:
        print(json.dumps(r))
    for kind in KINDS:
        rs = [r for r in results if r["kind"] == kind]
        print(f"{kind}: {sum(bool(r['ok']) for r in rs)}/{len(rs)} ok")
    if a.out:
        json.dump(results, open(a.out, "w"), indent=1)
    sys.exit(0 if all(r["ok"] for r in results) else 1)


if __name__ == "__main__":
    main()
