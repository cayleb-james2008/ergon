#!/usr/bin/env python3
"""Memory proof against a real model: does the local embedding model help the agent find what it was told?

Two fresh boxes hold the same 50 memories (tests/fixtures/memory_recall_bench.json): one with the local
embedding model, one with it switched off (ERGON_EMBED_MODEL=off). Each box answers the same 49 questions,
worded differently from the memories, twice over:
  retrieval: what the memory search itself returns for the question (GET /api/memory/hindsight?query=)
  answer:    what the real model says when asked in the chat, which gets the best memories in its prompt

  python3 scripts/memory_proof.py target/release/ergon --real-model URL,MODEL,KEYFILE --model-dir DIR [--only N]

DIR holds tokenizer.json, model.safetensors and config.json; left out, the box fetches the pinned files itself.
Needs the real model's key (never printed).
"""
import argparse, json, os, shutil, sys, tempfile, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import loadtest as lt  # noqa: E402

ap = argparse.ArgumentParser()
ap.add_argument("binary")
ap.add_argument("--real-model", required=True, help="URL,MODEL,KEYFILE")
ap.add_argument("--model-dir", help="folder with the three model files; left out, the box downloads the pinned model itself, which proves that path too")
ap.add_argument("--only", type=int, default=0, help="ask just the first N questions")
args = ap.parse_args()
url, model, keyfile = args.real_model.split(",")
key = open(os.path.expanduser(keyfile)).read().strip()
bench = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "tests", "fixtures", "memory_recall_bench.json")))
by_id = {m["id"]: m for m in bench["memories"]}
questions = bench["questions"][: args.only or None]


def run(variant):
    tmp = tempfile.mkdtemp(prefix=f"memory-proof-{variant}-")
    data = os.path.join(tmp, "data")
    if variant == "local model" and args.model_dir:
        os.makedirs(os.path.join(data, "models", "embed"))
        for name in ("tokenizer.json", "model.safetensors", "config.json"):
            shutil.copy(os.path.join(args.model_dir, name), os.path.join(data, "models", "embed", name))
    box = lt.Box(args.binary, data, 0, os.path.join(tmp, "box.log"))
    box.env.update(ERGON_MODEL_BASE_URL=url, ERGON_MODEL_ID=model, ERGON_MODEL_API_KEY=key, ERGON_DISABLE_HOST_APP_SCAN="1",
                   ERGON_UPDATE_MODE="off", ERGON_EMBED_MODEL="off" if variant == "built-in" else "on")
    box.start()
    c = lt.Client(box, lt.Stats(variant))
    try:
        st, js = c.req("POST", "/api/auth/setup", {"username": "pat", "password": lt.PASSWORD, "display_name": "Pat Lee", "email": "pat@example.test", "setup_code": lt.SETUP_CODE})
        assert st in (200, 201), (st, js)
        for m in bench["memories"]:
            st, js = c.req("POST", "/api/memory/hindsight/retain", {"kind": m["kind"], "content": m["content"], "entities": m["entities"]})
            assert st == 201, (st, js)
        for _ in range(600):  # the model loads (and, with no --model-dir, downloads) in the background after start
            st, js = c.req("GET", "/api/memory/hindsight?all=1")
            if js.get("embedder") == ("local model" if variant == "local model" else "built-in"):
                break
            time.sleep(0.5)
        assert js.get("embedder") == ("local model" if variant == "local model" else "built-in"), f"{variant}: box reports {js.get('embedder')}"
        found, correct, rows = [0, 0, 0], 0, []
        for q in questions:
            gold = by_id[q["gold"][0]]["content"]
            st, js = c.req("GET", "/api/memory/hindsight?top=5&query=" + q["q"].replace(" ", "%20").replace("?", "%3F").replace("'", "%27"))
            texts = [i["content"] for i in js.get("items", [])]
            place = texts.index(gold) + 1 if gold in texts else 0
            for k, n in enumerate((1, 3, 5)):
                found[k] += 1 if 0 < place <= n else 0
            for attempt in range(4):  # a busy model line answers slowly or not at all: wait and ask again
                st, js = c.req("POST", "/api/chat", {"message": q["q"]}, timeout=240)
                msgs = js.get("messages", []) if isinstance(js, dict) else []
                at = max((k for k, m in enumerate(msgs) if m.get("role") == "user" and m.get("content") == q["q"]), default=-1)
                reply = "\n".join(str(m.get("content", "")) for m in msgs[at + 1:] if m.get("role") == "assistant")
                if reply.strip():
                    break
                time.sleep(20)
            ok = any(w in reply.lower() for w in q["expect"])
            correct += ok
            rows.append((q["q"], place, ok, reply.strip().replace("\n", " ")[:160]))
            print(f"[{variant}] {'ok ' if ok else 'MISS'} found@{place or '-'}  {q['q']}  ->  {rows[-1][3]}", flush=True)
        return found, correct, rows
    finally:
        box.stop()


results = {v: run(v) for v in ("built-in", "local model")}
n = len(questions)
print(f"\n{'':>12} {'found @1':>9} {'@3':>5} {'@5':>5} {'answered right':>16}")
for v, (found, correct, _) in results.items():
    print(f"{v:>12} {found[0]:>6}/{n} {found[1]:>3}/{n} {found[2]:>3}/{n} {correct:>10}/{n}")
sys.exit(0 if results["local model"][1] >= results["built-in"][1] else 1)
