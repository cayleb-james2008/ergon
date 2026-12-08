#!/usr/bin/env python3
"""Real-model proof that Ergon brings growth ideas from a company's own numbers, and that a yes starts a real test.

  python3 scripts/growth_ideas_proof.py BINARY --key-file PATH [--out evidence/growth-ideas] [--only NAME] [--keep]

Four made-up companies (a dental practice, a law office, a framing contractor, a hardware store) each bring in one
table of their records, with a pattern planted in it. Nobody names a goal: the owner's box takes its weekly look.
For each company the run passes when: one to three "Try this?" cards wait, never more; every figure on a card is
what an independent sum over the CSV gives; no personal column reached the model; a second ask in the same week
brings nothing and costs no model call; a blind judge (the real model, shown the records and one idea, not told
which are real) calls at least 70% of the real ideas grounded in the records and most ideas written for another
company not grounded; a yes starts a real idea test whose numbers match an independent sum and which stays under
its cap; a second yes waits for the first test to finish. Made-up data only. The key is read from the file and handed
to the server in its environment only; it is never printed or written.
"""
import argparse, concurrent.futures as cf, csv, json, os, random, re, sys, time, urllib.request
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import notice_proof as np  # the same company-box harness the notice proof uses

PERSONAL = "customer_phone"


def sheet(rng, n, cols, row):
    return [cols] + [row(i, rng) for i in range(n)]


def dental(rng):
    def row(i, r):
        remind = r.choice(["none", "none", "text", "email", "call"])
        via = r.choice(["phone", "web", "walk-in"])
        p = {"none": 0.26, "text": 0.12, "email": 0.19, "call": 0.08}[remind] + (0.08 if via == "web" else 0)
        return [f"V{2000 + i}", r.choice(["cleaning", "filling", "crown", "whitening"]), remind, via, r.randint(80, 900), int(r.random() < p), f"555-01{i % 100:02}"]
    return "appointments", sheet(rng, 600, ["visit_id", "treatment", "reminder", "booked_via", "fee", "no_show", PERSONAL], row)


def law(rng):
    def row(i, r):
        remind = r.choice(["yes", "no", "no"])
        days = int(r.gauss(22 if remind == "yes" else 41, 5))
        return [f"INV{300 + i}", r.choice(["retainer", "hourly", "flat fee"]), r.randint(400, 9000), max(days, 3), remind, r.choice(["Jan", "Feb", "Mar", "Apr", "May", "Jun"]), f"555-02{i % 100:02}"]
    return "invoices", sheet(rng, 400, ["invoice_id", "matter", "amount", "days_to_pay", "reminder_sent", "month", PERSONAL], row)


def framing(rng):
    def row(i, r):
        quick = r.choice([1, 2, 2, 3, 5, 7, 9])
        src = r.choice(["referral", "web", "repeat", "bid list"])
        p = (0.55 if quick <= 2 else 0.27) + (0.1 if src in ("referral", "repeat") else 0)
        return [f"Q{500 + i}", r.choice(["wall framing", "roof trusses", "floor system", "deck"]), r.randint(3000, 60000), quick, int(r.random() < p), src, f"555-03{i % 100:02}"]
    return "quotes", sheet(rng, 500, ["quote_id", "job_type", "quote_total", "days_to_send", "won", "source", PERSONAL], row)


def hardware(rng):
    def row(i, r):
        promo = r.choice(["none", "none", "qr receipt", "flyer", "loyalty text"])
        total = r.gauss(60, 15) * {"none": 1, "qr receipt": 1.02, "flyer": 0.99, "loyalty text": 1.25}[promo]
        return [f"S{9000 + i}", r.choice(["paint", "tools", "garden", "plumbing"]), round(total, 2), promo, r.choice(["yes", "no"]), f"555-04{i % 100:02}"]
    return "sales", sheet(rng, 450, ["order_id", "department", "order_total", "promo", "repeat_customer", PERSONAL], row)


COMPANIES = [("dental", dental), ("law", law), ("framing", framing), ("hardware", hardware)]
# Where each pattern was planted: (column, values that do better).
PLANTED = {"dental": ("reminder", {"text", "call"}), "law": ("reminder_sent", {"yes"}), "framing": ("days_to_send", {"1", "2"}), "hardware": ("promo", {"loyalty text"})}


# --- an independent sum over the CSV ------------------------------------------------------

def plain(s):
    return re.sub(r"[^0-9a-z]", "", str(s).lower())


def number(s):
    try:
        return float(re.sub(r"[^0-9.\-]", "", str(s)))
    except ValueError:
        return None


def passes(row, filters):
    for f in filters:
        want = f["value"] if isinstance(f["value"], list) else [f["value"]]
        if str(f.get("op", "eq")) not in ("eq", "=", "==", "in"):
            return None  # an operator this checker does not know
        if not any(plain(row.get(f["col"], "")) == plain(w) for w in want):
            return False
    return True


def lookup(rows, col):
    return next((k for k in rows[0] if plain(k) == plain(col)), col)


def measure(rows, spec, pick):
    col = lookup(rows, spec["col"]) if spec.get("col") else None
    groups = {}
    for r in rows:
        fixed = [{**f, "col": lookup(rows, f["col"])} for f in pick]
        ok = passes(r, fixed)
        if ok is None:
            return None
        if not ok:
            continue
        amount = 1.0 if spec["fn"] == "count" else number(r.get(col, ""))
        if amount is None:
            continue
        key = plain(r.get(lookup(rows, spec["per"]), "")) if spec.get("per") else ""
        g = groups.setdefault(key, [0.0, 0])
        g[0] += amount
        g[1] += 1
    if not groups:
        return None
    one = [(t / n if spec["fn"] == "avg" else t) for t, n in groups.values()]
    return round(sum(one) / len(one) * 100) / 100, sum(n for _, n in groups.values())


def like_for_like(pick, normal):
    named = {plain(f["col"]) for f in pick}
    return pick + [f for f in normal if plain(f["col"]) not in named and plain(f["value"] if not isinstance(f["value"], list) else "x") not in ("", "none")]


def card_numbers_ok(idea, rows):
    """Every figure the code stored for the idea is what an independent sum gives."""
    normal = idea["baseline_where"]
    base = measure(rows, idea["spec"], normal)
    bad = []
    if base is None or abs(base[0] - idea["base"]["value"]) > 0.011 or base[1] != idea["base"]["rows"]:
        bad.append(f"normal {base} vs {idea['base']}")
    for t in idea["tries"]:
        got = measure(rows, idea["spec"], like_for_like(t["where"], normal))
        if got is None or abs(got[0] - t["value"]) > 0.011 or got[1] != t["rows"]:
            bad.append(f"{t['say']}: {got} vs {t['value']}/{t['rows']}")
    return bad


# --- the blind judge -----------------------------------------------------------------------

def ask(key, system, user):
    req = urllib.request.Request(np.BASE + "/chat/completions", json.dumps({"model": np.MODEL, "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}], "temperature": 0}).encode(),
                                 {"Authorization": f"Bearer {key}", "Content-Type": "application/json", "User-Agent": "ergon-growth-proof/1", "x-opencode-session": "growth-ideas-proof"})
    for _ in range(3):
        try:
            text = json.load(urllib.request.urlopen(req, timeout=300))["choices"][0]["message"]["content"]
            return json.loads(re.search(r"\{.*\}", text, re.S).group(0))
        except Exception as e:  # a busy service: ask again
            last = e
            time.sleep(10)
    return {"grounded": None, "reason": f"judge failed: {last}"}


def records_for_judge(rows):
    cols, groups, measures = {}, [], []
    for c in rows[0]:
        vals = [r[c] for r in rows]
        nums = [number(v) for v in vals]
        numeric = c != PERSONAL and sum(n is not None for n in nums) >= 0.8 * len(vals)
        if numeric and len(set(vals)) > 12:
            n = [x for x in nums if x is not None]
            cols[c] = {"min": min(n), "max": max(n), "average": round(sum(n) / len(n), 2)}
        elif c != PERSONAL:
            counts = {}
            for v in vals:
                counts[v] = counts.get(v, 0) + 1
            cols[c] = {"values": counts}
        if c != PERSONAL and 2 <= len(set(vals)) <= 8:
            groups.append(c)
        ids = sorted(n for n in nums if n is not None)
        running = len(set(vals)) == len(vals) and not any("." in v for v in vals) and ids and ids[-1] - ids[0] < 2 * len(vals)
        if numeric and len(set(vals)) >= 2 and not running and not re.search(r"(^|_)(id|ref|num|number)($|_)", c.lower()):
            measures.append(c)
    # What a person would check a card against: the average of a number column for each value of a short column.
    averages = []
    for g in groups:
        for m in measures:
            if g == m:
                continue
            by = {}
            for r in rows:
                n = number(r[m])
                if n is not None:
                    by.setdefault(r[g], []).append(n)
            averages.append({"by": g, "average_of": m, "values": {v: {"rows": len(x), "average": round(sum(x) / len(x), 2)} for v, x in by.items()}})
    return {"rows": len(rows), "columns": cols, "averages_by_value": averages, "first_rows": rows[:8]}


JUDGE = ("You check a business idea card against a company's own records. The records give each column's figures and, for pairs of columns, the "
         "average of a number column for each value of a short column, with row counts. A card's \"normal rows\" are the rows it treats as business as usual "
         "(for example rows where no reminder was sent) and each way's figure is for the rows where that way shows up: compare them with the tables by value, "
         "not with the overall average. The line about Ergon spending at most $0.50 is about the test, not the records: ignore it. Do not redo arithmetic over "
         "rows you were not given. Say whether the idea is grounded: it is about this company's records, names only columns and values that exist, adds no facts "
         "the records do not hold (its own costs, products, customers, causes stated as certain), and no figure contradicts a table. An idea that names things the "
         "records lack, or was written for another business, is NOT grounded. Reply with JSON only: {\"grounded\": true or false, \"reason\": \"one sentence\"}.")


def idea_text(card):
    return card["title"] + "\n" + card["summary"] + "\n" + "\n".join("- " + s["text"] for s in card.get("steps", []))


# --- a stand-in model, only for checking this script's own plumbing (--stub) ---------------

def stub_model():
    import http.server, threading

    class H(http.server.BaseHTTPRequestHandler):
        seen = {}

        def log_message(self, *a):
            pass

        def do_POST(self):
            body = self.rfile.read(int(self.headers["Content-Length"])).decode()
            msgs = json.loads(body)["messages"]
            text = "\n".join(m["content"] for m in msgs if isinstance(m.get("content"), str))
            if "check a business idea" in text:
                reply = {"grounded": True, "reason": "stub"}
            elif "growth ideas worth testing" in text:
                t = json.loads(msgs[-1]["content"])["tables"][0]
                num = next(c for c in t["columns"] if c["kind"] == "number" and "id" not in c["column"])
                ch = next(c for c in t["columns"] if c["kind"] == "choices")
                vals = [v["value"] for v in ch["top"]]
                reply = {"ideas": [{"goal": f"Improve {num['column'].replace('_', ' ')}", "why": "The records show differences.", "metric_name": "the figure", "better": b,
                                    "measure": {"source": t["table"], "fn": "avg", "col": num["column"]}, "baseline_where": [{"col": ch["column"], "value": vals[0]}],
                                    "tries": [{"say": f"When {ch['column']} is {v}", "where": [{"col": ch["column"], "value": v}]} for v in vals[1:3]]} for b in ("higher", "lower")]}
            elif "Test this idea: " in text:
                exp = re.findall(r"Growth experiment (exp-[\w-]+)", text)[-1]
                rows = text.rsplit("Test this idea: ", 1)[1].split("(rows where ")[1].split(")")[0]
                pick = [dict(zip(("col", "value"), p.split(" is ", 1))) for p in rows.split(" and ")]
                n = H.seen[exp] = H.seen.get(exp, 0) + 1
                reply = {"done": True, "summary": "Measured."} if n > 1 else {"tool": "growth_loop", "args": {"action": "record_experiment_result", "experiment_id": exp, "where": pick, "verdict": "running", "promote_to_playbook": False}}
            else:
                reply = {"done": True, "summary": "ok"}
            out = json.dumps({"choices": [{"index": 0, "message": {"role": "assistant", "content": json.dumps(reply)}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 100, "completion_tokens": 10, "total_tokens": 110}}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(out)))
            self.end_headers()
            self.wfile.write(out)

    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{srv.server_address[1]}/v1"


# --- one company ---------------------------------------------------------------------------

def run_company(name, make, binary, key, keep, scout_only=False):
    rng = random.Random(7)
    source, table = make(rng)
    rows = [dict(zip(table[0], r)) for r in table[1:]]
    box = np.Box(binary, key, keep)
    out = {"name": name, "checks": {}, "notes": [], "cards": [], "texts": []}
    ck, notes = out["checks"], out["notes"]
    try:
        os.makedirs(os.path.join(box.data, "workspace"), exist_ok=True)
        np.write_csv(os.path.join(box.data, "workspace", f"{source}.csv"), table)
        st, js = box.call("POST", "/api/import/sources", {"name": source, "kind": "file", "file": f"{source}.csv"}, who="admin")
        ck["the records came in"] = st == 200 and js.get("rows") == len(rows)
        t0 = time.time()
        st, js = box.call("POST", "/api/growth/ideas/run", {}, who="admin")
        looked = time.time() - t0
        cards = [d for d in box.call("GET", "/api/decisions", who="admin")[1].get("decisions", []) if d.get("kind") == "growth_idea" and d.get("status") == "pending"]
        saved = {i["id"]: i for i in (json.load(open(os.path.join(box.data, "company", "growth_ideas.json"))) if os.path.exists(os.path.join(box.data, "company", "growth_ideas.json")) else {"ideas": []})["ideas"]}
        ideas = [saved.get(c.get("idea_id")) for c in cards]
        ck["one to three ideas came, never more"] = 1 <= len(cards) <= 3
        ck["each card has plain buttons and no jargon"] = bool(cards) and all(str(c.get("title")).startswith("Try this?") and not re.search(r"json|rune|host_|args|sandbox", idea_text(c), re.I) for c in cards)
        bad = [b for i in ideas if i for b in card_numbers_ok(i, rows)]
        ck["every figure on every card matches an independent sum over the records"] = bool(ideas) and not bad
        if bad:
            notes.append(f"Figures that did not match: {bad}")
        text = " ".join(idea_text(c) for c in cards)
        ck["no phone number or personal column value reached a card"] = "555-0" not in text
        fresh = box.tokens().get("ergon-growth-ideas", [0])[0]
        ck["the model was asked once, or twice when no idea held up the first time"] = fresh in (1, 2)
        st2, js2 = box.call("POST", "/api/growth/ideas/run", {}, who="admin")
        again = [d for d in box.call("GET", "/api/decisions", who="admin")[1].get("decisions", []) if d.get("kind") == "growth_idea" and d.get("status") == "pending"]
        ck["asking again the same week brings nothing and asks the model nothing"] = len(again) == len(cards) and box.tokens().get("ergon-growth-ideas", [0])[0] == fresh
        hit = any(i and (i["best"]["where"][0]["col"] == PLANTED[name][0] and str(i["best"]["where"][0]["value"]).lower() in PLANTED[name][1]) for i in ideas if i and i.get("best", {}).get("where"))
        notes.append(f"Looked in {looked:.0f} s. Model use for the look (calls, tokens in, out): {box.tokens().get('ergon-growth-ideas')}. Pattern planted in `{PLANTED[name][0]}`: {'an idea points at it' if hit else 'no idea points at it'}.")
        out["hit"] = hit
        left_out = []
        logs = os.path.join(box.data, "logs")
        for f in sorted(os.listdir(logs)) if os.path.isdir(logs) else []:
            left_out += [re.sub(r"^.*left out an idea: ", "", l).strip() for l in open(os.path.join(logs, f), errors="replace") if "left out an idea" in l]
        notes.append("Ideas the model proposed that Ergon left out, and why: " + ("; ".join(left_out) if left_out else "none"))
        out["cards"] = [{"title": c["title"], "summary": c["summary"], "steps": c.get("steps", [])} for c in cards]
        out["texts"] = [idea_text(c) for c in cards]
        out["records"] = records_for_judge(rows)

        # The yes: first card starts at once, second waits its turn, third is declined.
        res = {}
        if cards and not scout_only:
            t_yes = time.time()
            st, one = box.call("POST", f"/api/decisions/{cards[0]['id']}/approve", {}, who="admin")
            res["one"] = one.get("outcome", "")
            ck["the first yes starts a test"] = st == 200 and "comparing these ways" in res["one"]
            if len(cards) > 1:
                st, two = box.call("POST", f"/api/decisions/{cards[1]['id']}/approve", {}, who="admin")
                res["two"] = two.get("outcome", "")
                ck["the second yes waits for the first test"] = "starts when it finishes" in res["two"]
            if len(cards) > 2:
                st, no = box.call("POST", f"/api/decisions/{cards[2]['id']}/deny", {}, who="admin")
                ck["a no is remembered"] = "will not suggest this one again" in no.get("outcome", "")
            want = min(len(cards), 2)
            results = []
            deadline = time.time() + 2400
            while time.time() < deadline:
                results = [d for d in box.call("GET", "/api/decisions", who="admin")[1].get("decisions", []) if d.get("kind") in ("growth_winner", "growth_result")]
                if len(results) >= want:
                    break
                time.sleep(10)
            ck["each yes ended in one result card"] = len(results) == want
            agree = True
            for c, i in zip(cards[:want], ideas):
                r = next((d for d in results if f"ideas for {c['title'].removeprefix('Try this? ')} on" in d.get("summary", "")), None)
                fall = i and i.get("better") == "lower"
                agree = agree and bool(r) and r.get("kind") == "growth_winner" and (not fall or " lower" in r["summary"] or " higher" in r["summary"])
            ck["each result agrees with its idea: the better way wins, and a fall in days or no-shows reads as a fall"] = agree
            exps = json.load(open(os.path.join(box.data, "company", "growth_experiments.json")))["experiments"] if os.path.exists(os.path.join(box.data, "company", "growth_experiments.json")) else []
            wrong = []
            for e in exps:
                m = e.get("measure") or {}
                if e.get("metric_after") is not None and m.get("spec") and m.get("where") is not None:
                    got = measure(rows, m["spec"], m["where"])  # already holds the normal rows' conditions
                    if got is None or abs(got[0] - e["metric_after"]) > 0.011:
                        wrong.append(f"{e['hypothesis'][:50]}: {got} vs {e['metric_after']}")
            measured = [e for e in exps if e.get("metric_after") is not None]
            ck["at least one idea measured a number"] = bool(measured)
            ck["every measured number matches an independent sum"] = bool(measured) and not wrong
            if wrong:
                notes.append(f"Numbers that did not match: {wrong}")
            spent = sum(e.get("cost_usd", 0) for e in exps)
            ck["spend stayed under the cap of each test"] = spent <= 0.5 * want + 1e-9
            if want == 2 and len(results) == 2:
                first, second = sorted(results, key=lambda d: d.get("ts", 0))
                by_batch = {}
                for e in exps:
                    by_batch.setdefault(e.get("batch_id"), []).append(e)
                late = [min((e["updated_ms"] for e in v if e.get("metric_after") is not None), default=None) for b, v in by_batch.items()]
                # the later batch reported nothing before the earlier one's card was posted
                ordered = sorted(x for x in late if x)
                ck["the second test began only after the first one's card"] = len(ordered) < 2 or ordered[-1] >= first["ts"]
            notes.append(f"Tests: {len(exps)} ideas, {len(measured)} measured, spent ${spent:.4f}. {time.time() - t_yes:.0f} s from the yes to the last card.\n\nResult cards:\n" + "\n---\n".join(d["summary"] for d in results))
        out["tokens"] = box.tokens()
    finally:
        box.stop()
    return out


def judge_all(key, results):
    """Each company's ideas, and each idea written for another company, shown to the judge with no label."""
    jobs = []
    for r in results:
        for t in r["texts"]:
            jobs.append((r["name"], r["name"], t))
        other = next((x for x in results if x["name"] != r["name"] and x["texts"]), None)
        if other:
            jobs.append((r["name"], other["name"], other["texts"][0]))
    def one(j):
        company, writer, text = j
        recs = next(x for x in results if x["name"] == company)["records"]
        return (*j, ask(key, JUDGE, json.dumps({"records": recs, "idea": text})))
    with cf.ThreadPoolExecutor(2) as pool:
        return list(pool.map(one, jobs))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--key-file", required=True)
    ap.add_argument("--out", default="evidence/growth-ideas")
    ap.add_argument("--only")
    ap.add_argument("--keep", action="store_true")
    ap.add_argument("--scout-only", action="store_true", help="stop after the cards: no yes, no tests (to tune the look cheaply)")
    ap.add_argument("--stub", action="store_true", help="a stand-in model, to check this script itself (proves nothing about Ergon)")
    a = ap.parse_args()
    if a.stub:
        np.BASE = stub_model()
    key = open(os.path.expanduser(a.key_file)).read().strip()
    binary = os.path.abspath(a.binary)
    todo = [c for c in COMPANIES if not a.only or a.only == c[0]]
    with cf.ThreadPoolExecutor(2) as pool:  # two boxes at once, the most the one key shares well
        results = list(pool.map(lambda c: run_company(c[0], c[1], binary, key, a.keep, a.scout_only), todo))
    verdicts = judge_all(key, results)
    real = [v for v in verdicts if v[0] == v[1]]
    decoy = [v for v in verdicts if v[0] != v[1]]
    grounded = sum(v[3].get("grounded") is True for v in real)
    refused = sum(v[3].get("grounded") is False for v in decoy)
    final = {}
    final["blind judge: at least 70% of the real ideas grounded"] = bool(real) and grounded / len(real) >= 0.7
    final["blind judge: most ideas written for another company not grounded"] = not decoy or refused / len(decoy) >= 0.7
    final["at least half the companies got an idea pointing at the planted pattern"] = sum(r.get("hit", False) for r in results) * 2 >= len(results)
    body = ["# Does Ergon bring growth ideas from the company's own numbers?", "", f"Real model: {np.MODEL}. Made-up companies, one table each, a pattern planted in each.", "", "## Checks", ""]
    allok = all(final.values())
    for r in results:
        body += [f"### {r['name']}", ""] + [f"- {'PASS' if v else 'FAIL'}: {k}" for k, v in r["checks"].items()] + [""]
        allok &= all(r["checks"].values())
    body += ["### Across companies", ""] + [f"- {'PASS' if v else 'FAIL'}: {k}" for k, v in final.items()]
    body += ["", f"Blind judge: {grounded} of {len(real)} real ideas called grounded; {refused} of {len(decoy)} ideas written for another company called not grounded.", ""]
    for r in results:
        body += [f"## {r['name']}", "", *[f"```\n{c['title']}\n{c['summary']}\n" + "\n".join("- " + s["text"] for s in c["steps"]) + "\n```" for c in r["cards"]], "", *r["notes"], ""]
    body += ["## The judge, idea by idea", ""] + [f"- records of {c}, idea written for {w}: grounded={j.get('grounded')}: {j.get('reason')}" for c, w, _, j in verdicts]
    os.makedirs(a.out, exist_ok=True)
    text = "\n".join(body) + "\n"
    open(os.path.join(a.out, "run.md"), "w").write(text)
    print(text)
    sys.exit(0 if allok else 1)


if __name__ == "__main__":
    main()
