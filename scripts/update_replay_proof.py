#!/usr/bin/env python3
"""Real-model proof that a new version is tried on the company's own recent work before it installs.

    python3 scripts/update_replay_proof.py --key-file KEY --good ergon-good \\
        --regressed reads=ergon-reads --regressed writes=ergon-writes [--reps 2] [--out proof.json]

`good` is the running build and also the clean candidate (its version text is changed so the box sees it as newer).
Each `--regressed label=path` is a build of the same source with one planted fault (see the workflow that calls this). A company is built
once with the real AI (the six everyday tasks of model_eval.py, plus the warm-up notes), then for each repeat the box
is asked to update to each candidate through the real update route, with a stand-in for GitHub only. A held version must
come back as 409 with one plain line and the file untouched; a clean one must install. The key is handed to the server's
environment only and is never printed or written.
"""
import argparse, hashlib, http.server, json, os, shutil, subprocess, sys, tempfile, threading, time

import model_eval as me

NEXT = "99.0.0"


def current_version(binary):
    return subprocess.run([binary, "--version"], capture_output=True, text=True, check=True).stdout.split()[-1].lstrip("v")


def with_version(src, dst, old, new):
    """The same program with its version text replaced (same length), so it is a genuine newer build of itself."""
    assert len(old) == len(new), "versions must have the same length"
    data = open(src, "rb").read().replace(old.encode(), new.encode())
    open(dst, "wb").write(data)
    os.chmod(dst, 0o755)
    return data


def release_stub(payload, name):
    """A stand-in for GitHub's releases/latest, the asset and its checksum."""
    sums = f"{hashlib.sha256(payload).hexdigest()}  {name}\n".encode()

    class H(http.server.BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def do_GET(self):
            port = self.server.server_address[1]
            if self.path.endswith("/releases/latest"):
                body = json.dumps({"tag_name": f"v{NEXT}", "body": "A new version", "html_url": "https://github.com/x/y/releases/tag/v99",
                                   "assets": [{"name": name, "browser_download_url": f"http://127.0.0.1:{port}/dl/bin", "size": len(payload)},
                                              {"name": "SHA256SUMS", "browser_download_url": f"http://127.0.0.1:{port}/dl/sums"}]}).encode()
            elif self.path == "/dl/bin":
                body = payload
            elif self.path == "/dl/sums":
                body = sums
            else:
                self.send_response(404)
                self.end_headers()
                return
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return srv


def wait_health(api):
    for _ in range(150):
        try:
            if api.req("GET", "/api/health", timeout=2)[0] == 200:
                return
        except OSError:
            time.sleep(0.2)
    raise SystemExit("the box never answered")


def start_box(binary, data, key, args, release_port=None):
    port = me.free_port()
    env = dict(os.environ, ERGON_MODEL_API_KEY=key, ERGON_MODEL_BASE_URL=args.base_url, ERGON_MODEL_ID=args.model,
               ERGON_SETUP_CODE=me.SETUP, ERGON_LOG_STDERR="0")
    if release_port:
        env.update(ERGON_UPDATE_API=f"http://127.0.0.1:{release_port}", ERGON_UPDATE_REPO="test/release",
                   ERGON_UPDATE_ALLOW_UNSIGNED="1", ERGON_UPDATE_MODE="notify")
    log = open(os.path.join(os.path.dirname(data), "server.log"), "ab")
    proc = subprocess.Popen([binary, "--no-open", "--host", "127.0.0.1", "--port", str(port), "--data", data],
                            env=env, stdout=log, stderr=log, start_new_session=True)
    api = me.Api(port)
    wait_health(api)
    return proc, api, port


def stop(proc):
    proc.terminate()
    try:
        proc.wait(30)
    except subprocess.TimeoutExpired:
        proc.kill()


def build_company(good, root, key, args):
    """One company with a week of work in it, made with the real AI: an admin, an employee and their finished tasks."""
    data = os.path.join(root, "company")
    box = os.path.join(root, "history")
    os.makedirs(box)
    shutil.copy(good, os.path.join(box, "ergon"))
    proc, admin, port = start_box(os.path.join(box, "ergon"), data, key, args)
    try:
        admin.req("POST", "/api/auth/setup", {"username": "admin", "password": me.PASSWORD, "display_name": "Ada", "email": "admin@eval.example", "setup_code": me.SETUP})
        admin.req("POST", "/api/auth/users", {"username": "emp", "password": me.PASSWORD, "role": "office", "display_name": "Erin", "email": "erin@eval.example"})
        emp = me.Api(port)
        assert emp.req("POST", "/api/auth/login", {"username": "emp", "password": me.PASSWORD})[0] == 200
        for name, content in me.SEED.items():
            emp.req("POST", "/api/files/upload", {"path": name, "content": content})
        done = 0
        for i in range(3):
            emp.req("POST", "/api/chat", {"message": f"Write a one-line note warmup-{i}.md that says hello."})
        for name, task, check in me.TASKS:
            st, js = emp.req("POST", "/api/chat", {"message": task})
            done += st == 200
            print(f"history: {name:<16} {'ok' if st == 200 else st}", flush=True)
    finally:
        stop(proc)
    return data


def scenario(label, candidate_bytes, name, good, company, root, key, args):
    """Asks a box with the company's history to update to the candidate. Returns what the admin would see."""
    box = os.path.join(root, f"box-{label}")
    os.makedirs(box)
    exe = os.path.join(box, "ergon")
    shutil.copy(good, exe)
    original = open(exe, "rb").read()
    data = os.path.join(box, "data")
    shutil.copytree(company, data)
    stub = release_stub(candidate_bytes, name)
    proc, api, _ = start_box(exe, data, key, args, stub.server_address[1])
    try:
        assert api.req("POST", "/api/auth/login", {"username": "admin", "password": me.PASSWORD})[0] == 200
        seen = api.req("POST", "/api/update/check", {})[1]
        assert seen.get("available") is True, seen
        t0 = time.time()
        st, body = api.req("POST", "/api/update/install", {}, timeout=1800)
        secs = round(time.time() - t0, 1)
        page = api.req("GET", "/api/update")[1]
        swapped = open(exe, "rb").read() != original
        out = {"label": label, "status": st, "secs": secs, "error": body.get("error"), "installed": body.get("installed"), "tried": page.get("tried"),
               "held": (page.get("held") or {}).get("line"), "trial": page.get("trial"), "file_swapped": swapped, "scratch_removed": not os.path.exists(os.path.join(data, "update-check"))}
        print(f"{label}: HTTP {st} in {secs}s -> {out['held'] or out['tried'] or out['error']} (file swapped: {swapped}, trial: {out['trial']})", flush=True)
        return out
    finally:
        stop(proc)
        stub.shutdown()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--key-file", required=True)
    ap.add_argument("--base-url", default="https://opencode.ai/inference/go/openai/v1")
    ap.add_argument("--model", default="deepseek-v4.1-flash")
    ap.add_argument("--good", required=True)
    ap.add_argument("--regressed", action="append", required=True, metavar="LABEL=PATH")
    ap.add_argument("--reps", type=int, default=2)
    ap.add_argument("--clean-reps", type=int, help="clean candidates to try (default: --reps); more of them show how much a clean build's cost varies")
    ap.add_argument("--out")
    args = ap.parse_args()
    key = open(os.path.expanduser(args.key_file)).read().strip()
    root = tempfile.mkdtemp(prefix="ergon-update-proof-")
    version = current_version(args.good)
    global NEXT
    NEXT = "99.1" + "0" * (len(version) - 6) + ".0"  # a newer version of the same length, so the program can be patched in place
    name = "ergon-x86_64-unknown-linux-gnu"
    results = []
    try:
        company = build_company(args.good, root, key, args)
        clean = with_version(args.good, os.path.join(root, "clean"), version, NEXT)
        faults = {}
        for spec in args.regressed:
            label, _, path = spec.partition("=")
            faults[label] = with_version(path, os.path.join(root, f"regressed-{label}"), version, NEXT)
        for rep in range(max(args.reps, args.clean_reps or 0)):
            if rep < args.reps:
                for label, candidate in faults.items():
                    results.append(dict(scenario(f"{label}-{rep}", candidate, name, args.good, company, root, key, args), expect="held"))
            if rep < (args.clean_reps if args.clean_reps is not None else args.reps):
                results.append(dict(scenario(f"clean-{rep}", clean, name, args.good, company, root, key, args), expect="installed"))
    finally:
        shutil.rmtree(root, ignore_errors=True)
    bad = [r for r in results if (r["expect"] == "held") != (r["status"] == 409)
           or (r["expect"] == "held" and r["file_swapped"]) or (r["expect"] == "installed" and not r["file_swapped"])
           or not r["scratch_removed"]]
    print()
    for r in results:
        cost = ((r.get("trial") or {}).get("cost")) or {}
        ratios = f"  [steps x{cost.get('steps', 0):.2f} tokens x{cost.get('tokens', 0):.2f} time x{cost.get('time', 0):.2f} over {cost.get('pairs')} tasks]" if cost else ""
        print(f"  {r['label']:<12} expected {r['expect']:<9} got HTTP {r['status']}  {r['secs']:>6}s  {r['held'] or r['tried'] or r['error']}{ratios}")
    print(f"{len(results) - len(bad)}/{len(results)} as expected")
    if args.out:
        json.dump(results, open(args.out, "w"), indent=1)
    return int(bool(bad))


if __name__ == "__main__":
    sys.exit(main())
