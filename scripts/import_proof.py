#!/usr/bin/env python3
"""Real-model proof that Ergon brings in an export it has never seen, with odd column names, and answers from it.

  python3 scripts/import_proof.py BINARY --key-file PATH [--out evidence/import]

For each export the employee says only "bring this file in" and then asks a question whose answer is
known. A case passes when the data landed in the shared database, the real file was left alone, and the
answer holds the right number. Demo data only. The key is read from the file and handed to the server in
memory; it is never printed or written. Needs the real model service, so run it where that is reachable.
"""
import argparse, csv, os, random, re, shutil, sys, tempfile, time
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

CUSTOMERS = ["Maple Grove High", "Belmont Library", "Harbor Schools", "Cedar Ridge Academy", "Summit Hall", "Oakwood Library", "Müller Bau, GmbH", "Café Röntgen"]


def big_orders(ws, rnd):
    """5,000 rows: Windows-1252 accents, two title lines, a blank line, ; separators, comma decimals."""
    rows = [[str(5000 + i), rnd.choice(CUSTOMERS), rnd.choice(["Offen", "Erledigt", "Storniert"]), f"{rnd.randint(10, 9999)},{rnd.randint(0, 99):02d}"] for i in range(5000)]
    text = "Auftragsliste Dezember;;;\nErstellt von Buchhaltung;;;\n\nNr;Kunde;Status;Betrag\n" + "".join(";".join(r[:1] + ['"%s"' % r[1]] + r[2:]) + "\n" for r in rows)
    open(os.path.join(ws, "auftragsliste.csv"), "wb").write(text.encode("cp1252"))
    n = sum(1 for r in rows if r[1] == "Müller Bau, GmbH" and r[2] == "Offen")
    return {"ask": "auftragsliste.csv is from our old accounting program. Bring it in and tell me how many open orders (Status Offen) Müller Bau, GmbH has.", "answer": str(n), "rows": [5000]}


def utf16_ledger(ws, rnd):
    """3,000 rows saved by Excel as Unicode Text: UTF-16, tabs."""
    rows = [[str(i), rnd.choice(["Kessler Steel", "Brightline Fabrics", "Northway Freight"]), str(rnd.randint(100, 9000))] for i in range(3000)]
    text = "Entry\tVendor\tPaid\n" + "".join("\t".join(r) + "\n" for r in rows)
    open(os.path.join(ws, "vendor-payments.txt"), "wb").write(b"\xff\xfe" + text.encode("utf-16-le"))
    return {"ask": "vendor-payments.txt is a Unicode Text save from Excel with our vendor payments. Bring it in and tell me the total paid to Brightline Fabrics.", "answer": str(sum(int(r[2]) for r in rows if r[1] == "Brightline Fabrics")), "rows": [3000]}


def multi_sheet(ws, rnd):
    """One workbook, three sheets: a summary, last year's orders, this year's orders."""
    import openpyxl
    wb = openpyxl.Workbook()
    wb.active.title = "Summary"
    wb.active.append(["Year", "Orders"])
    wb.active.append([2023, 800])
    wb.active.append([2024, 1200])
    for year, n in (("Orders 2023", 800), ("Orders 2024", 1200)):
        sh = wb.create_sheet(year)
        sh.append(["Order", "Customer", "Total"])
        for i in range(n):
            sh.append([f"{year[-4:]}-{i}", rnd.choice(CUSTOMERS), rnd.randint(50, 5000)])
    wb.save(os.path.join(ws, "orders-history.xlsx"))
    sh = wb["Orders 2024"]
    n = sum(1 for r in list(sh.iter_rows(values_only=True))[1:] if r[1] == "Summit Hall")
    return {"ask": "orders-history.xlsx has our order history, one sheet per year. Bring in the 2024 orders and tell me how many are for Summit Hall.", "answer": str(n), "rows": [1200]}


def title_block(ws, rnd):
    """A report-style sheet: merged title across the top, blank row, then the real headers."""
    import openpyxl
    wb = openpyxl.Workbook()
    sh = wb.active
    sh.append(["Open purchase orders as of 2026-11-30"])
    sh.merge_cells("A1:D1")
    sh.append([])
    sh.append(["PO", "Vendor", "Item", "Amount"])
    rows = [[f"PO-{9000 + i}", rnd.choice(["Kessler Steel", "Dalton Plastics", "Northway Freight"]), "stuff", rnd.randint(100, 5000)] for i in range(400)]
    for r in rows:
        sh.append(r)
    wb.save(os.path.join(ws, "open-pos.xlsx"))
    return {"ask": "open-pos.xlsx is a report from our purchasing system. Bring it in and tell me the total amount for Dalton Plastics.", "answer": str(sum(r[3] for r in rows if r[1] == "Dalton Plastics")), "rows": [400, 401, 402, 403]}


def random_export(ws, rnd, co):
    """One export in an unfamiliar shape, from one simulated company's world: random encoding, separator, title lines, header style, number style, sheets."""
    clients = [f"{rnd.choice(['Ames', 'Brandt', 'Corvin', 'Dube', 'Esposito', 'Fong', 'Garza', 'Holt'])} {rnd.choice(['Group', 'Family', 'LLC', 'Müller', 'Café'])}" for _ in range(8)]
    n = rnd.choice([300, 1500, 4000])
    rows = [[f"{co['slug'][:2].upper()}-{10000 + i}", rnd.choice(clients), rnd.choice(co["items"]), rnd.randint(500, 900000) / 100] for i in range(n)]
    heads = rnd.choice([["Nr", "Name", "Posten", "Betrag"], ["ID", "CUST", "SVC", "AMT"], ["Reference", "Client / Account", "Item or service", "Total (USD)"], ["a", "b", "c", "d"]])
    eu = rnd.random() < 0.5
    fmt = (lambda v: f"{v:,.2f}".translate(str.maketrans(",.", ".,"))) if eu else (lambda v: f"{v:,.2f}" if rnd.random() < 0.5 else f"{v:.2f}")
    sep = rnd.choice([",", ";", "\t", "|"])
    enc = rnd.choice(["utf-8", "utf-8-sig", "cp1252", "utf-16"])
    title = [f"{co['name']} export", "", ""][: rnd.choice([0, 1, 3])]
    cell = lambda v: f'"{v}"' if sep in str(v) or "," in str(v) else str(v)
    body = "".join(sep.join(cell(c) for c in [r[0], r[1], r[2], fmt(r[3])]) + "\n" for r in rows)
    text = "".join(t + sep * 3 + "\n" if t else "\n" for t in title) + sep.join(heads) + "\n" + body
    name = f"{co['slug']}-export-{rnd.randint(100, 999)}" + (".txt" if enc == "utf-16" else ".csv")
    open(os.path.join(ws, name), "wb").write((b"\xff\xfe" + text.encode("utf-16-le")) if enc == "utf-16" else text.encode(enc, errors="replace"))
    pick = rnd.choice(clients)
    if rnd.random() < 0.5:
        ask, answer = f"{name} is an old export from our {co['kind']}. Bring it in and tell me the total for {pick} (the last column).", f"{sum(r[3] for r in rows if r[1] == pick):.2f}"
    else:
        item = rnd.choice(co["items"])
        ask, answer = f"{name} is an old export from our {co['kind']}. Bring it in and tell me how many rows are for {item}.", str(sum(1 for r in rows if r[2] == item))
    return {"ask": ask, "answer": answer, "rows": [n]}


def random_xlsx(ws, rnd, co):
    """A workbook of one to three sheets (summary, other years, the real one), random title block, numbers stored as numbers, dates."""
    import openpyxl, datetime
    clients = [f"{rnd.choice(['Ames', 'Brandt', 'Corvin', 'Dube', 'Esposito', 'Fong'])} {rnd.choice(['Group', 'Family', 'LLC', 'Café'])}" for _ in range(6)]
    n = rnd.choice([200, 1200, 3000])
    wb = openpyxl.Workbook()
    names = rnd.sample(["Summary", "Archive", "2023", "2024", "Data"], rnd.choice([1, 2, 3]))
    real = rnd.choice(names)
    wb.active.title = names[0]
    for nm in names[1:]:
        wb.create_sheet(nm)
    truth = []
    for sh in wb.worksheets:
        rows = [[f"R-{i}", rnd.choice(clients), rnd.choice(co["items"]), round(rnd.uniform(5, 9000), 2), datetime.date(2024, 1, 1) + datetime.timedelta(days=rnd.randint(0, 360))] for i in range(n if sh.title == real else rnd.randint(5, 40))]
        if rnd.random() < 0.6:
            sh.append([f"{co['name']} report"])
            sh.append([])
        sh.append(["Ref", "Client", "Service", "Amount", "Date"])
        for r in rows:
            sh.append(r)
        if sh.title == real:
            truth = rows
    name = f"{co['slug']}-book-{rnd.randint(100, 999)}.xlsx"
    wb.save(os.path.join(ws, name))
    pick = rnd.choice(clients)
    where = f" It has {len(names)} sheets; use the one called {real}." if len(names) > 1 else ""
    ask = f"{name} is an old workbook from our {co['kind']}.{where} Bring that sheet in and tell me the total Amount for {pick}."
    return {"ask": ask, "answer": f"{sum(r[3] for r in truth if r[1] == pick):.2f}", "rows": [n]}


def random_pdf(ws, rnd, co):
    """A text PDF of a printed report, 40 to 100 lines over two or more pages. The agent has to read page text, not a table."""
    clients = [f"{rnd.choice(['Ames', 'Brandt', 'Corvin', 'Dube'])} {rnd.choice(['Group', 'Family', 'LLC'])}" for _ in range(5)]
    rows = [(f"R-{i}", rnd.choice(clients), rnd.choice(co["items"]), rnd.randint(10, 9000)) for i in range(rnd.choice([40, 70, 100]))]
    pages = [rows[i:i + 35] for i in range(0, len(rows), 35)]
    objs = ["<</Type/Catalog/Pages 2 0 R>>", "", "<</Type/Font/Subtype/Type1/BaseFont/Courier>>"]
    kids = []
    for pg in pages:
        lines = [f"{co['name']} statement"] + [f"{r[0]}  {r[1]}  {r[2]}  {r[3]}" for r in pg]
        stream = "BT /F1 9 Tf 12 780 Td 11 TL " + " ".join(f"({l}) Tj T*" for l in lines) + " ET"
        kids.append(len(objs) + 1)
        objs.append(f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 800]/Contents {len(objs) + 2} 0 R/Resources<</Font<</F1 3 0 R>>>>>>")
        objs.append(f"<</Length {len(stream)}>>\nstream\n{stream}\nendstream")
    objs[1] = f"<</Type/Pages/Kids[{' '.join(f'{k} 0 R' for k in kids)}]/Count {len(kids)}>>"
    pdf, offs = "%PDF-1.4\n", []
    for i, o in enumerate(objs):
        offs.append(len(pdf))
        pdf += f"{i + 1} 0 obj\n{o}\nendobj\n"
    x = len(pdf)
    pdf += f"xref\n0 {len(objs) + 1}\n0000000000 65535 f \n" + "".join(f"{o:010} 00000 n \n" for o in offs) + f"trailer\n<</Size {len(objs) + 1}/Root 1 0 R>>\nstartxref\n{x}\n%%EOF"
    name = f"{co['slug']}-statement-{rnd.randint(100, 999)}.pdf"
    open(os.path.join(ws, name), "w").write(pdf)
    pick = rnd.choice(clients)
    return {"ask": f"{name} is a printed statement from our {co['kind']}. Bring it in and tell me the total of the last number on each line for {pick}.", "answer": str(sum(r[3] for r in rows if r[1] == pick)), "rows": [len(pages)]}


MESSY = [big_orders, utf16_ledger, multi_sheet, title_block]


WORK = None  # set from --out: runs never write big files to /tmp


def run_case(binary, key, case, out):
    root = tempfile.mkdtemp(prefix=f"import-{case['name']}-", dir=WORK)
    data = os.path.join(root, "data")
    os.makedirs(data)
    e = tp.Ergon(binary, data, key)
    os.makedirs(e.workspace, exist_ok=True)
    if "make" in case:
        case = {**case, **case["make"](e.workspace, random.Random(case["seed"]))}
        path = None
    else:
        path = os.path.join(e.workspace, case["file"])
        with open(path, "w", newline="") as f:
            w = csv.writer(f, delimiter=case["sep"])
            w.writerow(case["header"])
            w.writerows(case["rows"])
        case["rows"] = [len(case["rows"])]
    before = {f: open(os.path.join(e.workspace, f), "rb").read() for f in os.listdir(e.workspace)}
    checks, said = {}, ""
    try:
        st, reply = e.call("POST", "/api/chat", {"message": case["ask"], "thread_id": "main"})
        msgs = reply.get("messages", []) if isinstance(reply, dict) else []
        said = next((m["content"] for m in reversed(msgs) if m.get("role") == "assistant"), "")
        st, db = e.call("GET", "/api/company/db?table=imports")
        checks["landed in the shared database"] = isinstance(db, dict) and db.get("total", 0) >= 1
        st, rows = e.call("GET", "/api/company/db?table=imported&limit=1")
        checks["right rows came in"] = isinstance(rows, dict) and rows.get("total") in case["rows"]
        checks["real files untouched"] = all(open(os.path.join(e.workspace, f), "rb").read() == b for f, b in before.items())
        flat = re.sub(r"[,\s]", "", said)
        checks["answer has the right number"] = case["answer"] in said or case["answer"] in flat or case["answer"].replace(".", "") in re.sub(r"[,.\s]", "", said)
    finally:
        e.stop()
        with open(os.path.join(out, case["name"] + ".md"), "a") as f:
            f.write(f"# {case['name']}\n\n{case['ask']}\n\nexpected {case['answer']}\n\n{said}\n\n")
        shutil.rmtree(root, ignore_errors=True)
    return {"case": case["name"], "checks": checks, "passed": all(checks.values())}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--key-file", required=True)
    ap.add_argument("--out", default=os.path.join(tp.HERE, "..", "evidence", "import"))
    ap.add_argument("--random", type=int, default=0, help="extra cases: random exports from the simulated companies' worlds")
    ap.add_argument("--office", type=int, default=0, help="extra cases: random Excel workbooks and printed PDFs (alternating)")
    ap.add_argument("--repeats", type=int, default=1, help="runs of each messy case, each on fresh random data")
    a = ap.parse_args()
    key = open(a.key_file).read().strip()
    os.makedirs(a.out, exist_ok=True)
    global WORK
    WORK = os.path.join(os.path.abspath(a.out), "work")
    os.makedirs(WORK, exist_ok=True)
    cases = CASES + [{"name": f.__name__.replace("_", "-") + f"-{i + 1}", "make": f, "seed": 100 * i + n} for i in range(a.repeats) for n, f in enumerate(MESSY)]
    import sim_world
    for i in range(a.random):
        co = sim_world.COMPANIES[i % len(sim_world.COMPANIES)]
        cases.append({"name": f"random-{co['slug']}-{i + 1}", "make": lambda ws, rnd, co=co: random_export(ws, rnd, co), "seed": 7000 + i})
    for i in range(a.office):
        co = sim_world.COMPANIES[i % len(sim_world.COMPANIES)]
        f = random_xlsx if i % 2 == 0 else random_pdf
        cases.append({"name": f"{f.__name__.replace('_', '-')}-{co['slug']}-{i + 1}", "make": lambda ws, rnd, co=co, f=f: f(ws, rnd, co), "seed": 9000 + i})
    results = []
    for c in cases:
        try:
            results.append(run_case(a.binary, key, c, a.out))
        except Exception as ex:  # noqa: BLE001 - one case crashing must not hide the others
            results.append({"case": c["name"], "checks": {"ran to the end": False}, "passed": False, "error": repr(ex)[:300]})
    lines = ["# Import unfamiliar and messy exports: real-model run", "", f"Model {tp.MODEL}. {time.strftime('%Y-%m-%d %H:%M UTC', time.gmtime())}. Passed {sum(r['passed'] for r in results)} of {len(results)}.", ""]
    for r in results:
        lines.append(f"## {r['case']}: {'PASS' if r['passed'] else 'FAIL'}")
        lines += [f"- {k}: {'yes' if v else 'NO'}" for k, v in r["checks"].items()] + [""]
    with open(os.path.join(a.out, "run-log.md"), "w") as f:
        f.write("\n".join(lines))
    print("\n".join(lines))
    sys.exit(0 if all(r["passed"] for r in results) else 1)


if __name__ == "__main__":
    main()
