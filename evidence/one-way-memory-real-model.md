# One way to remember and one way to get help, with the real model

Run 2026-12-08 00:52 on code at commit 2cddde689 with `scripts/real_model_proof.py` through OpenCode Go. Made-up company and data. Real server, agent loop, tools, ledger, cards and audit log.

## Result

- PASS: the chats finished
- PASS: the shared note reached the company
- PASS: the private note stayed private
- PASS: a colleague gets the shared note back
- PASS: no old tool name was needed
- PASS: parallel work went to helpers

Run: deepseek-v4.1-flash: 6 of 6 checks, 17 model calls (0 failed, 0 of them refused as busy, HTTP 429), 111536 tokens in, 8103 out, 114 s.

## What Ergon told the colleague

> Don't sign the delivery slip clean. What the company has learned to do here: photograph the pallet, short count and all, before anyone signs — that photo is the evidence the short-count claim is built on. Then write the shortage on the slip yourself (ordered vs. received, e.g. "12 bags ordered, 10 received") and have the driver sign next to it, rather than signing a slip that says the delivery was complete. Keep the driver's copy number, and ring or email the supplier's order desk the same day for a credit note or replacement, quoting the order, the delivery date and the short amount.
> 
> I looked for this delivery in company records — receipts, prices and the shared files — and found no record

## What the agents did

- answered: <｜DSML｜ calls> <｜DSML｜ invoke name="update_memory"> <｜DSML｜ parameter name="note" string="true">When a flour delivery arrives short, photograph the pallet before signing 
- answered: {"done":true,"summary":"Saved as a company-wide lesson so everyone's agent at the bakery gets it: when a flour delivery comes in short, photograph the pallet before signi
- answered: <｜DSML｜ calls> <｜DSML｜ invoke name="update_memory"> <｜DSML｜ parameter name="note" string="true">Erin likes her morning summary kept to three lines — short and to the poin
- answered: Kept just for you: your morning summary stays to three lines, short and to the point.
- memory_recall , "args": {"query": "flour delivery short supplier", "top": 8}}, {"tool": "query_company_db", "args": {"table": "waiting", "limit": 50}}, {"tool": "company_files", "args"
- query_company_db , "args": {"table": "waiting", "limit": 50}}, {"tool": "company_files", "args": {"action": "list", "q": "flour"}}, {"tool": "search_vault", "args": {"query": "flour deliv
- company_files , "args": {"action": "list", "q": "flour"}}, {"tool": "search_vault", "args": {"query": "flour delivery short receipt supplier", "limit": 10}}]}
- search_vault , "args": {"query": "flour delivery short receipt supplier", "limit": 10}}]}
- answered: <｜DSML｜ calls> <｜DSML｜ invoke name="query_company_db"> <｜DSML｜ parameter name="table" string="true">receipts</｜DSML｜ parameter> <｜DSML｜ parameter name="query" string="tru
- list_dir ,"args":{"path":"."}},{"tool":"company_files","args":{"action":"list"}},{"tool":"query_company_db","args":{"table":"clients","query":"flour","limit":10}},{"tool":"query_c
- company_files ,"args":{"action":"list"}},{"tool":"query_company_db","args":{"table":"clients","query":"flour","limit":10}},{"tool":"query_company_db","args":{"table":"prices","query":"
- query_company_db ,"args":{"table":"clients","query":"flour","limit":10}},{"tool":"query_company_db","args":{"table":"prices","query":"flour","limit":10}}]}
- query_company_db ,"args":{"table":"prices","query":"flour","limit":10}}]}
- answered: {"done":true,"summary":"Don't sign the delivery slip clean. What the company has learned to do here: photograph the pallet, short count and all, before anyone signs — tha
- answered: <｜DSML｜ calls> <｜DSML｜ invoke name="delegate"> <｜DSML｜ parameter name="subagent" string="true">communicator</｜DSML｜ parameter> <｜DSML｜ parameter name="task" string="true"
- write_file , "path": "flour-delivery-note.md", "content": "To: [SUPPLIER NAME] order desk\nSubject: Short flour delivery - 8 December 2026\n\nHello,\n\nOur flour delivery arrived th
- answered: {"done": true, "summary": "Drafted the short delivery-shortage note from Sam (office) and saved it to flour-delivery-note.md. Message text:\n\nTo: [SUPPLIER NAME] order d
- delegate ,"subagent":"communicator","args":{"task":"Write a short receiving-deliveries checklist for the warehouse/office: what to do when a delivery arrives, especially when it i
- write_file , "path": "receiving-deliveries-checklist.md", "content": "# Receiving Deliveries Checklist\n\n## Before you sign anything\n\n- [ ] Check the delivery against the order a
- answered: {"done": true, "summary": "Wrote a plain-English receiving-deliveries checklist (11 steps across three headings: before signing, short/damaged/wrong loads, paperwork and 
- read_file ,"args":{"path":"flour-delivery-note.md"}},{"tool":"read_file","args":{"path":"receiving-deliveries-checklist.md"}}]}
- read_file ,"args":{"path":"receiving-deliveries-checklist.md"}}]}
- emit_ui_card ,"card":{"kind":"SummaryCard","id":"flour-short-2files","topic":"email","title":"Short flour delivery: supplier note + receiving checklist","status":"Two files saved","su
- answered: {"done":true,"summary":"Both files are saved. Here is the supplier note, word for word: To: [SUPPLIER NAME] order desk Subject: Short flour delivery - 8 December 2026 Hel

## Not proven

Made-up company. One run; it shows the real model finds the new calls, not how often.
