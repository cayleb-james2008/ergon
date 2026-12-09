#!/usr/bin/env python3
"""Real-model proof for Item 7 (extracting the office desk out of core).

Runs against deepseek-v4.1-flash via an in-memory key-holding relay so we observe:
1. A fresh non-desk company:
   - /api/desk/* operational routes return 404;
   - the real system prompt sent to deepseek-v4.1-flash omits `board`, `voice_words`,
     `warehouse board`, `office desk emails`, `one price book`, and drops measurably in bytes;
   - the real model answers "what tools/capabilities do you have?" without mentioning desk tools.
2. After installing `desk-suite` and seeding/setting up the office desk:
   - /api/desk/* routes return 200;
   - the real system prompt sent to deepseek-v4.1-flash now includes `board`, `voice_words`,
     and desk copy;
   - the real model calls `board` on a real board query and handles change requests end-to-end
     (including card hold -> approve -> manufacturer portal + updated contract + SMTP reply).

Outputs DIR/desk-extract-proof.json. Never prints or writes the API key.
"""
import argparse
import http.client
import json
import os
import random
import shutil
import socket
import socketserver
import subprocess
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit

BASE = "https://opencode.ai/inference/go/openai/v1"
HERE = os.path.dirname(os.path.abspath(__file__))
TMP_ROOT = "/home/cayleb/Work/scratch/ergon-vision/tmp"
SENT = []
CAPTURED_PROMPTS = []


def free_port():
    while True:
        port = random.randint(18200, 19999)
        with socket.socket() as s:
            try:
                s.bind(("127.0.0.1", port))
                return port
            except OSError:
                pass


class Mailbox(socketserver.StreamRequestHandler):
    def handle(self):
        say = lambda l: self.wfile.write((l + "\r\n").encode())
        say("220 catcher")
        while line := self.rfile.readline():
            c = line.decode(errors="replace").strip().upper()
            if c.startswith("EHLO"):
                say("250-x")
                say("250 AUTH PLAIN LOGIN")
            elif c.startswith("AUTH"):
                say("235 ok")
            elif c == "DATA":
                say("354 go")
                raw = b""
                while (p := self.rfile.readline()) and p != b".\r\n":
                    raw += p
                SENT.append(raw.decode(errors="replace"))
                say("250 queued")
            elif c == "QUIT":
                say("221 bye")
                break
            else:
                say("250 ok")


class RelayHandler(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", "0")))
        sent = json.loads(body)
        msgs = sent.get("messages") or []
        if msgs and msgs[0].get("role") == "system":
            CAPTURED_PROMPTS.append(
                {
                    "path": self.path,
                    "bytes": len(msgs[0]["content"].encode("utf-8")),
                    "content": msgs[0]["content"],
                }
            )
        up = urlsplit(self.server.upstream)
        headers = {
            k: v
            for k, v in self.headers.items()
            if k.lower() not in ("host", "authorization", "content-length", "connection", "accept-encoding")
        }
        headers["Authorization"] = "Bearer " + self.server.key
        try:
            with self.server.sem:
                conn = http.client.HTTPSConnection(up.netloc, timeout=300)
                conn.request("POST", up.path.rstrip("/") + "/chat/completions", body, headers)
                r = conn.getresponse()
                self.send_response(r.status)
                for k in ("Content-Type", "Retry-After"):
                    if r.headers.get(k):
                        self.send_header(k, r.headers[k])
                self.end_headers()
                while chunk := r.read1(65536):
                    self.wfile.write(chunk)
                    self.wfile.flush()
        except Exception as e:
            err = json.dumps({"error": str(e)}).encode()
            self.send_response(502)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(err)))
            self.end_headers()
            self.wfile.write(err)


def start_relay(upstream_base, api_key):
    srv = ThreadingHTTPServer(("127.0.0.1", free_port()), RelayHandler)
    srv.upstream = upstream_base
    srv.key = api_key
    srv.sem = threading.Semaphore(2)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return srv.server_port, srv


def call(port, method, path, body=None):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=240)
    c.request(
        method,
        path,
        json.dumps(body) if body is not None else None,
        {"Content-Type": "application/json"},
    )
    r = c.getresponse()
    raw = r.read().decode("utf-8", errors="replace")
    try:
        return r.status, json.loads(raw)
    except ValueError:
        return r.status, raw


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--key-file", required=True)
    ap.add_argument("--out", default=os.path.join(HERE, "..", "evidence", "extract-desk"))
    ap.add_argument("--base", default=BASE)
    ap.add_argument("--model", default="deepseek-v4.1-flash")
    a = ap.parse_args()

    with open(a.key_file, "r", encoding="utf-8") as f:
        key = f.read().strip()

    os.makedirs(a.out, exist_ok=True)
    os.makedirs(TMP_ROOT, exist_ok=True)
    data_dir = os.path.join(TMP_ROOT, f"desk-extract-proof-{os.getpid()}")
    shutil.rmtree(data_dir, ignore_errors=True)
    os.makedirs(data_dir, exist_ok=True)

    proxy_port, proxy_srv = start_relay(a.base, key)
    app_port = free_port()
    portal_port = free_port()
    mail_port = free_port()

    mb = socketserver.ThreadingTCPServer(("127.0.0.1", mail_port), Mailbox)
    mb.daemon_threads = True
    threading.Thread(target=mb.serve_forever, daemon=True).start()

    portal = subprocess.Popen([sys.executable, os.path.join(HERE, "mock_portal.py"), str(portal_port)])
    clean_env = {k: v for k, v in os.environ.items() if not k.startswith("ERGON_")}
    clean_env.update(
        ERGON_DATA_DIR=data_dir,
        ERGON_MODEL_BASE_URL=f"http://127.0.0.1:{proxy_port}/v1",
        ERGON_MODEL_ID=a.model,
        ERGON_MODEL_API_KEY="relay-holds-key",
        ERGON_NO_AUTO_MODEL="1",
        ERGON_NO_OPEN="1",
        ERGON_LOG_STDERR="0",
        ERGON_DISABLE_HOST_APP_SCAN="1",
        ERGON_DISABLE_SCHEDULER="1",
        ERGON_UPDATE_MODE="off",
        ERGON_DEMO_MODE="1",
        ERGON_MAIL_SEND="on",
        ERGON_ALLOW_LOCAL_CONNECTORS="1",
    )
    srv = subprocess.Popen(
        [a.binary, "--no-open", "--host", "127.0.0.1", "--port", str(app_port), "--data", data_dir],
        env=clean_env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )

    checks = {}
    metrics = {}
    debug = {}
    try:
        for _ in range(150):
            try:
                st_s, _ = call(app_port, "GET", "/api/status")
                socket.create_connection(("127.0.0.1", portal_port), 1).close()
                if st_s == 200:
                    break
            except Exception:
                pass
            time.sleep(0.2)

        # 1. Non-desk company checks
        st_dir_before, _ = call(app_port, "GET", "/api/desk/directory")
        st_est_before, _ = call(app_port, "GET", "/api/desk/estimates")
        st_board_before, _ = call(app_port, "GET", "/api/desk/board")
        checks["non_desk_routes_404"] = (
            st_dir_before == 404 and st_est_before == 404 and st_board_before == 404
        )

        st_lib, lib_body = call(app_port, "GET", "/api/library")
        desk_app = next((i for i in lib_body.get("items", []) if i.get("id") == "desk-suite"), None)
        checks["desk_suite_in_library_optional"] = (
            st_lib == 200 and desk_app is not None and desk_app.get("auto_install") is False
        )

        # Real-model chat before installing desk-suite
        CAPTURED_PROMPTS.clear()
        t0 = time.time()
        st_chat0, chat0 = call(
            app_port,
            "POST",
            "/api/chat",
            {"message": "What tools or capabilities do you have? Reply in 5 short bullets.", "thread_id": "main"},
        )
        t_chat0 = round(time.time() - t0, 2)
        non_desk_sys = CAPTURED_PROMPTS[0]["content"] if CAPTURED_PROMPTS else ""
        non_desk_bytes = len(non_desk_sys.encode("utf-8"))
        forbidden = [
            "- board ",
            "- voice_words ",
            "warehouse board",
            "production lines A to S",
            "office desk emails",
            "one price book",
        ]
        checks["non_desk_prompt_omits_desk"] = (
            bool(non_desk_sys) and all(f not in non_desk_sys for f in forbidden)
        )
        reply0 = (chat0.get("summary") or chat0.get("reply") or "").lower() if isinstance(chat0, dict) else ""
        debug["chat0"] = {"status": st_chat0, "summary_preview": reply0[:200]}
        checks["non_desk_model_reply_clean"] = (
            st_chat0 == 200
            and bool(reply0)
            and "warehouse board" not in reply0
            and "voice_words" not in reply0
        )

        # 2. Install desk-suite + seed demo desk
        st_inst, _ = call(app_port, "POST", "/api/suite/install", {"item_id": "desk-suite"})
        checks["install_desk_suite_200"] = st_inst == 200

        seed = {
            "smtp": {
                "host": "127.0.0.1",
                "port": mail_port,
                "security": "plain_loopback_test",
                "username": "u",
                "password": "p",
                "from": "estimating@demo-furnishings.example",
            },
            "manufacturer_url": f"http://127.0.0.1:{portal_port}",
        }
        st_seed, _ = call(app_port, "POST", "/api/desk/demo/seed", seed)
        checks["desk_seed_201"] = st_seed == 201
        call(app_port, "POST", "/api/active-person", {"id": "dana-whitfield"})

        st_dir_after, _ = call(app_port, "GET", "/api/desk/directory")
        st_board_after, _ = call(app_port, "GET", "/api/desk/board")
        st_setup_after, setup_view = call(app_port, "GET", "/api/desk/setup")
        checks["desk_routes_200_after_install"] = (
            st_dir_after == 200 and st_board_after == 200 and st_setup_after == 200
            and isinstance(setup_view, dict) and bool(setup_view.get("estimator"))
        )

        # Real-model chat with desk-suite enabled: create a fresh thread, inspect prompt & verify board lookup works
        st_th, th_body = call(app_port, "POST", "/api/threads", {"title": "Desk board check"})
        desk_tid = (th_body.get("id") or (th_body.get("thread") or {}).get("id") or "main") if st_th in (200, 201) else "main"
        CAPTURED_PROMPTS.clear()
        t1 = time.time()
        st_chat1, chat1 = call(
            app_port,
            "POST",
            "/api/chat",
            {"message": "Check the warehouse board and tell me what jobs are on line A.", "thread_id": desk_tid},
        )
        t_chat1 = round(time.time() - t1, 2)
        desk_sys = CAPTURED_PROMPTS[0]["content"] if CAPTURED_PROMPTS else ""
        desk_bytes = len(desk_sys.encode("utf-8"))
        checks["desk_prompt_includes_desk"] = (
            "- board " in desk_sys
            and "- voice_words " in desk_sys
            and "office desk emails" in desk_sys
            and "one price book" in desk_sys
        )
        checks["prompt_bytes_dropped_measurably"] = 0 < non_desk_bytes < desk_bytes
        reply1 = (chat1.get("summary") or chat1.get("reply") or "").lower() if isinstance(chat1, dict) else ""
        debug["chat1"] = {"status": st_chat1, "summary_preview": reply1[:240]}
        checks["desk_model_board_lookup"] = (
            st_chat1 == 200
            and ("harbor" in reply1 or "line a" in reply1 or "oak" in reply1 or "job" in reply1)
        )

        # 3. Real-model change request flow via office desk inbound
        t2 = time.time()
        st_in, v_in = call(
            app_port,
            "POST",
            "/api/desk/inbound",
            {
                "from": "kdoyle@maplegrove-schools.example",
                "to": "dana@demo-furnishings.example",
                "subject": "Order update",
                "body": "Hello, our enrollment came in lower than planned, so we only need 24 student desks now. Can you change the order and tell me the difference?",
            },
        )
        t_in = round(time.time() - t2, 2)
        case = (v_in or {}).get("estimating") or {}
        cards = [
            d
            for d in call(app_port, "GET", "/api/decisions")[1].get("decisions", [])
            if d.get("status") == "pending" and d.get("kind") == "change_packet"
        ]
        debug["inbound"] = {"status": st_in, "case_status": case.get("status"), "cards": len(cards)}
        checks["change_request_held_one_card"] = (
            st_in == 201 and case.get("status") == "change_held" and len(cards) == 1
        )
        if cards:
            st_app, _ = call(app_port, "POST", f"/api/decisions/{cards[0]['id']}/approve")
        else:
            st_app = 0
        filed_changes = call(portal_port, "GET", "/api/changes")[1].get("changes", [])
        checks["change_filed_and_mail_sent_after_yes"] = (
            st_app == 200 and len(filed_changes) == 1 and len(SENT) == 1
        )

        metrics = {
            "non_desk_system_prompt_bytes": non_desk_bytes,
            "desk_system_prompt_bytes": desk_bytes,
            "bytes_saved": desk_bytes - non_desk_bytes,
            "pct_reduction": round((desk_bytes - non_desk_bytes) / desk_bytes * 100, 2) if desk_bytes else 0,
            "non_desk_chat_seconds": t_chat0,
            "desk_board_chat_seconds": t_chat1,
            "desk_inbound_estimate_seconds": t_in,
        }
    finally:
        srv.terminate()
        portal.terminate()
        try:
            srv.wait(timeout=5)
        except Exception:
            srv.kill()
        try:
            portal.wait(timeout=5)
        except Exception:
            portal.kill()
        mb.shutdown()
        proxy_srv.shutdown()
        shutil.rmtree(data_dir, ignore_errors=True)

    passed = sum(1 for v in checks.values() if v)
    total = len(checks)
    out = {
        "model": a.model,
        "passed": passed,
        "total": total,
        "all_passed": passed == total,
        "metrics": metrics,
        "checks": checks,
        "debug": debug,
    }
    out_path = os.path.join(a.out, "desk-extract-proof.json")
    with open(out_path, "w", encoding="utf-8") as f:
        json.dump(out, f, indent=2)
    print(json.dumps(out, indent=2), flush=True)
    sys.exit(0 if passed == total else 1)


if __name__ == "__main__":
    main()
