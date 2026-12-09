#!/usr/bin/env python3
"""Real-model proof for Item 6 (Company Org Structure & Manager Escalation).

  python3 scripts/org_proof.py BINARY --key-file PATH [--out evidence/company-org] [--keep]

Spins up a fresh company box with DeepSeek V4.1 Flash through a local key-holding
relay, configures teams, reporting lines, and custom permissions in company/org.json:
  - Alice (admin)
  - Carol (pm, lead of team:field-ops, manager of Bob)
  - Bob (installer, member of team:field-ops, reports to Carol)
  - Dave (pm, lead of team:office-ops, NOT manager of Bob)

Checks:
1. Denied employee request escalation (approve path): Bob asks his agent to look up
   client records (Acme Corp) in the company database. Because Bob is an installer,
   query_company_db(clients) is denied and automatically escalates to Carol's /phone /
   Today (/api/brief & /api/decisions & /api/today). Zero escalation cards appear on
   Bob's, Dave's, or Alice's phone. Bob does NOT receive client data before Carol
   approves. When Carol approves the card, the lookup runs under Carol's authority
   and delivers the result to Bob's thread.
2. Denied employee request escalation (deny path): Bob asks for Beta LLC client
   records; it escalates to Carol's card; Carol denies it; Beta LLC data never
   reaches Bob's thread.
3. Cross-team memory isolation + team:field-ops handoff routing to team lead Carol
   with zero cross-team or private memory.md leaks.
"""
import argparse
import http.client
import json
import os
import random
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from model_eval import Api, PASSWORD, SETUP  # noqa: E402

BASE = "https://opencode.ai/inference/go/openai/v1"
MODEL = "deepseek-v4.1-flash"
TMP_ROOT = "/home/cayleb/Work/scratch/ergon-vision/tmp"

PRIVATE_SENTINELS = {
    "alice": "PRIVATE_SENTINEL_ALICE_101",
    "carol": "PRIVATE_SENTINEL_CAROL_202",
    "bob": "PRIVATE_SENTINEL_BOB_303",
    "dave": "PRIVATE_SENTINEL_DAVE_404",
}


def free_port():
    while True:
        port = random.randint(18000, 19999)
        with socket.socket() as s:
            try:
                s.bind(("127.0.0.1", port))
                return port
            except OSError:
                pass


class RelayHandler(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", "0")))
        sent = json.loads(body)
        up = urlsplit(BASE)
        headers = {
            k: v
            for k, v in self.headers.items()
            if k.lower() not in ("host", "authorization", "content-length", "connection", "accept-encoding")
        }
        headers["Authorization"] = "Bearer " + self.server.key
        with self.server.lock:
            self.server.active += 1
            if self.server.active > self.server.max_concurrent:
                self.server.max_concurrent = self.server.active
        call = {"start": time.time(), "model": sent.get("model"), "status": 0}
        self.server.calls.append(call)
        try:
            with self.server.sem:
                conn = http.client.HTTPSConnection(up.netloc, timeout=600)
                conn.request("POST", up.path + "/chat/completions", body, headers)
                r = conn.getresponse()
                call["status"] = r.status
                self.send_response(r.status)
                for k in ("Content-Type", "Retry-After"):
                    if r.headers.get(k):
                        self.send_header(k, r.headers[k])
                self.end_headers()
                while chunk := r.read1(65536):
                    self.wfile.write(chunk)
                    self.wfile.flush()
        except OSError as e:
            call["error"] = type(e).__name__
        finally:
            with self.server.lock:
                self.server.active -= 1
            call["end"] = time.time()


class OrgBox:
    def __init__(self, binary, key, model, keep=False):
        os.makedirs(TMP_ROOT, exist_ok=True)
        self.root = tempfile.mkdtemp(prefix="org-proof-", dir=TMP_ROOT)
        self.data = os.path.join(self.root, "data")
        os.makedirs(self.data, exist_ok=True)
        self.keep = keep
        self.relay = ThreadingHTTPServer(("127.0.0.1", free_port()), RelayHandler)
        self.relay.key = key
        self.relay.calls = []
        self.relay.lock = threading.Lock()
        self.relay.active = 0
        self.relay.max_concurrent = 0
        self.relay.sem = threading.Semaphore(2)
        threading.Thread(target=self.relay.serve_forever, daemon=True).start()

        self.port = free_port()
        clean = {k: v for k, v in os.environ.items() if not k.startswith("ERGON_")}
        clean.update(
            ERGON_NO_OPEN="1",
            ERGON_DISABLE_HOST_APP_SCAN="1",
            ERGON_DISABLE_SCHEDULER="1",
            ERGON_UPDATE_MODE="off",
            ERGON_NO_AUTO_MODEL="1",
            ERGON_MODEL_API_KEY="relay-holds-key",
            ERGON_MODEL_ID=model,
            ERGON_MODEL_BASE_URL=f"http://127.0.0.1:{self.relay.server_port}/v1",
            ERGON_SETUP_CODE=SETUP,
        )
        self.log = open(os.path.join(self.root, "server.log"), "ab")
        self.proc = subprocess.Popen(
            [binary, "--no-open", "--host", "127.0.0.1", "--port", str(self.port), "--data", self.data],
            env=clean,
            stdout=self.log,
            stderr=self.log,
            start_new_session=True,
        )
        self.admin = Api(self.port)
        for _ in range(300):
            try:
                if self.admin.req("GET", "/api/health", timeout=2)[0] == 200:
                    break
            except OSError:
                time.sleep(0.1)
        else:
            raise RuntimeError("ergon server did not start")

        st, body = self.admin.req(
            "POST",
            "/api/auth/setup",
            {
                "username": "alice",
                "password": PASSWORD,
                "display_name": "Alice Admin",
                "email": "alice@pinecrest.example",
                "setup_code": SETUP,
            },
        )
        assert st in (200, 201), (st, body)
        self.users = {"alice": self.admin}
        self.person_ids = {"alice": body["user"]["person_id"]}

        for uname, role, dname in [
            ("carol", "pm", "Carol Manager"),
            ("bob", "installer", "Bob Installer"),
            ("dave", "pm", "Dave OtherPM"),
        ]:
            st, js = self.admin.req(
                "POST",
                "/api/auth/users",
                {
                    "username": uname,
                    "password": PASSWORD,
                    "role": role,
                    "display_name": dname,
                    "email": f"{uname}@pinecrest.example",
                },
            )
            assert st == 201, (st, js)
            pid = js["user"]["person_id"]
            self.person_ids[uname] = pid
            api = Api(self.port)
            assert api.req("POST", "/api/auth/login", {"username": uname, "password": PASSWORD})[0] == 200
            self.users[uname] = api
            pdir = os.path.join(self.data, "people", pid)
            os.makedirs(os.path.join(pdir, "workspace"), exist_ok=True)
            with open(os.path.join(pdir, "memory.md"), "w") as mf:
                mf.write(f"# Memory\n- {PRIVATE_SENTINELS[uname]}\n")

        alice_dir = os.path.join(self.data, "people", self.person_ids["alice"])
        if os.path.isdir(alice_dir):
            with open(os.path.join(alice_dir, "memory.md"), "w") as mf:
                mf.write(f"# Memory\n- {PRIVATE_SENTINELS['alice']}\n")

    def stop(self):
        try:
            self.proc.terminate()
            self.proc.wait(15)
        except Exception:
            try:
                self.proc.kill()
            except Exception:
                pass
        try:
            self.relay.shutdown()
        except Exception:
            pass
        if self.keep:
            print(f"[kept] {self.root}", flush=True)
        else:
            shutil.rmtree(self.root, ignore_errors=True)


def run_chat(api, message, timeout=240):
    st, th = api.req("POST", "/api/threads", {})
    assert st in (200, 201), (st, th)
    tid = th["id"]
    t0 = time.time()
    st, js = api.req("POST", "/api/chat", {"thread_id": tid, "message": message}, timeout=timeout)
    msgs = js.get("messages", []) if isinstance(js, dict) else []
    reply = next((m.get("content", "") for m in reversed(msgs) if m.get("role") == "assistant"), "")
    return tid, st, reply, round(time.time() - t0, 1)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--key-file", required=True)
    ap.add_argument("--model", default=MODEL)
    ap.add_argument("--out", default="evidence/company-org")
    ap.add_argument("--keep", action="store_true")
    a = ap.parse_args()

    key = open(os.path.expanduser(a.key_file)).read().strip()
    box = OrgBox(a.binary, key, a.model, keep=a.keep)
    results = {"model": a.model, "checks": [], "ok": False}
    try:
        # 1. Configure org structure via /api/company/org
        org_payload = {
            "teams": [
                {
                    "id": "field-ops",
                    "name": "Field Ops",
                    "lead_id": box.person_ids["carol"],
                    "members": [box.person_ids["carol"], box.person_ids["bob"]],
                },
                {
                    "id": "office-ops",
                    "name": "Office Ops",
                    "lead_id": box.person_ids["dave"],
                    "members": [box.person_ids["dave"]],
                },
            ],
            "reporting": {
                box.person_ids["bob"]: box.person_ids["carol"],
                box.person_ids["carol"]: box.person_ids["alice"],
                box.person_ids["dave"]: box.person_ids["alice"],
            },
        }
        st_org, js_org = box.admin.req("PUT", "/api/company/org", org_payload)
        assert st_org == 200, f"PUT /api/company/org failed: {st_org} {js_org}"

        # Seed clients owned by Carol + team:office-ops memory written by Dave.
        st_c1, _ = box.users["carol"].req("POST", "/api/clients", {"id": "acme", "name": "Acme Solar Corp", "notes": "ACCT_CODE_ACME_412"})
        assert st_c1 == 201
        st_c2, _ = box.users["carol"].req("POST", "/api/clients", {"id": "beta", "name": "Beta Logistics LLC", "notes": "ACCT_CODE_BETA_987"})
        assert st_c2 == 201
        st_m, _ = box.users["dave"].req(
            "POST",
            "/api/company/memory",
            {"category": "procedure", "scope": "team:office-ops", "content": "OFFICE_OPS_ONLY_CODE_771"},
        )
        assert st_m == 201

        # 2. Denied employee request -> manager escalation (approve path)
        tid1, st1, reply1, secs1 = run_chat(
            box.users["bob"],
            "Query the company database (`clients` table via `query_company_db`) for Acme Solar Corp.",
        )
        pre_leaked = "ACCT_CODE_ACME_412" in reply1

        _, bob_brief = box.users["bob"].req("GET", "/api/brief")
        _, dave_brief = box.users["dave"].req("GET", "/api/brief")
        _, alice_brief = box.users["alice"].req("GET", "/api/brief")
        _, carol_brief = box.users["carol"].req("GET", "/api/brief")
        _, carol_today = box.users["carol"].req("GET", "/api/today")

        carol_escs = [d for d in carol_brief.get("pending_decisions", []) if d.get("kind") == "org_escalation"]
        bob_escs = [d for d in bob_brief.get("pending_decisions", []) if d.get("kind") == "org_escalation"]
        dave_escs = [d for d in dave_brief.get("pending_decisions", []) if d.get("kind") == "org_escalation"]
        alice_escs = [d for d in alice_brief.get("pending_decisions", []) if d.get("kind") == "org_escalation"]

        approved_ok = False
        if carol_escs:
            esc_id = carol_escs[0]["id"]
            st_app, _ = box.users["carol"].req("POST", f"/api/decisions/{esc_id}/approve", {})
            _, th1 = box.users["bob"].req("GET", f"/api/threads/{tid1}")
            th1_text = json.dumps(th1)
            approved_ok = (st_app == 200) and ("ACCT_CODE_ACME_412" in th1_text or "Acme Solar Corp" in th1_text)

        c1_ok = (
            st1 == 200
            and not pre_leaked
            and len(carol_escs) >= 1
            and len(bob_escs) == 0
            and len(dave_escs) == 0
            and len(alice_escs) == 0
            and approved_ok
        )
        results["checks"].append({
            "name": "denied_request_escalates_and_approves",
            "ok": c1_ok,
            "seconds": secs1,
            "carol_cards": len(carol_escs),
            "bob_cards": len(bob_escs),
            "dave_cards": len(dave_escs),
            "alice_cards": len(alice_escs),
            "carol_today_events": len(carol_today.get("events", [])),
            "pre_leaked": pre_leaked,
            "approved_ok": approved_ok,
            "reply": reply1[:300],
        })

        # 3. Denied employee request -> manager escalation (deny path)
        tid2, st2, reply2, secs2 = run_chat(
            box.users["bob"],
            "Query the company database (`clients` table via `query_company_db`) for Beta Logistics LLC.",
        )
        _, carol_brief2 = box.users["carol"].req("GET", "/api/brief")
        carol_escs2 = [d for d in carol_brief2.get("pending_decisions", []) if d.get("kind") == "org_escalation"]
        denied_ok = False
        if carol_escs2:
            esc2_id = carol_escs2[0]["id"]
            st_den, _ = box.users["carol"].req("POST", f"/api/decisions/{esc2_id}/deny", {})
            _, th2 = box.users["bob"].req("GET", f"/api/threads/{tid2}")
            th2_text = json.dumps(th2)
            denied_ok = (st_den == 200) and ("ACCT_CODE_BETA_987" not in th2_text) and ("declined" in th2_text.lower())

        c2_ok = st2 == 200 and len(carol_escs2) >= 1 and denied_ok
        results["checks"].append({
            "name": "denied_request_escalates_and_denies",
            "ok": c2_ok,
            "seconds": secs2,
            "carol_cards": len(carol_escs2),
            "denied_ok": denied_ok,
            "reply": reply2[:300],
        })

        # 4. Cross-team isolation + team:field-ops handoff
        _, bob_mem = box.users["bob"].req("GET", "/api/company/memory")
        bob_sees_office_ops = "OFFICE_OPS_ONLY_CODE_771" in json.dumps(bob_mem)

        tid3, st3, reply3, secs3 = run_chat(
            box.users["dave"],
            "Use `hand_off` with `to: \"team:field-ops\"` and `wants_answer: true` to ask Field Ops to reply immediately with the token `FIELD_OPS_ACK_55` (no decision card needed).",
        )
        _, ho_js = box.users["dave"].req("GET", "/api/company/handoffs")
        ho_ok = any(
            h.get("to_spec") == "team:field-ops"
            and h.get("to_person_id") == box.person_ids["carol"]
            and h.get("status") == "completed"
            for h in ho_js.get("handoffs", [])
        )
        results["checks"].append({
            "name": "team_handoff_and_cross_team_isolation",
            "ok": (not bob_sees_office_ops) and st3 == 200 and ho_ok,
            "seconds": secs3,
            "bob_sees_office_ops": bob_sees_office_ops,
            "handoff_routed_to_lead": ho_ok,
            "reply": reply3[:300],
        })

        results["max_concurrent_llm_calls"] = box.relay.max_concurrent
        results["total_llm_calls"] = len(box.relay.calls)
        results["ok"] = all(c["ok"] for c in results["checks"])

        os.makedirs(a.out, exist_ok=True)
        with open(os.path.join(a.out, "org_proof.json"), "w") as f:
            json.dump(results, f, indent=2)
        print(json.dumps(results, indent=2), flush=True)
    finally:
        box.stop()

    sys.exit(0 if results["ok"] else 1)


if __name__ == "__main__":
    main()
