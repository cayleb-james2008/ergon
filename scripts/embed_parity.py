#!/usr/bin/env python3
"""Reference vectors for the local embedding model, made by the Model2Vec Python library.

  pip install model2vec
  python3 scripts/embed_parity.py MODEL_DIR        # writes MODEL_DIR/parity.json

The Rust benchmark (`ERGON_EMBED_BENCH_DIR=MODEL_DIR cargo test --release real_model -- --ignored --nocapture`)
then checks that Ergon's own loader gives the same vectors.
"""
import json, os, sys
from model2vec import StaticModel

here = os.path.dirname(os.path.abspath(__file__))
bench = json.load(open(os.path.join(here, "..", "tests", "fixtures", "memory_recall_bench.json")))
edge = [
    "Café Müller's naïve façade — “quoted” text… and Ünïcödé ACCENTS",
    "price ($5,000) — USD/EUR; co-op's #1 pick, 12-foot lengths",
    "日本語のテキスト and English mixed together",
    "tab\tseparated\nand\nnewlines",
    "pasted\u00adword with a soft hyphen, a zero\u200bwidth space and a \ufeffbyte-order mark",
    "全角の句読点、これはテスト。「引用」！ price，list：ok？",
    "emoji 🚚 arrows → currency € £ ¥ and symbols ± × ÷",
]
# Longer than 512 pieces, and not one repeated word, so a different length limit shows up.
longest = " ".join(m["content"] for m in bench["memories"]) * 3
edge.append(longest)
texts = [m["content"] for m in bench["memories"]] + [q["q"] for q in bench["questions"] + bench["timed"]] + bench["unrelated"] + edge
vectors = StaticModel.from_pretrained(sys.argv[1]).encode(texts)
json.dump({"texts": texts, "vectors": [[float(x) for x in v] for v in vectors]}, open(os.path.join(sys.argv[1], "parity.json"), "w"))
print(f"wrote {len(texts)} reference vectors to {sys.argv[1]}/parity.json")
