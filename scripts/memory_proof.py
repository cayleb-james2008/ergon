#!/usr/bin/env python3
"""Memory proof against a real model: does the local embedding model help the agent find what it was told?

Two fresh boxes hold the same 50 memories (tests/fixtures/memory_recall_bench.json): one with the local
embedding model, one with it switched off (ERGON_EMBED_MODEL=off). Both are asked the same 49 questions,
worded differently from the memories, twice over:
  retrieval: what the memory search itself returns for the question (GET /api/memory/hindsight?query=)
  answer:    what the real model says when asked in the chat, whose prompt carries the top five memories

The chat is asked only where the two boxes differ in whether the right memory is among those five: with the same
memories in the prompt the real model has nothing to tell apart, and a busy shared model line makes every extra
chat costly. --all asks every question. Each question is asked once; a slow answer is waited for, never repeated.

  python3 scripts/memory_proof.py target/release/ergon --real-model URL,MODEL,KEYFILE [--model-dir DIR] [--only N] [--all]

DIR holds tokenizer.json, model.safetensors and config.json; left out, the box fetches the pinned files itself.
Needs the real model's key (never printed).
"""
import argparse, json, os, re, shutil, sys, tempfile, time, urllib.parse

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import loadtest as lt  # noqa: E402

ap = argparse.ArgumentParser()
ap.add_argument("binary")
ap.add_argument("--real-model", required=True, help="URL,MODEL,KEYFILE")
ap.add_argument("--model-dir", help="folder with the three model files; left out, the box downloads the pinned model itself, which proves that path too")
ap.add_argument("--only", type=int, default=0, help="use just the first N questions")
ap.add_argument("--all", action="store_true", help="ask the chat every question, not only those where the two boxes differ")
args = ap.parse_args()
url, model, keyfile = args.real_model.split(",")
key = open(os.path.expanduser(keyfile)).read().strip()
bench = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "tests", "fixtures", "memory_recall_bench.json")))
by_id = {m["id"]: m for m in bench["memories"]}
questions = bench["questions"][: args.only or None]


VARIANTS = ("built-in", "local model")


def boot(variant):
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
    boxes.append(box)
    c = lt.Client(box, lt.Stats(variant))
    st, js = c.req("POST", "/api/auth/setup", {"username": "pat", "password": lt.PASSWORD, "display_name": "Pat Lee", "email": "pat@example.test", "setup_code": lt.SETUP_CODE})
    assert st in (200, 201), (st, js)
    for m in bench["memories"]:
        st, js = c.req("POST", "/api/memory/hindsight/retain", {"kind": m["kind"], "content": m["content"], "entities": m["entities"]})
        assert st == 201, (st, js)
    want = "local model" if variant == "local model" else "built-in"
    for _ in range(600):  # the model loads (and, with no --model-dir, downloads) in the background after start
        st, js = c.req("GET", "/api/memory/hindsight?all=1")
        if js.get("embedder") == want:
            break
        time.sleep(0.5)
    assert js.get("embedder") == want, f"{variant}: box reports {js.get('embedder')}"
    return c


def top5(c, question):
    st, js = c.req("GET", "/api/memory/hindsight?top=5&query=" + urllib.parse.quote(question))
    return [i["content"] for i in js.get("items", [])]


def ask(c, question):
    """One chat question, asked once. The box waits out a busy line itself, so a long answer is waited for; only an empty reply is asked again."""
    for _ in range(3):
        st, js = c.req("POST", "/api/chat", {"message": question}, timeout=1800)
        msgs = js.get("messages", []) if isinstance(js, dict) else []
        at = max((k for k, m in enumerate(msgs) if m.get("role") == "user" and m.get("content") == question), default=-1)
        reply = "\n".join(str(m.get("content", "")) for m in msgs[at + 1:] if m.get("role") == "assistant").strip()
        if reply or st == 0:  # st 0 = no answer within the wait: the first run may still be going, so never ask again
            return reply
        time.sleep(20)
    return ""


boxes = []
try:
    clients = {v: boot(v) for v in VARIANTS}
    n = len(questions)
    found = {v: [0, 0, 0] for v in VARIANTS}
    place = {v: [] for v in VARIANTS}
    for q in questions:
        gold = by_id[q["gold"][0]]["content"]
        for v in VARIANTS:
            texts = top5(clients[v], q["q"])
            p = texts.index(gold) + 1 if gold in texts else 0
            place[v].append(p)
            for k, cut in enumerate((1, 3, 5)):
                found[v][k] += 1 if 0 < p <= cut else 0
    asked = [i for i in range(n) if args.all or (place["built-in"][i] > 0) != (place["local model"][i] > 0)]
    print(f"\nretrieval done; the right memory is in the top five for one box and not the other on {len(asked)} of {n} questions: asking the real model those", flush=True)
    right = {v: 0 for v in VARIANTS}
    silent = {v: 0 for v in VARIANTS}
    for i in asked:
        q = questions[i]
        for v in VARIANTS:
            reply = ask(clients[v], q["q"])
            ok = any(re.search(r"\b" + re.escape(w), reply.lower()) for w in q["expect"])  # a word start: "noon" is not in "afternoon"
            right[v] += ok
            silent[v] += not reply
            print(f"[{v}] {'ok ' if ok else 'MISS'} found@{place[v][i] or '-'}  {q['q']}  ->  {reply.replace(chr(10), ' ')[:160] or '(no answer)'}", flush=True)
finally:
    for b in boxes:
        b.stop()

print(f"\n{'':>12} {'found @1':>9} {'@3':>5} {'@5':>5} {'answered right (of ' + str(len(asked)) + ' asked)':>30} {'no answer':>10}")
for v in VARIANTS:
    print(f"{v:>12} {found[v][0]:>6}/{n} {found[v][1]:>3}/{n} {found[v][2]:>3}/{n} {right[v]:>30} {silent[v]:>10}")
sys.exit(0 if right["local model"] >= right["built-in"] else 1)
