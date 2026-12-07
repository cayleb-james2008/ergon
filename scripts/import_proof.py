#!/usr/bin/env python3
"""Real-model proof that Ergon brings in an export it has never seen, with odd column names, and answers from it.

  python3 scripts/import_proof.py BINARY --key-file PATH [--out evidence/import]

For each export the employee says only "bring this file in" and then asks a question whose answer is
known. A case passes when the data landed in the shared database, the real file was left alone, and the
answer holds the right number. Demo data only. The key is read from the file and handed to the server in
memory; it is never printed or written. Needs the real model service, so run it where that is reachable.
"""
import argparse, csv, os, re, shutil, sys, tempfile, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import teach_proof as tp  # the same company-box harness the teaching proof uses

CASES = [
    {"name": "old-erp-orders", "file": "AUFTRAEGE_2024.csv", "sep": ";",
     "header": ["AUFTR_NR", "KUNDE", "ARTIKEL", "MENGE", "STATUS_CD"],
     "rows": [["4001", "Maple Grove High", "Folding chair", "120", "O"], ["4002", "Belmont Library", "Book cart", "6", "C"],
              ["4003", "Maple Grove High", "Stack table", "24", "O"], ["4004", "Harbor Schools", "Lectern", "2", "O"]],
     "ask": "Please bring AUFTRAEGE_2024.csv into the company database. It is our old order system's export. Then tell me how many orders Maple Grove High has in it.",
     "answer": "2"},
    {"name": "bookkeeper-ledger", "file": "gl-export.tsv", "sep": "\t",
     "header": ["Txn", "Acct", "Memo", "Dr", "Cr"],
     "rows": [["1", "1200", "Chair frames, Kessler", "0", "5400"], ["2", "4000", "Sale SO-2291", "0", "1840"],
              ["3", "1200", "Table legs, Kessler", "0", "2100"], ["4", "6100", "Freight, Northway", "310", "0"]],
     "ask": "gl-export.tsv is last year's ledger from the bookkeeper. Bring it in, then tell me what we paid Kessler in total (the Cr column).",
     "answer": "7500"},
]


def run_case(binary, key, case, out):
    root = tempfile.mkdtemp(prefix=f"import-{case['name']}-")
    data = os.path.join(root, "data")
    os.makedirs(data)
    e = tp.Ergon(binary, data, key)
    os.makedirs(e.workspace, exist_ok=True)
    path = os.path.join(e.workspace, case["file"])
    with open(path, "w", newline="") as f:
        w = csv.writer(f, delimiter=case["sep"])
        w.writerow(case["header"])
        w.writerows(case["rows"])
    before = open(path, "rb").read()
    checks, said = {}, ""
    try:
        st, reply = e.call("POST", "/api/chat", {"message": case["ask"], "thread_id": "main"})
        msgs = reply.get("messages", []) if isinstance(reply, dict) else []
        said = next((m["content"] for m in reversed(msgs) if m.get("role") == "assistant"), "")
        st, db = e.call("GET", "/api/company/db?table=imports")
        checks["landed in the shared database"] = isinstance(db, dict) and db.get("total", 0) >= 1
        st, rows = e.call("GET", "/api/company/db?table=imported&limit=100")
        checks["every row came in"] = isinstance(rows, dict) and rows.get("total") == len(case["rows"])
        checks["real file untouched"] = open(path, "rb").read() == before
        checks["answer has the right number"] = case["answer"] in re.sub(r"[,\s]", "", said)
    finally:
        e.stop()
        with open(os.path.join(out, case["name"] + ".md"), "w") as f:
            f.write(f"# {case['name']}\n\n{case['ask']}\n\n{said}\n")
        shutil.rmtree(root, ignore_errors=True)
    return {"case": case["name"], "checks": checks, "passed": all(checks.values())}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--key-file", required=True)
    ap.add_argument("--out", default=os.path.join(tp.HERE, "..", "evidence", "import"))
    a = ap.parse_args()
    key = open(a.key_file).read().strip()
    os.makedirs(a.out, exist_ok=True)
    results = []
    for c in CASES:
        try:
            results.append(run_case(a.binary, key, c, a.out))
        except Exception as ex:  # noqa: BLE001 - one case crashing must not hide the others
            results.append({"case": c["name"], "checks": {"ran to the end": False}, "passed": False, "error": repr(ex)[:300]})
    lines = ["# Import an unfamiliar export: real-model run", "", f"Model {tp.MODEL}. {time.strftime('%Y-%m-%d %H:%M UTC', time.gmtime())}.", ""]
    for r in results:
        lines.append(f"## {r['case']}: {'PASS' if r['passed'] else 'FAIL'}")
        lines += [f"- {k}: {'yes' if v else 'NO'}" for k, v in r["checks"].items()] + [""]
    with open(os.path.join(a.out, "run-log.md"), "w") as f:
        f.write("\n".join(lines))
    print("\n".join(lines))
    sys.exit(0 if all(r["passed"] for r in results) else 1)


if __name__ == "__main__":
    main()
