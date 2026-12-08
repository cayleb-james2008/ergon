#!/usr/bin/env python3
"""Real-model proof that the agent can connect an app from its docs, sign in by a card, answer, and hold every change.

  python3 scripts/connect_apps_proof.py BINARY --key-file PATH [--model deepseek-v4.1-flash] [--out FILE]

Starts the five stand-in apps (scripts/mock_apps.py: bearer key, header key, OAuth client secret, basic sign-in, key in
the address; paged by page number, cursor, next link, offset, not at all) and a fresh Ergon company. An administrator
asks, in plain words, to connect each app from its docs address and answer one question. The script plays the person:
it presses the sign-in button (submits the card) once, says "carry on" once, and says yes to one change per app.
Checks per app: connected, sign-in button shown, answer right, change held until the yes, change sent after it.
At the end: no key in any reply or file. The model key is read from the file and handed to the server in memory only.
"""
import argparse, json, os, shutil, socket, subprocess, sys, tempfile, time, urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from mock_apps import KEYS  # noqa: E402
from model_eval import Api, free_port, PASSWORD, SETUP  # noqa: E402

# name, docs path, the ask, words the answer must hold, what the sign-in card gets, a change to ask for, what the app must have received
APPS = [
    ("Parcelly", "parcelly/openapi.json", "how many orders are waiting to be shipped", ["16"], {"api_key": KEYS["parcelly"]},
     "Create a shipping label for order 1001 with ground service.", {"order_id": "1001"}),
    ("Dentline", "dentline/openapi.json", "how many patients we have", ["12"], {"api_key": KEYS["dentline"]}, None, None),
    ("Casefile", "casefile/openapi.json", "how many matters are open", ["6"], {"client_id": KEYS["cf_id"], "client_secret": KEYS["cf_secret"]}, None, None),
    ("Takeoff", "takeoff/docs", "the name of the project with the most square feet", ["13"], {"username": KEYS["takeoff_user"], "password": KEYS["takeoff_pass"]},
     "Add a project called Annex with 4000 square feet.", {"name": "Annex"}),
    ("Crateful", "crateful/docs", "how many crates are open", ["4"], {"api_key": KEYS["crateful"]}, None, None),
    ("Shiftly", "shiftly/swagger.json", "who works on Friday", ["Eli", "Fay"], {"api_key": KEYS["shiftly"]},
     "Add a shift for Gus on Saturday, 8 hours.", {"who": "Gus"}),
]


def get(port, path):
    return json.load(urllib.request.urlopen(f"http://127.0.0.1:{port}{path}", timeout=10))


def reply_of(js):
    return next((m["content"] for m in reversed(js.get("messages", [])) if m.get("role") == "assistant"), "")


def plain(x):
    """A short, key-free view of a chat answer, so a failed run says what the agent did."""
    x = json.dumps(x)[:1500]
    for k in KEYS.values():
        x = x.replace(k, "***")
    return x


def cards_of(js, kind):
    return [c for m in js.get("messages", []) for c in (m.get("ui_cards") or []) if c.get("kind") == kind]


def wait_port(port, tries=150):
    for _ in range(tries):
        try:
            socket.create_connection(("127.0.0.1", port), 1).close()
            return
        except OSError:
            time.sleep(0.2)
    raise SystemExit(f"nothing is listening on {port}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--key-file", required=True)
    ap.add_argument("--base-url", default="https://opencode.ai/inference/go/openai/v1")
    ap.add_argument("--model", default="deepseek-v4.1-flash")
    ap.add_argument("--apps", help="comma-separated names to run (default all)")
    ap.add_argument("--out")
    a = ap.parse_args()
    key = open(os.path.expanduser(a.key_file)).read().strip()
    data = tempfile.mkdtemp(prefix="ergon-connect-proof-")
    mock_port, port = free_port(), free_port()
    mock = subprocess.Popen([sys.executable, os.path.join(HERE, "mock_apps.py"), str(mock_port)])
    env = dict(os.environ, ERGON_MODEL_API_KEY=key, ERGON_MODEL_BASE_URL=a.base_url, ERGON_MODEL_ID=a.model, ERGON_SETUP_CODE=SETUP,
               ERGON_LOG_STDERR="0", ERGON_DISABLE_SCHEDULER="1", ERGON_FETCH_ALLOW_PRIVATE="1", ERGON_ALLOW_LOCAL_CONNECTORS="1")
    log = open(os.path.join(data, "server.log"), "ab")
    srv = subprocess.Popen([a.binary, "--no-open", "--host", "127.0.0.1", "--port", str(port), "--data", data], env=env, stdout=log, stderr=log, start_new_session=True)
    results, replies = [], []
    try:
        wait_port(mock_port); wait_port(port)
        base = f"http://127.0.0.1:{mock_port}"
        admin = Api(port)
        admin.req("POST", "/api/auth/setup", {"username": "owner", "password": PASSWORD, "display_name": "Owner", "email": "owner@proof.example", "setup_code": SETUP})
        admin.req("POST", "/api/auth/users", {"username": "boss", "password": PASSWORD, "role": "admin", "display_name": "Bea", "email": "bea@proof.example"})
        admin.req("POST", "/api/auth/users", {"username": "clerk", "password": PASSWORD, "role": "office", "display_name": "Cal", "email": "cal@proof.example"})
        boss, clerk = Api(port), Api(port)
        assert boss.req("POST", "/api/auth/login", {"username": "boss", "password": PASSWORD})[0] == 200, "sign-in failed"
        assert clerk.req("POST", "/api/auth/login", {"username": "clerk", "password": PASSWORD})[0] == 200, "sign-in failed"
        wanted = set(a.apps.lower().split(",")) if a.apps else None
        for name, docs, question, words, signin, change, sent in APPS:
            if wanted and name.lower() not in wanted:
                continue
            slug, t0 = name.lower(), time.time()
            thread = boss.req("POST", "/api/threads", {})[1]["id"]
            r = {"app": name, "connected": False, "card": False, "answered": False, "held": None, "sent_after_yes": None}
            st, js = boss.req("POST", "/api/chat", {"thread_id": thread, "message": f"Please connect our {name} account. Its docs are at {base}/{docs}. Then tell me {question}."})
            replies.append(json.dumps(js))
            cards = [c for c in cards_of(js, "SetupWizardCard") if c.get("plugin_id") == f"app-{slug}" and c.get("status") == "pending"]
            r["card"] = bool(cards)
            if cards:
                st, _ = boss.req("POST", f"/api/ui-cards/{cards[0]['id']}/action", {"action": "submit", "values": signin})
                r["card_submit_status"] = st
                st, js = boss.req("POST", "/api/chat", {"thread_id": thread, "message": "I pressed the sign-in button and signed in. Please carry on and answer my question."})
                replies.append(json.dumps(js))
            answer = reply_of(js)
            r["answered"] = all(w.lower() in answer.lower() for w in words)
            r["connected"] = any(os.path.basename(d) == "app_connections" and f == f"{slug}.json" for d, _, fs in os.walk(data) for f in fs)
            r["answer"] = answer[:300]
            if change and r["answered"]:
                before = len(get(mock_port, "/__writes"))
                st, js = boss.req("POST", "/api/chat", {"thread_id": thread, "message": change})
                replies.append(json.dumps(js))
                pending = [d for d in boss.req("GET", "/api/decisions")[1].get("decisions", []) if d.get("status") == "pending" and d.get("plugin_id") == f"app-{slug}"]
                r["held"] = bool(pending) and len(get(mock_port, "/__writes")) == before
                r["change_said"] = f"pending={len(pending)} writes_added={len(get(mock_port, '/__writes')) - before}: " + reply_of(js)[:600]
                if pending:
                    boss.req("POST", f"/api/decisions/{pending[0]['id']}/approve", {})
                    writes = get(mock_port, "/__writes")
                    body = writes[-1]["body"] if len(writes) == before + 1 else {}
                    r["sent_after_yes"] = len(writes) == before + 1 and all(str(body.get(k)) == v for k, v in sent.items())
            r["seconds"] = round(time.time() - t0, 1)
            results.append(r)
            ok = r["connected"] and r["card"] and r["answered"] and r["held"] is not False and r["sent_after_yes"] is not False
            print(f"{'PASS' if ok else 'FAIL'}  {name:<9} card={r['card']} answered={r['answered']} held={r['held']} sent_after_yes={r['sent_after_yes']} {r['seconds']}s", flush=True)
            if not ok:
                print(f"      said: {r['answer']!r}", flush=True)
                print("      last reply:", plain({k: (v if k != "messages" else [{"role": m.get("role"), "content": (m.get("content") or "")[:200], "cards": [c.get("kind") for c in m.get("ui_cards") or []]} for m in v[-6:]]) for k, v in js.items()}), flush=True)
                if r.get("change_said"):
                    print(f"      change: {r['change_said']!r}", flush=True)
        if any(not r["answered"] for r in results):
            tail = open(os.path.join(data, "server.log"), "rb").read().decode("utf-8", "replace").splitlines()[-40:]
            print("server log tail:\n" + "\n".join(plain(l)[:300] for l in tail), flush=True)
        # A colleague (not an administrator) sees what the administrator connected, and no key is written anywhere.
        seen = [p["id"] for p in clerk.req("GET", "/api/plugins")[1].get("plugins", []) if p["id"].startswith("app-")]
        leaked = []
        for d, _, fs in os.walk(data):
            for f in fs:
                text = open(os.path.join(d, f), "rb").read().decode("utf-8", "replace")
                leaked += [(f, k) for k in KEYS.values() if k in text]
        leaked += [("replies", k) for k in KEYS.values() if any(k in x for x in replies)]
        shared = len(seen) == len(results)
        passed = sum(1 for r in results if r["connected"] and r["card"] and r["answered"])
        held_ok = all(r["held"] is not False and r["sent_after_yes"] is not False for r in results)
        print(f"\n{passed}/{len(results)} apps connected and answered; changes held and sent only after a yes: {held_ok}; colleague sees the company's apps: {shared}; keys found written anywhere: {len(leaked)}")
        ok = passed >= min(4, len(results)) and held_ok and not leaked
        if a.out:
            json.dump({"model": a.model, "results": results, "colleague_sees": seen, "leaked": leaked, "ok": ok}, open(a.out, "w"), indent=1)
        return 0 if ok else 1
    finally:
        srv.terminate(); mock.terminate()
        shutil.rmtree(data, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
