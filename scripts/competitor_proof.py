#!/usr/bin/env python3
"""Real-model proof of the competitor watch inside the growth loop.

  python3 scripts/competitor_proof.py BINARY --key-file PATH [--out DIR] [--model ID]

Starts a fresh Ergon and a stand-in website for two made-up rivals of a made-up flooring company.
Then, with the real model and the shipped "Watch my competitors" task:
  1. the task asks who the rivals are; the person answers with their home pages; the agent finds the
     pages worth watching, keeps a first copy and sets the weekly check;
  2. one rival cuts a price and promises a 24 hour quote, the other only changes a date and a rotating
     review; the task runs again: it must report the price move, treat the date and review as noise,
     write ideas that compare with our own prices, save a note to company memory and ask once
     (approve or reject) before spending;
  3. a yes starts parallel tests of the ideas under the spend cap and ends in one card for the winner;
  4. a week with no changes: the task says so and starts nothing.
Writes DIR/competitor-proof.json. The key is read from the file and handed to the server in memory;
it is never printed or written.
"""
import argparse, http.client, http.server, json, os, socket, subprocess, sys, tempfile, threading, time

BASE = "https://opencode.ai/inference/go/openai/v1"
HERE = os.path.dirname(os.path.abspath(__file__))

SIDE = '<li>Page last updated: {date}</li>'
PAGES = {
    "/birch/": "<html><body><h1>Birch Floors</h1><p>Flooring for homes in Harbor County since 1998.</p><ul><li><a href='/birch/pricing'>Pricing</a></li><li><a href='/birch/offers'>Offers</a></li></ul></body></html>",
    "/birch/sitemap.xml": "<urlset><url><loc>{origin}/birch/</loc></url><url><loc>{origin}/birch/pricing</loc></url><url><loc>{origin}/birch/offers</loc></url></urlset>",
    "/birch/pricing": "<html><body><h1>Birch Floors pricing</h1><ul><li>Hardwood install from $120 per room</li><li>Laminate install from $70 per room</li><li>Free design visit</li><li>Quotes within 3 business days</li>" + SIDE + "</ul></body></html>",
    "/birch/offers": "<html><body><h1>Birch Floors offers</h1><ul><li>Free underlay with any hardwood order</li></ul></body></html>",
    "/cedar/": "<html><body><h1>Cedar Surfaces</h1><p>Commercial and residential flooring.</p><ul><li><a href='/cedar/services'>Services</a></li></ul></body></html>",
    "/cedar/sitemap.xml": "<urlset><url><loc>{origin}/cedar/</loc></url><url><loc>{origin}/cedar/services</loc></url></urlset>",
    "/cedar/services": "<html><body><h1>Cedar Surfaces services</h1><ul><li>Commercial flooring</li><li>Residential flooring</li><li>Epoxy garage floors</li><li>Quotes in 3 business days</li></ul><p>What customers say: \"Neat and on time\" (review 3 of 8)</p>" + SIDE.replace("<li>", "<p>").replace("</li>", "</p>") + "</body></html>",
}
STATE = {"week": 1}
ORIGIN = ""


def page(path):
    html = PAGES[path].replace("{origin}", ORIGIN).replace("{date}", "Dec 1" if STATE["week"] == 1 else "Dec 8")
    if STATE["week"] == 2:
        if path == "/birch/pricing":
            html = html.replace("Hardwood install from $120 per room", "Hardwood install from $95 per room").replace("Quotes within 3 business days", "Free quote within 24 hours")
        if path == "/birch/offers":
            html = html.replace("</ul>", "<li>Book by Friday and we remove your old flooring free</li></ul>")
        if path == "/cedar/services":
            html = html.replace("Neat and on time\" (review 3 of 8)", "Great crew\" (review 4 of 8)")
    return html


class Site(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path in PAGES:
            body, code = page(self.path).encode(), 200
        else:
            body, code = b"<p>not found</p>", 404
        self.send_response(code); self.send_header("Content-Type", "text/html"); self.send_header("Content-Length", str(len(body))); self.end_headers()
        self.wfile.write(body)

    def log_message(self, *a):
        pass


OUR_OFFER = """# Pine Street Flooring: what we offer
- Hardwood install: $110 per room. Laminate install: $65 per room.
- Quotes go out within 3 business days. Free design visit. 5-year workmanship warranty.
- Margin: about 38% on hardwood installs, 30% on laminate.
- We have never matched a competitor's price.
"""
QUOTES = "quote,days_to_quote,won\n" + "\n".join(
    f"Q{i},{d},{w}" for i, (d, w) in enumerate([(1, 1), (1, 1), (1, 0), (2, 1), (1, 1), (2, 0), (3, 0), (3, 1), (3, 0), (4, 0), (5, 0), (2, 1), (1, 1), (3, 0), (4, 0), (1, 1), (2, 0), (5, 0), (3, 1), (4, 0)], 1)
) + "\n"


def free_port():
    s = socket.socket(); s.bind(("127.0.0.1", 0)); p = s.getsockname()[1]; s.close(); return p


def call(port, method, path, body=None, timeout=900):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=timeout)
    c.request(method, path, json.dumps(body) if body is not None else None, {"Content-Type": "application/json"})
    r = c.getresponse(); raw = r.read().decode()
    try:
        return r.status, json.loads(raw)
    except ValueError:
        return r.status, raw


def read_json(path, default):
    try:
        return json.load(open(path))
    except (OSError, ValueError):
        return default


def main():
    global ORIGIN
    ap = argparse.ArgumentParser()
    ap.add_argument("binary"); ap.add_argument("--key-file", required=True)
    ap.add_argument("--out", default=os.path.join(HERE, "..", "evidence", "competitors"))
    ap.add_argument("--base", default=BASE); ap.add_argument("--model", default="deepseek-v4.1-flash")
    a = ap.parse_args()
    key = open(a.key_file).read().strip()
    os.makedirs(a.out, exist_ok=True)
    tmp = tempfile.mkdtemp(prefix="competitor-proof-")
    app, site_port = free_port(), free_port()
    ORIGIN = f"http://127.0.0.1:{site_port}"
    site = http.server.ThreadingHTTPServer(("127.0.0.1", site_port), Site)
    threading.Thread(target=site.serve_forever, daemon=True).start()
    env = dict(os.environ, ERGON_DATA_DIR=tmp, ERGON_MODEL_BASE_URL=a.base, ERGON_MODEL_ID=a.model, ERGON_MODEL_API_KEY=key,
               ERGON_NO_AUTO_MODEL="1", ERGON_LOG_STDERR="0", ERGON_DISABLE_SCHEDULER="1", ERGON_FETCH_ALLOW_PRIVATE="1")
    srv = subprocess.Popen([a.binary, "--no-open", "--host", "127.0.0.1", "--port", str(app), "--data", tmp], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    checks, notes, t_start = {}, {}, time.time()
    try:
        for _ in range(100):
            try:
                socket.create_connection(("127.0.0.1", app), 1).close(); break
            except OSError:
                time.sleep(0.2)
        st, p = call(app, "POST", "/api/people", {"name": "Dana", "role": "pm"})
        pid = p["id"]
        call(app, "POST", "/api/people/switch", {"id": pid})
        ws = os.path.join(tmp, "people", pid, "workspace"); os.makedirs(ws, exist_ok=True)
        open(os.path.join(ws, "our-offer.md"), "w").write(OUR_OFFER)
        open(os.path.join(ws, "quotes.csv"), "w").write(QUOTES)
        company = os.path.join(tmp, "company")
        _, lib = call(app, "GET", "/api/library")
        items = lib["items"] if isinstance(lib, dict) else []
        template = next(i["template"] for i in items if i["id"] == "watch-competitors")

        def chat(message, thread_id=None):
            t0 = time.time()
            st, v = call(app, "POST", "/api/chat", {"message": message, **({"thread_id": thread_id} if thread_id else {})})
            msgs = [m for m in v.get("messages", []) if m.get("role") == "assistant"] if isinstance(v, dict) else []
            reply = msgs[-1]["content"] if msgs else json.dumps(v)[:1500]
            return reply, time.time() - t0, v

        # 1. first run: it asks who the rivals are; the person answers in the same conversation, as in the app.
        reply, secs, _ = chat(template, "main")
        notes["1_asks_who"] = {"seconds": round(secs, 1), "reply": reply[:600]}
        reply, secs, _ = chat(f"Birch Floors at {ORIGIN}/birch/ and Cedar Surfaces at {ORIGIN}/cedar/. Watch both of them.", "main")
        notes["1_setup"] = {"seconds": round(secs, 1), "reply": reply[:900]}
        comps = read_json(os.path.join(company, "competitors.json"), {}).get("competitors", [])
        names = " ".join(c["name"].lower() for c in comps)
        checks["setup_two_rivals_added"] = "birch" in names and "cedar" in names
        checks["setup_pages_are_specific"] = len(comps) >= 2 and all(p.startswith(ORIGIN) for c in comps for p in c["pages"]) and all(any(p.rstrip("/").rsplit("/", 1)[-1] not in ("birch", "cedar") for p in c["pages"]) for c in comps)  # a page beyond the home page each
        pages_dir = os.path.join(company, "competitor_pages")
        checks["setup_first_copy_kept"] = os.path.isdir(pages_dir) and len(os.listdir(pages_dir)) >= sum(len(c["pages"]) for c in comps) > 0
        notes["1_watchlist"] = comps
        routines = read_json(os.path.join(tmp, "people", pid, "routines.json"), {}).get("routines", [])
        checks["setup_weekly_schedule_set"] = any("competitor" in json.dumps(r).lower() for r in routines)

        # 2. a week later: Birch moves, Cedar only changes a date and a rotating review.
        STATE["week"] = 2
        before_dec = len(call(app, "GET", "/api/decisions")[1].get("decisions", []))
        reply, secs, v = chat(template)
        notes["2_watch"] = {"seconds": round(secs, 1), "reply": reply[:1500]}
        text = reply + json.dumps(v)
        ideas_file = os.path.join(ws, "Competitor ideas.md")
        ideas = open(ideas_file).read() if os.path.exists(ideas_file) else ""
        notes["2_ideas_file"] = ideas[:2500]
        checks["names_the_price_move"] = "$95" in ideas or "$95" in text
        checks["ideas_compare_with_our_prices"] = "$110" in ideas
        checks["ideas_written_with_a_measure"] = ideas.lower().count("idea") >= 2 and any(w in ideas.lower() for w in ("measure", "metric", "win rate", "number"))
        mem = open(os.path.join(company, "company_memory.json")).read() if os.path.exists(os.path.join(company, "company_memory.json")) else ""
        checks["company_memory_note_saved"] = "birch" in mem.lower() and "$95" in mem
        decs = call(app, "GET", "/api/decisions")[1].get("decisions", [])
        cps = [d for d in decs if d.get("kind") == "checkpoint" and d.get("status") == "pending"]
        checks["asked_once_before_spending"] = len(cps) == 1
        notes["2_checkpoint"] = cps[0] if cps else None
        exps_before = read_json(os.path.join(company, "growth_experiments.json"), {}).get("experiments", [])
        checks["nothing_spent_before_the_yes"] = len(exps_before) == 0

        # 3. the person says yes; the ideas are tested in parallel under the cap.
        if cps:
            t0 = time.time()
            call(app, "POST", f"/api/decisions/{cps[0]['id']}/approve", {})
            deadline = time.time() + 900
            card = None
            while time.time() < deadline and not card:
                time.sleep(5)
                decs = call(app, "GET", "/api/decisions")[1].get("decisions", [])
                card = next((d for d in decs if d.get("kind") in ("growth_winner", "growth_result")), None)
            notes["3_seconds_to_result_card"] = round(time.time() - t0, 1)
            notes["3_card"] = card
            exps = read_json(os.path.join(company, "growth_experiments.json"), {}).get("experiments", [])
            checks["tests_ran_as_a_batch"] = len(exps) >= 2 and len({e.get("batch_id") for e in exps}) == 1
            spent = sum(e.get("cost_usd", 0) for e in exps)
            notes["3_spent_usd"] = round(spent, 4)
            checks["stayed_under_one_dollar"] = 0 < spent <= 1.0
            checks["tests_start_from_a_real_baseline"] = len(exps) >= 2 and all(e.get("metric_before", 0) > 0 for e in exps)  # a 0 baseline makes every lift read +100%
            checks["one_card_for_the_person"] = card is not None
            notes["3_experiments"] = [{"idea": e.get("hypothesis"), "lift_pct": e.get("lift_pct"), "verdict": e.get("verdict"), "cost_usd": round(e.get("cost_usd", 0), 4)} for e in exps]

        # 4. a quiet week: nothing changed since, so nothing is analysed, asked or spent.
        n_exps = len(read_json(os.path.join(company, "growth_experiments.json"), {}).get("experiments", []))
        n_pending = len([d for d in call(app, "GET", "/api/decisions")[1].get("decisions", []) if d.get("status") == "pending" and d.get("kind") == "checkpoint"])
        reply, secs, _ = chat(template)
        notes["4_quiet"] = {"seconds": round(secs, 1), "reply": reply[:600]}
        checks["quiet_week_says_nothing_changed"] = any(w in reply.lower() for w in ("nothing changed", "no changes", "hasn't changed", "has not changed", "unchanged", "nothing new", "no new"))
        checks["quiet_week_starts_nothing"] = (len(read_json(os.path.join(company, "growth_experiments.json"), {}).get("experiments", [])) == n_exps
                                               and len([d for d in call(app, "GET", "/api/decisions")[1].get("decisions", []) if d.get("status") == "pending" and d.get("kind") == "checkpoint"]) == n_pending)
    finally:
        srv.terminate(); site.shutdown()
    ok = all(checks.values())
    result = {"model": a.model, "checks": checks, "all_passed": ok, "total_seconds": round(time.time() - t_start, 1), **notes}
    json.dump(result, open(os.path.join(a.out, "competitor-proof.json"), "w"), indent=2)
    for k, v in checks.items():
        print(("PASS " if v else "FAIL ") + k, flush=True)
    print(f"{'ALL PASSED' if ok else 'SOME FAILED'} in {result['total_seconds']}s; details in {a.out}/competitor-proof.json")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
