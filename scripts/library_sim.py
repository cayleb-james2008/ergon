"""The shared library over simulated weeks: `simulate.py BINARY --library`.

Each company's people use shared tools through the real server: one that works, one that breaks on
currency signs, one that never works, one nobody uses, a later "improvement" that breaks the good
one on a file its tests never saw, and a two-step routine. Run it once with a build that has the
library upkeep and once with one that does not, and compare the weeks.

With the scripted model these numbers show the machinery, not model quality. With --real-model the
rewrite of a failing tool, and every chat turn, comes from the real model.
"""

import json, os, re, time

import simulate as sim

HEAD = 'pub fn main(path) {\n    let t = host_workspace_read(path);\n    if t.starts_with("error") { return t; }\n'
TAIL = '    "matching:ok"\n}'
GOOD = HEAD + TAIL
FLAKY = HEAD + '    if t.contains("$") { return "error: cannot read a currency sign"; }\n' + TAIL
BROKEN = HEAD + '    if t.contains("v2") { return "error: the export format is gone"; }\n' + TAIL
# Passes its own tests (they have no semicolons), breaks on real files that do.
WORSE = HEAD + '    if t.contains(";") { return "error: unexpected separator"; }\n    "matching:ok rows"\n}'

PLAIN = "item,amount\nchair,120\ndesk,300\n"
MONEY = "item,amount\nchair,$120\ndesk,$300\n"
SEMI = "item,amount\nchair; oak,120\ndesk,300\n"
TOOLS = {  # name: (source, the file people run it on, what the file holds)
    "Row Totals": (GOOD, "stock.csv", SEMI),
    "Price Reader": (FLAKY, "prices.csv", MONEY),
    "Old Export": (BROKEN, "export.csv", "item,amount,v2\nchair,120,x\n"),
    "Spare Helper": (GOOD, "spare.csv", PLAIN),
}
ROLE_TITLE = "estimator"


def test_case(name="small"):
    return [{"name": name, "setup_files": {"t.csv": PLAIN}, "args": ["t.csv"], "expect_ok": True, "expect_output_contains": "matching:ok"}]


def step_for(plan, step, last, _orig=sim.step_for):
    k = plan["kind"]
    if k == "lib_build":
        if step == 0:
            return sim.tool("build_tool", name=plan["tool_name"], description=f"{plan['tool_name']} for the weekly price work",
                            params=["path"], source=plan["source"], tests=test_case())
        return sim.done("Built and tried it.")
    if k == "lib_improve":
        if step == 0:
            return sim.tool("improve_library_item", item_id=plan["item_id"], source=WORSE, note="handle more layouts",
                            tests=[{"name": "extra", "setup_files": {"u.csv": PLAIN}, "args": ["u.csv"], "expect_ok": True, "expect_output_contains": "rows"}])
        plan["improve_reply"] = last[:300]
        return sim.done("Updated it.")
    if k == "lib_routine":
        if step == 0:
            return sim.tool("record_workflow", title="Morning price round", trigger_pattern="morning price round",
                            steps=[f"run {plan['a']} on stock.csv", f"run {plan['b']} on prices.csv"])
        return sim.done("Saved the routine.")
    return _orig(plan, step, last)


def model_reply(messages, _orig=sim.model_reply):
    system = str(messages[0].get("content", "")) if messages else ""
    if "candidate_content" in system:  # the library asking for a rewrite of a failing tool
        asked = json.dumps(messages[1:])
        fixed = GOOD if "currency sign" in asked else None
        return {"candidate_content": fixed or "pub fn main(path) { host_workspace_read(path) }", "note": "read amounts with signs"}
    return _orig(messages)


sim.step_for = step_for


def library_of(co):
    st, js = co.admin.c.req("GET", "/api/library")
    return {i["name"]: i for i in js.get("items", [])} if st == 200 else {}


def approve_tools(per):
    for d in per.pending():
        if d.get("kind") == "tool_offer":
            per.c.req("POST", f"/api/decisions/{d['id']}/approve")


def say_yes(per, kinds=("install_library_tool", "share_workflow")):
    st, js = per.c.req("GET", "/api/offers")
    n = 0
    for o in (js.get("offers") or []) if st == 200 else []:
        if o.get("status") == "pending" and o.get("kind") in kinds:
            st, _ = per.c.req("POST", f"/api/offers/{o['id']}/accept")
            n += st == 200
    return n


def run_tool(who, name):
    """One job that needs the library. True when a shared tool did it."""
    _, f, _ = TOOLS[name]
    msg = f"Do the {name.lower()} thing on {f} ({who.user} {time.monotonic_ns()})"
    plan = sim.say(msg, "learn_again", file=f, tool_name=name)
    _, _, reply = who.chat(msg)
    if sim.REAL:
        st, js = who.c.req("GET", f"/api/threads/{who.thread}")
        return "matching:ok" in json.dumps(js.get("messages", [])[-8:])
    return "matching:ok" in plan.get("call_reply", "")


def run_company(co, weeks):
    co.start()
    people = [p for p in co.people if p.active][:4]
    author = people[0]
    for per in people:
        for _, (_, f, text) in TOOLS.items():
            per.upload(f, text)
    out = {"weeks": [], "events": {}}
    for name, (source, f, _) in TOOLS.items():
        msg = (f"Learn this for the team: build a tool called {name} with one parameter path. It reads the file at path and returns "
               f"the text matching:ok. Test it on a small file. Use this script:\n{source}") if sim.REAL else f"Learn {name} please ({co.co['slug']})"
        sim.say(msg, "lib_build", tool_name=name, source=source)
        author.chat(msg)
        approve_tools(author)
    ids = {n: i["id"] for n, i in library_of(co).items() if n in TOOLS}
    out["built"] = sorted(ids)
    msg = "Save my morning price round as a routine"
    if "Row Totals" in ids and "Price Reader" in ids:
        if sim.REAL:
            msg += f": step one run {ids['Row Totals']} on stock.csv, step two run {ids['Price Reader']} on prices.csv. Use record_workflow."
        sim.say(msg, "lib_routine", a=ids["Row Totals"], b=ids["Price Reader"])
        author.chat(msg)
    data = co.box.data
    for week in range(1, weeks + 1):
        jobs = solved = 0
        for per in people:
            say_yes(per)
            for name in ("Row Totals", "Price Reader", "Old Export"):
                if name in ids:
                    jobs += 1
                    solved += run_tool(per, name)
        if week == 4 and "Row Totals" in ids:  # someone's well-meant change
            msg = f"Improve the row totals tool so it handles more layouts ({co.co['slug']})"
            sim.say(msg, "lib_improve", item_id=ids["Row Totals"])
            author.chat(msg)
        co.admin.c.req("POST", "/api/improve/library/run", {})
        if week == 1:  # as if the unused tool had been sitting there for three months
            path = os.path.join(data, "evolution", "upkeep.json")
            if os.path.exists(path) and "Spare Helper" in ids:
                st = json.load(open(path))
                st.setdefault("first_seen", {})[ids["Spare Helper"]] = int((time.time() - 90 * 86400) * 1000)
                json.dump(st, open(path, "w"))
        out["weeks"].append({"week": week, "jobs": jobs, "solved": solved})
    path = os.path.join(data, "evolution", "evolution_log.jsonl")
    for e in map(json.loads, open(path) if os.path.exists(path) else []):
        out["events"][e["event"]] = out["events"].get(e["event"], 0) + 1
    lib = library_of(co)
    out["resting"] = sorted(n for n, i in lib.items() if i.get("retired"))
    out["shared_with_all"] = sorted(n for n, i in lib.items() if n in TOOLS and i.get("auto_install"))
    out["routine_in_library"] = "Morning price round" in lib
    return out


def report(results):
    weeks = {}
    events = {}
    for r in results.values():
        for w in r["weeks"]:
            j = weeks.setdefault(w["week"], [0, 0])
            j[0] += w["solved"]
            j[1] += w["jobs"]
        for k, v in r["events"].items():
            events[k] = events.get(k, 0) + v
    print("week  jobs done by the library")
    for k, (s, j) in sorted(weeks.items()):
        print(f"{k:>4}  {s}/{j} ({100 * s / max(j, 1):.0f}%)")
    print("changes the library made:", events or "none")
    for slug, r in results.items():
        print(f"{slug}: built {len(r['built'])}, resting {r['resting']}, shared with all {r['shared_with_all']}, routine saved {r['routine_in_library']}")
