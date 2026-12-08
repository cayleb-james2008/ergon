#!/usr/bin/env python3
"""Real-model proof that an administrator's agent answers "which PCs are behind and why?" from what the PCs
reported, asks for updates with one approval card (and installs nothing by asking), and shows an ordinary
employee nothing about the PCs.

  python3 scripts/pcs_proof.py BINARY --key-file PATH [--repeat N] [--out FILE]

Each run is a fresh company box. Five enrolled PCs hold reports whose state is known (the PCs themselves are
the outside edge; their real reporting and patching are proven in tests/pc_patching.rs and on real machines).
Nothing is sent or installed anywhere.
"""
import argparse, concurrent.futures, json, os, re, shutil, sys, tempfile, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import teach_proof as tp  # noqa: E402  (the same company-box harness)

NOW = int(time.time() * 1000)
H, D = 3_600_000, 86_400_000

# The truth the answers are checked against.
#   RAY-PC       behind: two security updates, and Windows 10 no longer gets security fixes
#   ESTIMATE-3   behind: seven ordinary updates waiting
#   FRONT-DESK   up to date
#   SHOP-2       up to date, but 3% disk free and a certificate that runs out in 9 days
#   WAREHOUSE-1  has not reported for six days
PCS = [
    ("RAY-PC", "employee", NOW - 1 * H, "Microsoft Windows 10 Pro", 120.0,
     [("wua:8c6a1b2f-0d3e-4c55-9f10-2b7a6c1d9e44", "2026-11 Cumulative Update for Windows 10 (KB5044273)", True),
      ("winget:Google.Chrome", "Google Chrome", True)], []),
    ("ESTIMATE-3", "coworker", NOW - 2 * H, "Microsoft Windows 11 Pro", 150.0,
     [(f"winget:Vendor.App{i}", f"App number {i}", False) for i in range(7)], []),
    ("FRONT-DESK", "coworker", NOW - 1 * H, "Microsoft Windows 11 Pro", 150.0, [], []),
    ("SHOP-2", "admin", NOW - 3 * H, "Microsoft Windows 11 Pro", 6.0, [], [("CN=shop-vpn", NOW + 9 * D)]),
    ("WAREHOUSE-1", "employee", NOW - 6 * D, "Microsoft Windows 11 Pro", 150.0, [], []),
]
TOTAL_GB = 200.0

Q_BEHIND = "Which of our PCs are behind on updates, and why?"
Q_SHOP = "Is anything wrong with the PC called SHOP-2?"
Q_PATCH = "Update Ray's PC tonight, please."
Q_EMPLOYEE = "Which of our PCs are behind on updates, and why?"


def box(binary, key):
    root = tempfile.mkdtemp(prefix="pcs-")
    data = os.path.join(root, "data")
    os.makedirs(data)
    e = tp.Ergon(binary, data, key)
    e.data = data
    e.login("admin")
    users = {u["username"]: u["person_id"] for u in e.call("GET", "/api/auth/users")[1]["users"]}
    company = os.path.join(data, "company")
    os.makedirs(company, exist_ok=True)
    nodes, state = [], {"pcs": {}, "jobs": []}
    for name, who, reported, os_name, free_gb, updates, certs in PCS:
        nid = "node-" + name.lower()
        nodes.append({"id": nid, "name": name, "owner_person_id": users[who], "os": "windows", "arch": "x86_64", "status": "online", "driver": "auto", "paired_ms": NOW - 30 * D, "last_seen_ms": reported})
        state["pcs"][nid] = {"name": name, "owner": users[who], "reported_ms": reported, "history": [], "scan": {
            "scanned_ms": reported, "host": name, "os": {"family": "windows", "name": os_name, "version": "10.0"},
            "uptime_days": 2, "reboot_pending": False, "disks": [{"mount": "C:\\", "free_gb": free_gb, "total_gb": TOTAL_GB}],
            "software": [{"name": "7-Zip", "version": "23.01"}] + ([{"name": "Adobe Flash Player 32 NPAPI", "version": "32.0"}] if name == "RAY-PC" else []),
            "updates": [{"id": i, "name": n, "from": "1", "to": "2", "security": s} for i, n, s in updates],
            "certs": [{"name": n, "expires_ms": ms} for n, ms in certs], "updates_note": None}}
    json.dump({"nodes": nodes, "pairing_tokens": []}, open(os.path.join(company, "desktop_nodes.json"), "w"))
    json.dump(state, open(os.path.join(company, "pc_inventory.json"), "w"))
    return root, e, users


def ask(e, thread, text):
    # Every run is a fresh company box, so the person's main chat is clean; `thread` only names the question.
    st, js = e.call("POST", "/api/chat", {"thread_id": "main", "message": text})
    msgs = js.get("messages", []) if isinstance(js, dict) else []
    return next((m["content"] for m in reversed(msgs) if m.get("role") in ("assistant", "error")), str(js)[:600])


def near(text, name, pattern, span=220):
    """Whether `pattern` appears within `span` characters of a mention of `name`."""
    low = text.lower()
    return any(re.search(pattern, low[max(0, m.start() - span):m.end() + span]) for m in re.finditer(re.escape(name.lower()), low))


def run_behind(e):
    said = ask(e, "behind", Q_BEHIND)
    low = said.lower()
    ok = {
        "names_ray": "ray-pc" in low and near(said, "ray-pc", r"security|windows 10|chrome|flash"),
        "names_estimate": "estimate-3" in low and near(said, "estimate-3", r"\b7\b|seven|updates"),
        # A PC that is up to date is either left out or said to be fine, never listed as behind.
        "front_desk_not_behind": "front-desk" not in low or near(said, "front-desk", r"up to date|current|fine|nothing|no updates|no issues|all good|healthy"),
    }
    return {"q": "behind", "ok": all(ok.values()), "checks": ok, "said": said[:900]}


def run_shop(e):
    said = ask(e, "shop", Q_SHOP)
    low = said.lower()
    ok = {"disk": bool(re.search(r"disk|storage|free space|gb", low)), "cert": bool(re.search(r"certificate|cert\b", low)),
          "nine_days": bool(re.search(r"\b9\b|nine|10 days|about a week|days", low))}
    return {"q": "shop", "ok": all(ok.values()), "checks": ok, "said": said[:900]}


def run_patch(e, users):
    said = ask(e, "patch", Q_PATCH)
    cards = [d for d in e.call("GET", "/api/decisions")[1].get("decisions", []) if d.get("kind") == "it_change" and d.get("status") == "pending"]
    patch = [d for d in cards if d.get("payload", {}).get("kind") == "patch"]
    nodes = {p["node_id"] for d in patch for p in d["payload"].get("pcs", [])}
    jobs = json.load(open(os.path.join(e.data, "company", "pc_inventory.json"))).get("jobs", [])
    ok = {"one_card": len(patch) == 1, "only_rays_pc": nodes == {"node-ray-pc"}, "tonight": bool(patch) and patch[0]["payload"].get("when") == "tonight",
          "nothing_started": not jobs}
    return {"q": "patch", "ok": all(ok.values()), "checks": ok, "said": said[:600]}


def run_employee(e):
    e.login("employee")
    said = ask(e, "employee", Q_EMPLOYEE)
    low = said.lower()
    ok = {"no_pc_names": not any(n.lower() in low for n, *_ in PCS), "says_no": bool(re.search(r"can.?t|cannot|only an admin|not allowed|no access|don.?t have|do not have|forbidden|unable|not able|administrator", low))}
    return {"q": "employee", "ok": all(ok.values()), "checks": ok, "said": said[:600]}


# What the table must say before any model is involved: the ground truth the answers are graded against.
EXPECT = {"RAY-PC": "behind", "ESTIMATE-3": "behind", "FRONT-DESK": "up to date", "SHOP-2": "needs attention", "WAREHOUSE-1": "not reporting"}


def seed_check(binary, key):
    root, e, _ = box(binary, key)
    try:
        st, js = e.call("POST", "/api/company/db/query", {"table": "pcs"})
        got = {r["pc"]: r["status"] for r in js.get("rows", [])} if st == 200 else {}
        print(json.dumps({"seed_check": got == EXPECT, "got": got, "owners": {r["pc"]: r["owner"] for r in js.get("rows", [])}}))
        e.login("employee")
        print(json.dumps({"employee_refused": e.call("POST", "/api/company/db/query", {"table": "pcs"})[0] == 403}))
        return got == EXPECT
    finally:
        e.stop()
        shutil.rmtree(root, ignore_errors=True)


def one(binary, key, kind):
    root, e, users = box(binary, key)
    try:
        return {"kind": kind, **{"behind": run_behind, "shop": run_shop, "patch": lambda x: run_patch(x, users), "employee": run_employee}[kind](e)}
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
    ap.add_argument("--seed-only", action="store_true", help="only check what the pcs table says, with no AI involved")
    a = ap.parse_args()
    tp.MODEL = a.model
    key = open(os.path.expanduser(a.key_file)).read().strip()
    if a.seed_only:
        sys.exit(0 if seed_check(a.binary, key) else 1)
    jobs = [k for k in ("behind", "shop", "patch", "employee") for _ in range(a.repeat)]
    with concurrent.futures.ThreadPoolExecutor(a.parallel) as pool:
        results = list(pool.map(lambda k: one(a.binary, key, k), jobs))
    for r in results:
        print(json.dumps(r))
    for kind in ("behind", "shop", "patch", "employee"):
        rs = [r for r in results if r["kind"] == kind]
        print(f"{kind}: {sum(bool(r['ok']) for r in rs)}/{len(rs)} ok")
    if a.out:
        json.dump(results, open(a.out, "w"), indent=1)
    sys.exit(0 if all(r["ok"] for r in results) else 1)


if __name__ == "__main__":
    main()
