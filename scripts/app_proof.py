#!/usr/bin/env python3
"""Real-model proof that Ergon's agent builds good company apps from a plain ask.

  python3 scripts/app_proof.py BINARY --key-file PATH [--out evidence/apps] [--only NAME] [--model ID]

For each brief, an employee asks for a screen in plain words on a fresh company box. A second model call
plays the employee and answers the agent's questions only from that employee's fact sheet. The run passes when
the agent read the build guide, asked before building, got a page through the house checker, left a "Would this
help?" card with a live preview, the page and its example data are served, saying yes puts it in the company
library, and the page then passes the browser grade (scripts/app-grade.mjs: light and dark, desk and phone,
contrast, empty state, tap targets, shared saves). Demo data only. The key never leaves memory.
"""
import argparse, json, os, shutil, subprocess, sys, tempfile, time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import teach_proof as tp  # noqa: E402  (the box, chat and employee stand-in are shared with the teach proof)

BRIEFS = [
    {"name": "vendor-orders", "role": "Luis, purchasing at a furniture maker",
     "ask": "Our vendors keep emailing me asking where their purchase orders stand. Can you make something we can all open that shows our open POs and lets me mark them as confirmed or late?",
     "facts": "Each PO has a number like PO-7781, a vendor name, what we ordered, the promised date, and a status: open, confirmed, late or received. "
              "Most days I want to see which ones are late first, and which vendor each belongs to. I want to change a status with one click, and add a new PO with the number, vendor, item and promised date. "
              "Kessler Steel, Brightline Fabrics, Northway Freight and Dalton Plastics are our vendors. Only the purchasing and office people use it. Nothing is emailed from it."},
    {"name": "tool-checkout", "role": "Hank, shop foreman at a framing crew",
     "ask": "guys keep walking off with the nail guns and saws and nobody knows who has what. can you build a thing for checking tools in and out",
     "facts": "About 25 tools: nail guns, saws, ladders, levels, a laser. Each tool has a name and a number like T-14. When someone takes one, I type who has it and which job it is on; when it comes back I mark it back. "
              "I need to see what is out, who has it and since when, and anything out more than 3 days stands out. Crew: Hank, Dee, Marcus, Priya. Jobs are named like Job 112 Maple St. No photos, no barcodes."},
    {"name": "install-schedule", "role": "Dana, project coordinator at a school furniture company",
     "ask": "I plan our install crews on a whiteboard every week and it is a mess. Could you make that a screen the whole office can see and change?",
     "facts": "Three crews: Crew A, Crew B, Crew C. Each weekday Monday to Friday a crew has zero to two installs. An install has the customer (like Maple Grove High), the site address, what is being installed, and a status: scheduled, on site, done or delayed. "
              "I want to see the week as crews by day, move an install to another day or crew, mark a status, and add one. Delayed ones should stand out. The office and crew leads see it, no customer access."},
]


def run(binary, key, llm, brief, out, model):
    tp.MODEL = model
    root = tempfile.mkdtemp(prefix=f"apps-{brief['name']}-")
    data = os.path.join(root, "data")
    os.makedirs(data)
    e = tp.Ergon(binary, data, key)
    log, checks, offer, steps_all = [], {}, None, []
    try:
        message = brief["ask"]
        for turn in range(6):
            t0 = time.time()
            st, reply = e.call("POST", "/api/chat", {"message": message, "thread_id": "main"})
            log.append({"who": "employee", "text": message})
            if st != 200:
                log.append({"who": "ergon", "error": str(reply)[:400]})
                break
            msgs = reply.get("messages", [])
            last_user = max(i for i, m in enumerate(msgs) if m.get("role") == "user")
            steps = [m["content"][:300] for m in msgs[last_user + 1:] if m.get("role") == "step"]
            said = next((m["content"] for m in reversed(msgs) if m.get("role") == "assistant"), "")
            steps_all += steps
            log.append({"who": "ergon", "seconds": round(time.time() - t0, 1), "tools": steps, "text": said})
            _, d = e.call("GET", "/api/decisions")
            offer = next((x for x in d.get("decisions", []) if x.get("app_slug") and x.get("status") == "pending"), None)
            if offer:
                break
            message = tp.employee(llm, brief, said)
        asked = sum(1 for l in log[:-1] if l["who"] == "ergon" and "?" in (l.get("text") or "")) if offer else 0
        checks["read the build guide"] = any("company_app" in s for s in steps_all)
        checks["asked a round of questions first"] = asked >= 1
        checks["left a Would this help card with a preview"] = bool(offer and offer.get("preview_url"))
        grade = None
        if offer:
            slug = offer["app_slug"]
            st, html = e.call("GET", offer["preview_url"])
            st2, dj = e.call("GET", f"/api/company/apps/{slug}/data")
            checks["page and example data are served"] = st == 200 and isinstance(html, str) and st2 == 200 and bool(dj.get("data"))
            if checks["page and example data are served"]:
                pdir = os.path.join(out, brief["name"])
                os.makedirs(pdir, exist_ok=True)
                open(os.path.join(pdir, "index.html"), "w").write(html)
                json.dump(dj["data"], open(os.path.join(pdir, "seed.json"), "w"), indent=1)
                for _ in range(2):  # a browser that times out on a busy machine gets one more try
                    g = subprocess.run(["node", os.path.join(HERE, "app-grade.mjs"), os.path.join(pdir, "index.html"), os.path.join(pdir, "seed.json"), os.path.join(pdir, "grade")],
                                       capture_output=True, text=True, timeout=400)
                    if os.path.exists(os.path.join(pdir, "grade", "grade.json")):
                        break
                grade = (g.stdout + g.stderr[-600:]).strip()
                checks["passes the browser grade"] = g.returncode == 0
            e.call("POST", f"/api/decisions/{offer['id']}/approve", {})
            _, lib = e.call("GET", "/api/library")
            checks["in the company library after yes"] = any(i.get("id") == slug and i.get("url") == f"/api/company/apps/{slug}/" for i in lib.get("items", []))
            st3, live = e.call("GET", f"/api/company/apps/{slug}/")
            checks["live page served after yes"] = st3 == 200 and isinstance(live, str)
        else:
            grade = "no app was built"
            for k in ("page and example data are served", "passes the browser grade", "in the company library after yes", "live page served after yes"):
                checks[k] = False
    finally:
        e.stop()
    res = {"app": brief["name"], "role": brief["role"], "passed": all(checks.values()), "checks": checks, "grade": grade, "conversation": log}
    os.makedirs(out, exist_ok=True)
    json.dump(res, open(os.path.join(out, f"{brief['name']}.json"), "w"), indent=2)
    shutil.rmtree(root, ignore_errors=True)
    return res


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--key-file", required=True)
    ap.add_argument("--out", default="evidence/apps")
    ap.add_argument("--only")
    ap.add_argument("--model", default=tp.MODEL)
    a = ap.parse_args()
    key = open(a.key_file).read().strip()
    llm = tp.Llm(key)
    failed = 0
    for b in BRIEFS:
        if a.only and a.only != b["name"]:
            continue
        r = run(os.path.abspath(a.binary), key, llm, b, a.out, a.model)
        failed += not r["passed"]
        print(("PASS " if r["passed"] else "FAIL ") + b["name"], json.dumps({k: v for k, v in r["checks"].items() if not v}), "|", r["grade"])
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
