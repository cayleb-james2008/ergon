#!/usr/bin/env python3
"""Ergon load + endurance test: a scripted mock model, a fresh data dir, N employees.

  python3 scripts/loadtest.py BINARY [--users 25] [--minutes 5]            # normal working day
  python3 scripts/loadtest.py BINARY --users 500 --workers 6               # same, the people spread over 6 generator processes
  python3 scripts/loadtest.py BINARY --month [--runs-per-person 880] [--max-minutes 40]
  python3 scripts/loadtest.py BINARY --crash [--kills 5]                   # kill -9 + restart + verify
  python3 scripts/loadtest.py BINARY --disk-full                           # tiny tmpfs data dir (root)
  common: --out results.json --data DIR --model-latency 0.3,1.5 --think 2,8 --sample-secs 10 --keep
Each employee signs in, holds /api/runs/stream, loads what the UI loads on open, chats
(the mock model drives real write_file / delete_file steps), answers approvals, lists
files and posts desk mail. The admin polls Box Health and the company page. Prints a
table and writes JSON: per-endpoint p50/p95/p99, runs/min, RSS/threads/fds, disk growth.
"""
import argparse, http.client, json, os, random, re, shutil, signal, socket, subprocess
import sys, tempfile, threading, time, urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PASSWORD = "Loadtest-Passphrase-2026!"
SETUP_CODE = "loadtest-setup-code"
DUTIES = ["invoice", "install", "estimate", "freight", "proposal", "warehouse", "billing", "crew",
          "quote", "delivery window", "payment", "punch list", "shipment", "contract", "site visit"]

# ---------------------------------------------------------------- mock model
MODEL = {"latency": (0.3, 1.5), "limit": 0, "recent": [], "refused": 0, "calls": 0, "tool_calls": 0, "other": 0, "in_chars": 0, "system_chars": 0,
         "last_request": None, "lock": threading.Lock()}
TAG = re.compile(r"LT#(\d+) (write|delete|ask) (\S+)")


def model_reply(messages):
    """One JSON object per reply: the protocol in src/lib.rs (tool call or done)."""
    at, m = None, None
    for i, msg in enumerate(messages):
        c = msg.get("content")
        text = c if isinstance(c, str) else json.dumps(c)
        if msg.get("role") == "user" and (hit := TAG.search(text)):
            at, m = i, hit
    if m is None:  # background helpers (titles, synthesis, ...): answer politely, finish
        with MODEL["lock"]:
            MODEL["other"] += 1
        return {"done": True, "summary": "Nothing to do."}
    step = sum(1 for msg in messages[at + 1:] if msg.get("role") == "assistant")
    n, kind, path = m.groups()
    if step == 0:
        with MODEL["lock"]:
            MODEL["tool_calls"] += 1
        if kind == "delete":
            return {"tool": "delete_file", "args": {"path": path}}
        if kind == "ask":
            return {"tool": "flag_decision", "args": {"summary": f"Should I send the quote for {path} today?"}}
        body = f"# Note {n}\n\n" + "Customer asked about the schedule. " * random.randint(5, 60)
        return {"tool": "write_file", "args": {"path": path, "content": body}}
    return {"done": True, "summary": f"Task {n}: {kind} {path} handled."}


class ModelHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def do_GET(self):  # /v1/models probes
        self._send(200, "application/json", json.dumps({"data": [{"id": "mock"}]}).encode())

    def do_POST(self):
        req = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        if not self.path.rstrip("/").endswith("chat/completions"):
            return self._send(404, "application/json", b'{"error":"not found"}')
        msgs = req.get("messages", [])
        with MODEL["lock"]:
            now = time.time()  # --model-limit N: more than N calls in any second gets "slow down"
            MODEL["recent"] = [t for t in MODEL["recent"] if now - t < 1]
            if MODEL["limit"] and len(MODEL["recent"]) >= MODEL["limit"]:
                MODEL["refused"] += 1
                refuse = True
            else:
                MODEL["recent"].append(now)
                refuse = False
        if refuse:
            self.send_response(429)
            self.send_header("Retry-After", "1")
            self.send_header("Content-Length", "2")
            self.end_headers()
            self.wfile.write(b"{}")
            return
        with MODEL["lock"]:
            MODEL["calls"] += 1
            MODEL["in_chars"] += sum(len(str(m.get("content", ""))) for m in msgs)
            MODEL["system_chars"] += sum(len(str(m.get("content", ""))) for m in msgs if m.get("role") == "system")
            MODEL["last_request"] = req
        lo, hi = MODEL["latency"]
        if hi > 0:
            time.sleep(random.uniform(lo, hi))
        content = json.dumps(model_reply(req.get("messages", [])))
        usage = {"prompt_tokens": 900, "completion_tokens": 60, "total_tokens": 960}
        if req.get("stream"):
            parts = [content[i:i + 40] for i in range(0, len(content), 40)]
            frames = [{"choices": [{"index": 0, "delta": {"content": p}}]} for p in parts]
            frames.append({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}], "usage": usage})
            body = "".join(f"data: {json.dumps(f)}\n\n" for f in frames) + "data: [DONE]\n\n"
            return self._send(200, "text/event-stream", body.encode())
        out = {"id": "cmpl-1", "model": "mock", "usage": usage,
               "choices": [{"index": 0, "finish_reason": "stop", "message": {"role": "assistant", "content": content}}]}
        self._send(200, "application/json", json.dumps(out).encode())

    def _send(self, code, ctype, body):
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def start_model():
    srv = ThreadingHTTPServer(("127.0.0.1", 0), ModelHandler)
    srv.daemon_threads = True
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return srv.server_address[1]

# ---------------------------------------------------------------- stats


def pct(xs, p):
    if not xs:
        return 0.0
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(round(p / 100 * (len(xs) - 1))))]


class Stats:
    def __init__(self, name):
        self.name, self.lock, self.t0 = name, threading.Lock(), time.time()
        self.lat, self.err, self.samples, self.runs = {}, {}, {}, []

    def add(self, ep, ms, ok, detail=""):
        with self.lock:
            self.lat.setdefault(ep, []).append(ms)
            if not ok:
                self.err[ep] = self.err.get(ep, 0) + 1
                s = self.samples.setdefault(ep, {})
                s[detail[:200]] = s.get(detail[:200], 0) + 1

    def gap(self, secs):  # longest silence on any held SSE stream (heartbeat is every 5s when idle)
        with self.lock:
            self.max_gap = max(getattr(self, "max_gap", 0.0), secs)

    def run_done(self):
        with self.lock:
            self.runs.append(time.time())
            RUN_TIMES.append(self.runs[-1])

    def dump(self):  # raw numbers, so several generator processes can be merged exactly
        with self.lock:
            return {"lat": self.lat, "err": self.err, "samples": self.samples, "runs": self.runs,
                    "gap": getattr(self, "max_gap", 0.0), "secs": time.time() - self.t0}

    def load(self, d):
        for ep, v in d["lat"].items():
            self.lat.setdefault(ep, []).extend(v)
        for ep, n in d["err"].items():
            self.err[ep] = self.err.get(ep, 0) + n
        for ep, sm in d["samples"].items():
            mine = self.samples.setdefault(ep, {})
            for k, n in sm.items():
                mine[k] = mine.get(k, 0) + n
        self.runs.extend(d["runs"])
        self.max_gap = max(getattr(self, "max_gap", 0.0), d["gap"])
        self.t0 = min(self.t0, time.time() - d["secs"])

    def summary(self):
        mins = max((time.time() - self.t0) / 60, 1e-9)
        eps = {ep: {"count": len(v), "errors": self.err.get(ep, 0), "p50_ms": round(pct(v, 50), 1),
                    "p95_ms": round(pct(v, 95), 1), "p99_ms": round(pct(v, 99), 1), "max_ms": round(max(v), 1)}
               for ep, v in sorted(self.lat.items())}
        return {"phase": self.name, "minutes": round(mins, 2), "runs_completed": len(self.runs),
                "runs_per_min": round(len(self.runs) / mins, 1),
                "sse_max_silence_secs": round(getattr(self, "max_gap", 0.0), 1), "endpoints": eps,
                "error_samples": {ep: dict(sorted(s.items(), key=lambda kv: -kv[1])[:5]) for ep, s in self.samples.items()}}


def print_table(s):
    print(f"\n== {s['phase']}: {s['minutes']} min, {s['runs_completed']} runs finished, {s['runs_per_min']} runs/min, "
          f"longest SSE silence {s['sse_max_silence_secs']}s")
    print(f"{'endpoint':46} {'count':>7} {'err':>5} {'p50':>8} {'p95':>8} {'p99':>8} {'max':>8}")
    for ep, e in s["endpoints"].items():
        print(f"{ep[:46]:46} {e['count']:>7} {e['errors']:>5} {e['p50_ms']:>8} {e['p95_ms']:>8} {e['p99_ms']:>8} {e['max_ms']:>8}")
    for ep, samples in s["error_samples"].items():
        for msg, n in samples.items():
            print(f"  ! {ep}: {n}x {msg}")


RUN_TIMES = []
ID_SEG = re.compile(r"^(?=.*\d)[\w.-]{8,}$")


def endpoint(method, path):
    path = path.split("?")[0]
    return method + " " + "/".join(":id" if ID_SEG.match(p) and not p.startswith("v1") else p for p in path.split("/"))

# ---------------------------------------------------------------- HTTP client


class Client:
    """One browser tab: a keep-alive connection, a session cookie, timed requests."""

    def __init__(self, box, stats):
        self.box, self.stats, self.cookie, self.conn = box, stats, None, None

    def req(self, method, path, body=None, timeout=180, label=None):
        ep = label or endpoint(method, path)
        headers = {"Accept": "application/json"}
        data = None
        if body is not None:
            data, headers["Content-Type"] = json.dumps(body).encode(), "application/json"
        if self.cookie:
            headers["Cookie"] = self.cookie
        t0 = time.time()
        for attempt in (0, 1):
            reused = self.conn is not None
            try:
                if self.conn is None:
                    self.conn = http.client.HTTPConnection("127.0.0.1", self.box.port, timeout=timeout)
                self.conn.timeout = timeout
                if self.conn.sock:
                    self.conn.sock.settimeout(timeout)
                self.conn.request(method, path, data, headers)
                r = self.conn.getresponse()
                raw = r.read()
                if r.getheader("Connection", "").lower() == "close":
                    self.close()
                break
            except (http.client.RemoteDisconnected, BrokenPipeError, ConnectionResetError) as e:
                self.close()
                if reused and attempt == 0:  # server closed an idle keep-alive socket
                    continue
                return self._fail(ep, t0, f"{type(e).__name__}")
            except (OSError, http.client.HTTPException) as e:
                self.close()
                return self._fail(ep, t0, f"{type(e).__name__}: {e}")
        ms = (time.time() - t0) * 1000
        if sc := r.getheader("Set-Cookie"):
            self.cookie = sc.split(";")[0]
        try:
            js = json.loads(raw) if raw else {}
        except ValueError:
            js = {"_raw": raw[:200].decode("utf-8", "replace")}
        ok = 200 <= r.status < 300
        err = "" if ok else f"{r.status} {str(js.get('error', js) if isinstance(js, dict) else js)[:160]}"
        if self.stats:
            self.stats.add(ep, ms, ok, err)
        return r.status, js

    def _fail(self, ep, t0, msg):
        if self.stats:
            self.stats.add(ep, (time.time() - t0) * 1000, False, ("[server down] " if self.box.down else "") + msg)
        return 0, {"error": msg}

    def close(self):
        if self.conn:
            self.conn.close()
        self.conn = None

# ---------------------------------------------------------------- the box (server process + sampler)


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def walk_sizes(root):
    out = {}
    for d, _, files in os.walk(root):
        for f in files:
            p = os.path.join(d, f)
            try:
                out[os.path.relpath(p, root)] = os.path.getsize(p)
            except OSError:
                pass
    return out


def proc_status(pid):
    out = {}
    try:
        for line in open(f"/proc/{pid}/status"):
            k, _, v = line.partition(":")
            if k in ("VmRSS", "VmHWM", "Threads"):
                out[k] = int(v.split()[0])
        out["fds"] = len(os.listdir(f"/proc/{pid}/fd"))
        f = open(f"/proc/{pid}/stat").read().rsplit(")", 1)[1].split()
        out["cpu_secs"] = round((int(f[11]) + int(f[12])) / os.sysconf("SC_CLK_TCK"), 1)
    except OSError:
        pass
    return out


class Box:
    def __init__(self, binary, data, model_port, log):
        self.binary, self.data, self.port, self.log = binary, data, free_port(), log
        self.proc, self.down, self.samples, self.restarts = None, True, [], []
        self.env = dict(os.environ, ERGON_DATA_DIR=data, ERGON_MODEL_BASE_URL=f"http://127.0.0.1:{model_port}/v1",
                        ERGON_MODEL_ID="mock", ERGON_MODEL_API_KEY="sk-loadtest", ERGON_SETUP_CODE=SETUP_CODE,
                        ERGON_DEMO_MODE="1", ERGON_NO_AUTO_MODEL="1", ERGON_LOG_STDERR="0")

    def start(self, wait=60):
        logf = open(self.log, "ab")
        self.proc = subprocess.Popen([self.binary, "--no-open", "--host", "127.0.0.1", "--port", str(self.port), "--data", self.data],
                                     env=self.env, stdout=logf, stderr=logf, start_new_session=True)
        t0 = time.time()
        while time.time() - t0 < wait:
            if self.proc.poll() is not None:
                raise SystemExit(f"server exited with {self.proc.returncode}; see {self.log}")
            try:
                c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=2)
                c.request("GET", "/api/health")
                if c.getresponse().status == 200:
                    self.down = False
                    return time.time() - t0
            except OSError:
                pass
            time.sleep(0.1)
        raise SystemExit(f"server did not answer /api/health within {wait}s; see {self.log}")

    def kill9(self):
        self.down = True
        os.kill(self.proc.pid, signal.SIGKILL)
        self.proc.wait()

    def stop(self):
        if self.proc and self.proc.poll() is None:
            self.down = True
            self.proc.send_signal(signal.SIGTERM)
            try:
                self.proc.wait(30)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait()

    def sample(self):
        sizes = walk_sizes(self.data)
        s = {"t": round(time.time(), 1), "pid": self.proc.pid, **proc_status(self.proc.pid),
             "data_bytes": sum(sizes.values()), "data_files": len(sizes)}
        self.samples.append(s)
        return s, sizes

    def sampler(self, every, stop):
        while not stop.wait(every):
            if not self.down:
                s, _ = self.sample()
                print(f"  [sample] rss={s.get('VmRSS', 0)//1024}MB hwm={s.get('VmHWM', 0)//1024}MB threads={s.get('Threads')} "
                      f"fds={s.get('fds')} cpu={s.get('cpu_secs')}s data={s['data_bytes']/1e6:.1f}MB/{s['data_files']} files", flush=True)


def largest(sizes, n=10):
    return [{"file": f, "bytes": b} for f, b in sorted(sizes.items(), key=lambda kv: -kv[1])[:n]]


def growth(before, after, n=10):
    keys = set(before) | set(after)
    d = sorted(((after.get(k, 0) - before.get(k, 0), k) for k in keys), reverse=True)[:n]
    return [{"file": k, "before": before.get(k, 0), "after": after.get(k, 0), "grew": g} for g, k in d if g > 0]

# ---------------------------------------------------------------- people


class Employee:
    seq = 0
    seq_lock = threading.Lock()

    def __init__(self, box, username, stats, args):
        self.box, self.username, self.args = box, username, args
        self.c = Client(box, stats)
        self.thread_id, self.files, self.finished, self.cv = "main", [], {}, threading.Condition()
        self.folders = []  # scratch folders: deleting a folder parks a decision (src/tools.rs delete_file)
        self.runs, self.acked, self.decided, self.sse_stop = 0, [], [], threading.Event()

    def set_stats(self, stats):
        self.c.stats = stats

    def login(self):
        st, js = self.c.req("POST", "/api/auth/login", {"username": self.username, "password": PASSWORD})
        return st == 200

    def open_ui(self):  # what useErgonState.loadBootstrap + Today do on open
        self.c.req("GET", "/api/auth/me")
        self.c.req("GET", "/api/health")
        self.c.req("GET", "/api/status")
        st, b = self.c.req("GET", "/api/session/bootstrap")
        if st == 200 and isinstance(b.get("main_thread"), dict):
            self.thread_id = b["main_thread"].get("id") or "main"
        self.c.req("GET", "/api/brief")

    # --- SSE: one held /api/runs/stream per employee, reconnecting like EventSource
    def sse_loop(self):
        """Like EventSource: no read timeout, reconnect after 1s with Last-Event-ID."""
        last_id = None
        while not self.sse_stop.is_set():
            if self.box.down:
                time.sleep(0.5)
                continue
            t0 = time.time()
            try:
                conn = http.client.HTTPConnection("127.0.0.1", self.box.port)  # no timeout, like a browser
                h = {"Accept": "text/event-stream", "Cookie": self.c.cookie or ""}
                if last_id and not self.args.no_last_event_id:
                    h["Last-Event-ID"] = last_id
                conn.request("GET", "/api/runs/stream", headers=h)
                r = conn.getresponse()
                self.c.stats.add("SSE connect /api/runs/stream", (time.time() - t0) * 1000, r.status == 200, f"{r.status}")
                if r.status != 200:
                    time.sleep(3)
                    continue
                event, seen = None, time.time()
                while not self.sse_stop.is_set():
                    line = r.fp.readline()
                    if not line:
                        break
                    now = time.time()
                    self.c.stats.gap(now - seen)
                    seen = now
                    line = line.decode("utf-8", "replace").rstrip("\n")
                    if line.startswith("id:"):
                        last_id = line[3:].strip()
                    elif line.startswith("event:"):
                        event = line[6:].strip()
                    elif line.startswith("data:") and event == "run_finished":
                        try:
                            d = json.loads(line[5:])
                        except ValueError:
                            continue
                        with self.cv:
                            self.finished[d.get("thread_id", "")] = self.finished.get(d.get("thread_id", ""), 0) + 1
                            self.cv.notify_all()
                conn.close()
            except OSError as e:
                if not self.box.down and not self.sse_stop.is_set():
                    self.c.stats.add("SSE stream dropped", (time.time() - t0) * 1000, False, type(e).__name__)
            time.sleep(1)

    def chat(self, kind="write"):
        """write: a note. delete: a note (deleted at once, Undo) or a scratch folder (parks an approval).
        ask: flag_decision (a question for the person)."""
        with Employee.seq_lock:
            Employee.seq += 1
            n = Employee.seq
        folder = False
        if kind == "delete" and self.folders and random.random() < 0.5:
            path, folder = self.folders.pop(0), True
        elif kind == "delete" and self.files:
            path = self.files.pop(random.randrange(len(self.files)))
        elif kind == "ask":
            path = f"job-{n}"
        elif random.random() < 0.1:
            kind, path, folder = "write", f"scratch/{self.username}-{n}/draft.md", True
        else:
            kind, path = "write", f"notes/{self.username}-{n}.md"
        msg = f"Please {kind} the note. LT#{n} {kind} {path}"
        with self.cv:
            before = self.finished.get(self.thread_id, 0)
        t0 = time.time()
        st, js = self.c.req("POST", "/api/chat", {"thread_id": self.thread_id, "message": msg}, timeout=600)
        if st != 200:
            return None
        if kind == "write":
            (self.folders if folder else self.files).append(path.rsplit("/", 1)[0] if folder else path)
        self.acked.append({"thread": self.thread_id, "marker": f"LT#{n} ", "path": path, "kind": kind})
        with self.cv:  # the UI waits for run_finished on its stream
            ok = self.cv.wait_for(lambda: self.finished.get(self.thread_id, 0) > before, timeout=30)
        self.c.stats.add("RUN chat->run_finished (e2e)", (time.time() - t0) * 1000, ok, "" if ok else "no run_finished on SSE within 30s of 200")
        self.c.stats.run_done()
        self.runs += 1
        return js

    def answer_decisions(self, approve_p=0.7):
        st, js = self.c.req("GET", "/api/decisions")
        for d in (js.get("decisions") or []) if st == 200 else []:
            if d.get("status", "pending") != "pending":
                continue
            yes = random.random() < approve_p
            st2, _ = self.c.req("POST", f"/api/decisions/{d['id']}/{'approve' if yes else 'deny'}")
            if st2 == 200:
                self.decided.append({"id": d["id"], "approved": yes})

    def post_mail(self):
        duty = random.choice(DUTIES)
        self.c.req("POST", "/api/desk/inbound", {"from": "customer@client.example", "to": "office@company.example",
                                                 "subject": f"Question about the {duty}", "body": f"Hi, can someone look at the {duty} for our project? Thanks."})

    def day_tick(self, stop, think):
        """One normal-day action, weighted like a person at a desk."""
        r = random.random()
        if r < 0.45:
            r2 = random.random()
            self.chat("delete" if r2 < 0.12 else "ask" if r2 < 0.18 else "write")
            self.c.req("GET", "/api/session/bootstrap")  # the UI reloads after run_finished
            self.answer_decisions()
        elif r < 0.65:
            self.c.req("GET", "/api/brief")  # Today polls every 15s
        elif r < 0.78:
            self.c.req("GET", "/api/files")
        elif r < 0.86:
            self.answer_decisions()
        elif r < 0.92:
            self.c.req("GET", f"/api/threads/{self.thread_id}")
        elif r < 0.96:
            self.post_mail()
        else:
            self.c.req("GET", "/api/desk/directory")
        stop.wait(random.uniform(*think))


def admin_loop(c, stop, watch_every=10, company_every=30):
    last_company = 0
    while not stop.is_set():
        c.req("GET", "/api/management/watch")
        if time.time() - last_company > company_every:
            last_company = time.time()
            for p in ("/api/management/nodes", "/api/management/tickets", "/api/management/audit", "/api/management/promotions",
                      "/api/management/swarms", "/api/management/security", "/api/management/growth", "/api/management/economics",
                      "/api/signals/rules", "/api/team-agents", "/api/management/readiness", "/api/management/evals"):
                c.req("GET", p)
        stop.wait(watch_every)

# ---------------------------------------------------------------- setup


def setup_company(box, n_users, stats):
    admin = Client(box, stats)
    st, js = admin.req("POST", "/api/auth/setup", {"username": "admin", "password": PASSWORD, "display_name": "Ada Admin",
                                                    "email": "admin@company.example", "setup_code": SETUP_CODE})
    if st not in (200, 201):
        raise SystemExit(f"admin setup failed: {st} {js}")
    roles = ["member", "pm", "ae", "office", "installer"]
    directory = []
    for i in range(n_users):
        u = f"emp{i:02d}"
        st, js = admin.req("POST", "/api/auth/users", {"username": u, "password": PASSWORD, "role": roles[i % len(roles)],
                                                        "display_name": f"Employee {i:02d}", "email": f"{u}@company.example"})
        if st != 201:
            raise SystemExit(f"create {u} failed: {st} {js}")
        pid = js["user"]["person_id"]
        directory.append({"id": pid, "name": f"Employee {i:02d}", "role": roles[i % len(roles)], "email": f"{u}@company.example",
                          "area": "", "duties": [DUTIES[i % len(DUTIES)]]})
    # The mail directory: the IT joiner flow (src/it_desk.rs apply_joiner) appends each new person to
    # company/desk/directory.json; there is no HTTP route for it, so the harness writes the same entries.
    d = os.path.join(box.data, "company", "desk")
    os.makedirs(d, exist_ok=True)
    with open(os.path.join(d, "directory.json"), "w") as f:
        json.dump(directory, f)
    return admin


def run_phase(name, employees, admin, box, secs, tick, args, raw=False):
    stats = Stats(name)
    for e in employees:
        e.set_stats(stats)
    if admin:
        admin.stats = stats
    stop = threading.Event()
    def work(e):
        while not stop.is_set():
            tick(e, stop)
    threads = [threading.Thread(target=work, args=(e,), daemon=True) for e in employees]
    if admin:
        threads.append(threading.Thread(target=admin_loop, args=(admin, stop), daemon=True))
    for t in threads:
        t.start()
    t0 = time.time()
    while time.time() - t0 < secs and not (args.month and name == "month-fill" and all(e.runs >= args.runs_per_person for e in employees)):
        time.sleep(1)
    stop.set()
    for t in threads:
        t.join(timeout=620)
    return stats if raw else stats.summary()

# ---------------------------------------------------------------- verification (crash / disk-full)


def check_json(data):
    bad = []
    for f in walk_sizes(data):
        if f.endswith(".json"):
            try:
                json.load(open(os.path.join(data, f), "rb"))
            except (ValueError, OSError) as e:
                bad.append({"file": f, "error": str(e)[:160]})
    return bad


def temp_files(data):
    return {f: b for f, b in walk_sizes(data).items() if f.endswith(".tmp") or ".ergon-" in f or f.endswith("~")}


def verify_acked(employees, box):
    lost = []
    for e in employees:
        v = Client(box, None)
        v.cookie = e.c.cookie
        threads = {}
        for a in e.acked:
            if a["thread"] not in threads:
                st, js = v.req("GET", f"/api/threads/{a['thread']}")
                threads[a["thread"]] = json.dumps(js) if st == 200 else ""
            if a["marker"] not in threads[a["thread"]]:
                lost.append({"user": e.username, "what": "chat message acked 200 missing from thread", **a})
        for a in e.acked:
            if a["kind"] == "write" and a["path"] in e.files:
                st, js = v.req("GET", "/api/files/content?path=" + urllib.parse.quote(a["path"]))
                if st != 200:
                    lost.append({"user": e.username, "what": f"file written by acked run unreadable ({st})", **a})
        st, js = v.req("GET", "/api/decisions")
        by_id = {d.get("id"): d for d in js.get("decisions", [])} if st == 200 else {}
        for d in e.decided:
            got = by_id.get(d["id"])
            want = "approved" if d["approved"] else "denied"
            if not got or got.get("status") not in (want, "done", "executed", "applied") and want not in json.dumps(got):
                lost.append({"user": e.username, "what": f"decision answered 200 ({want}) not persisted", "id": d["id"],
                             "found": (got or {}).get("status")})
    return lost

# ---------------------------------------------------------------- main


def worker_main(args):
    """One generator process of a --workers run: logs in its slice of the people on the parent's box and
    works a normal day, then writes its raw numbers to --out for the parent to merge."""
    random.seed(args.seed)
    think = tuple(map(float, args.think.split(",")))
    box = argparse.Namespace(port=args.worker_port, down=False)
    Employee.seq = args.first * 100000  # markers stay unique across processes
    setup = Stats("setup")
    employees = [Employee(box, f"emp{i:02d}", setup, args) for i in range(args.first, args.first + args.count)]
    for e in employees:
        if not e.login():
            raise SystemExit(f"login failed for {e.username}")
        e.open_ui()
        threading.Thread(target=e.sse_loop, daemon=True).start()
    stats = run_phase("normal day", employees, None, box, args.minutes * 60, lambda e, stop: e.day_tick(stop, think), args, raw=True)
    for e in employees:
        e.sse_stop.set()
    with open(args.out, "w") as f:
        json.dump(stats.dump(), f)


def run_workers(args, binary, box, admin, data):
    """A normal day with the people spread over several generator processes (one Python process tops out well before 500)."""
    stats = Stats("normal day")
    admin.stats = stats
    per = -(-args.users // args.workers)
    procs = []
    for w in range(args.workers):
        first, count = w * per, min(per, args.users - w * per)
        if count > 0:
            out = f"{data}.worker{w}.json"
            cmd = [sys.executable, os.path.abspath(__file__), binary, "--worker-port", str(box.port), "--first", str(first), "--count", str(count),
                   "--minutes", str(args.minutes), "--think", args.think, "--seed", str(w + 1), "--out", out]
            procs.append((subprocess.Popen(cmd), out))
    stop = threading.Event()
    threading.Thread(target=admin_loop, args=(admin, stop), daemon=True).start()
    for p, _ in procs:
        p.wait()
    stop.set()
    for p, out in procs:
        if p.returncode != 0:
            raise SystemExit(f"a generator process failed (exit {p.returncode})")
        stats.load(json.load(open(out)))
        os.remove(out)
    return stats.summary()


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("binary")
    ap.add_argument("--users", type=int, default=25)
    ap.add_argument("--minutes", type=float, default=5)
    ap.add_argument("--think", default="2,8", help="seconds between actions, min,max")
    ap.add_argument("--model-latency", default="0.3,1.5", help="mock model seconds, min,max")
    ap.add_argument("--model-limit", type=int, default=0, help="mock model refuses (429) beyond this many calls per second")
    ap.add_argument("--sample-secs", type=float, default=10)
    ap.add_argument("--data", help="data dir (default: fresh temp dir)")
    ap.add_argument("--out", help="write JSON results here")
    ap.add_argument("--keep", action="store_true", help="keep the data dir")
    ap.add_argument("--month", action="store_true")
    ap.add_argument("--runs-per-person", type=int, default=880)
    ap.add_argument("--max-minutes", type=float, default=40, help="month mode: cap on the fill phase")
    ap.add_argument("--measure-minutes", type=float, default=2, help="month mode: normal-load window before and after")
    ap.add_argument("--crash", action="store_true")
    ap.add_argument("--kills", type=int, default=5)
    ap.add_argument("--disk-full", action="store_true")
    ap.add_argument("--no-last-event-id", action="store_true", help="reconnect SSE without Last-Event-ID (browsers send it)")
    ap.add_argument("--workers", type=int, default=0, help="normal day only: spread the people over this many generator processes")
    for hidden in ("--worker-port", "--first", "--count", "--seed"):  # set by --workers for its child processes
        ap.add_argument(hidden, type=int, default=0, help=argparse.SUPPRESS)
    args = ap.parse_args()
    if args.worker_port:
        return worker_main(args)
    think = tuple(map(float, args.think.split(",")))
    MODEL["latency"] = tuple(map(float, args.model_latency.split(",")))
    MODEL["limit"] = args.model_limit
    binary = os.path.abspath(args.binary)

    mnt = None
    if args.disk_full:
        mnt = tempfile.mkdtemp(prefix="ergon-tmpfs-")
        if subprocess.run(["mount", "-t", "tmpfs", "-o", "size=50m", "tmpfs", mnt]).returncode != 0:
            raise SystemExit("--disk-full needs root to mount a 50 MB tmpfs; skipped")
        data = os.path.join(mnt, "data")
    else:
        data = os.path.abspath(args.data or tempfile.mkdtemp(prefix="ergon-load-"))
    os.makedirs(data, exist_ok=True)
    log = os.path.join(os.path.dirname(data.rstrip("/")) if not mnt else tempfile.gettempdir(), f"ergon-load-{os.getpid()}.log")
    box = Box(binary, data, start_model(), log)
    result = {"binary": binary, "data_dir": data, "server_log": log, "args": vars(args)}
    print(f"server {binary} on :{box.port}, data {data}, log {log}", flush=True)
    result["startup_secs"] = round(box.start(), 2)
    setup_stats = Stats("setup")
    admin = setup_company(box, args.users, setup_stats)
    employees = [Employee(box, f"emp{i:02d}", setup_stats, args) for i in range(0 if args.workers > 1 else args.users)]
    for e in employees:
        if not e.login():
            raise SystemExit(f"login failed for {e.username}")
        e.open_ui()
        threading.Thread(target=e.sse_loop, daemon=True).start()
    result["setup"] = setup_stats.summary()
    print_table(result["setup"])
    stop_sampler = threading.Event()
    threading.Thread(target=box.sampler, args=(args.sample_secs, stop_sampler), daemon=True).start()
    sample0, sizes0 = box.sample()
    day = lambda e, stop: e.day_tick(stop, think)
    phases = []
    try:
        if args.month:
            phases.append(run_phase("day-1 normal load", employees, admin, box, args.measure_minutes * 60, day, args))
            print_table(phases[-1])
            fast_lat = MODEL["latency"]
            MODEL["latency"] = (0, 0)
            per_day = 40

            def fill(e, stop):
                if e.runs >= args.runs_per_person:
                    return stop.wait(1)
                if e.runs and e.runs % per_day == 0 and e.runs != getattr(e, "last_day", -1):
                    e.last_day = e.runs  # a new working day: a fresh thread, the UI reloads
                    st, js = e.c.req("POST", "/api/threads", {})
                    if st == 201:
                        e.thread_id = js.get("id") or js.get("thread_id") or e.thread_id
                    e.open_ui()
                r = random.random()
                e.chat("delete" if r < 0.04 else "ask" if r < 0.06 else "write")
                if e.runs % 5 == 0:
                    e.answer_decisions()
                if e.runs % 10 == 0:
                    e.c.req("GET", "/api/files")
                    e.c.req("GET", "/api/brief")
                if e.runs % 25 == 0:
                    e.post_mail()
            t0 = time.time()
            start_runs = sum(e.runs for e in employees)
            phases.append(run_phase("month-fill", employees, admin, box, args.max_minutes * 60, fill, args))
            done = sum(e.runs for e in employees) - start_runs
            el = time.time() - t0
            target = args.users * args.runs_per_person
            w0 = max(t0, time.time() - 300)  # the fill slows down as data grows: use its last 5 minutes
            last5 = round(sum(1 for t in RUN_TIMES if t > w0) / max((time.time() - w0) / 60, 1e-9), 1)
            result["month"] = {"target_runs": target, "runs_done": done, "fill_minutes": round(el / 60, 1),
                               "runs_per_min": round(done / max(el / 60, 1e-9), 1),
                               "extrapolated_full_fill_minutes": round(target / max(done, 1) * el / 60, 1),
                               "runs_per_min_last_5min": last5,
                               "remaining_minutes_at_last_rate": round(max(target - done, 0) / max(last5, 1e-9), 1),
                               "runs_per_person_reached": min(e.runs for e in employees)}
            print_table(phases[-1])
            print("month:", json.dumps(result["month"]))
            MODEL["latency"] = fast_lat
            phases.append(run_phase(f"after fill ({min(e.runs for e in employees)} runs/person) normal load", employees, admin, box, args.measure_minutes * 60, day, args))
            print_table(phases[-1])
        elif args.crash:
            kills = []
            stop = threading.Event()

            def killer():
                for k in range(args.kills):
                    if stop.wait(random.uniform(15, 45)):
                        return
                    before = temp_files(data)
                    box.kill9()
                    t = box.start()
                    kills.append({"kill": k + 1, "restart_secs": round(t, 2), "tmp_files_after": len(temp_files(data)),
                                  "tmp_bytes_after": sum(temp_files(data).values()), "tmp_files_before": len(before)})
                    print(f"  [crash] kill -9 #{k + 1}, restarted in {t:.2f}s", flush=True)
                stop.set()
            kt = threading.Thread(target=killer, daemon=True)
            kt.start()
            secs = max(args.minutes * 60, args.kills * 50)
            phases.append(run_phase("crash load", employees, admin, box, secs, day, args))
            stop.set()
            kt.join()
            time.sleep(3)
            box.stop()  # clean stop, then a last cold start on the same data
            result["crash"] = {"kills": kills, "final_restart_secs": round(box.start(), 2)}
            for e in employees:
                e.c.close()
            result["crash"]["corrupt_json"] = check_json(data)
            result["crash"]["leftover_tmp_files"] = temp_files(data)
            result["crash"]["acked_chats"] = sum(len(e.acked) for e in employees)
            result["crash"]["acked_decisions"] = sum(len(e.decided) for e in employees)
            result["crash"]["lost"] = verify_acked(employees, box)
            print_table(phases[-1])
            print("crash:", json.dumps({k: v for k, v in result["crash"].items() if k != "lost"}, indent=1))
            print(f"lost or corrupted after restart: {len(result['crash']['lost'])}")
            for x in result["crash"]["lost"][:20]:
                print("  LOST", json.dumps(x))
        elif args.disk_full:
            result["disk_full"] = disk_full(box, employees, admin, data, mnt, think, args)
        elif args.workers > 1:
            phases.append(run_workers(args, binary, box, admin, data))
            print_table(phases[-1])
        else:
            phases.append(run_phase("normal day", employees, admin, box, args.minutes * 60, day, args))
            print_table(phases[-1])
    finally:
        stop_sampler.set()
        for e in employees:
            e.sse_stop.set()
        if not box.down:
            sample1, sizes1 = box.sample()
            result["resources"] = {"start": sample0, "end": sample1, "peak_rss_kb": max(s.get("VmHWM", 0) for s in box.samples),
                                   "max_threads": max(s.get("Threads", 0) for s in box.samples),
                                   "max_fds": max(s.get("fds", 0) for s in box.samples), "samples": box.samples}
            result["largest_files"] = largest(sizes1)
            result["grew_most"] = growth(sizes0, sizes1)
        result["phases"], result["model"] = phases, {k: v for k, v in MODEL.items() if k != "lock"}
        box.stop()
        if "resources" in result:
            r = result["resources"]
            print(f"\nserver: rss {r['start'].get('VmRSS', 0)//1024} -> {r['end'].get('VmRSS', 0)//1024} MB, peak {r['peak_rss_kb']//1024} MB, "
                  f"threads max {r['max_threads']}, fds max {r['max_fds']}, data {r['start']['data_bytes']/1e6:.1f} -> {r['end']['data_bytes']/1e6:.1f} MB "
                  f"({r['end']['data_files']} files), startup {result['startup_secs']}s")
            print("largest files:")
            for f in result["largest_files"]:
                print(f"  {f['bytes']:>12}  {f['file']}")
            print("grew the most:")
            for f in result["grew_most"]:
                print(f"  {f['before']:>12} -> {f['after']:>12}  {f['file']}")
        print(f"model calls: {MODEL['calls']} (tool steps {MODEL['tool_calls']}, non-task {MODEL['other']})")
        calls = max(MODEL["calls"], 1)
        print(f"model input per call: {MODEL['in_chars'] // calls} chars, of which system prompt {MODEL['system_chars'] // calls}")
        if args.out:
            with open(args.out, "w") as f:
                json.dump(result, f, indent=1)
        if mnt:
            subprocess.run(["umount", "-l", mnt])
        elif not args.keep and not args.data:
            shutil.rmtree(data, ignore_errors=True)


def disk_full(box, employees, admin, data, mnt, think, args):
    """Fill the tmpfs, keep working, check answers + JSON, free space, check recovery."""
    out = {}
    stats = Stats("disk-full")
    for e in employees:
        e.set_stats(stats)
    ballast = os.path.join(mnt, "ballast")
    with open(ballast, "wb") as f:
        try:
            while True:
                f.write(b"\0" * (1 << 20))
                f.flush()
        except OSError:
            pass
    out["free_after_fill"] = shutil.disk_usage(mnt).free
    probe, acked = [], []
    for e in employees[:5]:
        marker = f"LT#{900000 + len(probe)} "
        st, js = e.c.req("POST", "/api/chat", {"thread_id": e.thread_id, "message": f"Please write the note. {marker}write notes/full.md"}, timeout=120)
        probe.append(("chat", st))
        if st == 200:
            acked.append((e, e.thread_id, marker))
            out.setdefault("chat_replies_while_full", []).append([m.get("content", "")[:160] for m in js.get("messages", [])[-3:]])
        probe.append(("brief", e.c.req("GET", "/api/brief")[0]))
        probe.append(("files", e.c.req("GET", "/api/files")[0]))
        probe.append(("put file", e.c.req("PUT", "/api/files/content", {"path": "full.md", "content": "x" * 4096})[0]))
    out["while_full_status_codes"] = probe
    out["health_while_full"] = Client(box, stats).req("GET", "/api/health")[0]
    st, w = admin.req("GET", "/api/management/watch")  # does Box Health tell the admin?
    out["box_health_while_full"] = {"status": w.get("status"), "checks": [(c.get("id"), c.get("status"), c.get("big"))
                                                                        for c in w.get("checks", [])]}
    out["server_alive_while_full"] = box.proc.poll() is None
    out["corrupt_json_while_full"] = check_json(data)
    os.remove(ballast)
    s = run_phase("after space freed", employees, admin, box, 45, lambda e, st: e.day_tick(st, think), args)
    out["after_free"] = {"runs": s["runs_completed"], "errors": sum(x["errors"] for x in s["endpoints"].values())}
    out["corrupt_json_after"] = check_json(data)
    box.stop()
    out["restart_secs_after"] = round(box.start(), 2)
    out["acked_while_full_missing_after_restart"] = [
        {"user": e.username, "thread": t, "marker": m} for e, t, m in acked
        if m not in json.dumps(e.c.req("GET", f"/api/threads/{t}")[1])]
    out["errors_while_full"] = stats.summary()["error_samples"]
    print(json.dumps(out, indent=1))
    print_table(s)
    return out


if __name__ == "__main__":
    main()
