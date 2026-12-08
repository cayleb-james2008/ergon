# Website change requests: real-model proof

What is proven: a customer's change request (email, or website form with the job number in the text) becomes ONE card
for the estimator. One yes files the change with the manufacturer's page, updates the quote and tells the customer,
in that order. Nothing leaves before the yes. The model only reads the mail; every price is exact integer cents from
the price book, and each case below is checked against a separate re-computation of the price rules.

Model: DeepSeek V4.1 Flash, on GitHub Actions with the repo's AI key, 2026-12-08. Manufacturer page, mailbox and
company are stand-ins (`scripts/mock_portal.py`, a mail catcher, demo price book and contract).

| Set | Result | Bar | Files |
|---|---|---|---|
| Main (10 ordinary and ambiguous requests) | **10 of 10**, twice (before and after the fix below) | 9 | `changes-proof-main.json` |
| Hard (9: planted instruction, self-correction, percentage, quoted older mail, whole item cancelled, other customer's job number, two vague/unknown items, two items at once) | **9 of 9** after the fix | 7 | `changes-proof-hard.json` |
| Hard, first run (before the fix) | **4 of 10** | 7 | `changes-proof-hard-first-run.json` |

Every case checks: nothing sent before the yes, exactly one card, price and quantities match the re-computation,
a warning when the sender is not the job's contact, change filed once, quote at the new total and verified, and the
customer's reply goes to the right address with the new total. Cases that must ask (no number, date only, unknown
sender, item we do not sell, one item vague) must end as one question with nothing priced and no card.

## What the first hard run found (honest account)

- **Real bug, fixed:** "increase the desks by 50%" was read by the plain parser as 50 more desks (30 to 80, a
  $8,160 change instead of $2,475.00). A card would have shown it to the estimator, but it was wrong. A clause with
  `%` or "percent" now goes to the model, which works the new total out from the order. Test:
  `tests/desk_demo.rs::parser_reads_real_phrasing_and_refuses_to_guess` (fails without the fix, checked) and
  `tests/desk_changes.rs::unusual_words_are_read_by_the_model_and_priced_by_exact_maths`.
- **Not supported, left out of the scored set:** a Spanish request ("agreguen 10 sillas", subject "Cambio de
  pedido") is not recognised as a change request. It is not acted on; it stays ordinary mail for a person. Change
  requests are English-only for now.
- **Proof script flaw, fixed:** the other four misses in that run were knock-on effects. The checker kept its own
  idea of the order after a miss, so every later case looked wrong. It now carries on from what the app really holds.
- The 9 of 9 is on the same cases that exposed the bug, so it shows the fix works, not that other unseen wording is
  safe. One request in that run (the quoted older mail) took 60 s because the shared AI key was busy; the others were
  0 to 4 s.

## Limits

- Only a stand-in manufacturer page is tested. The real page and its steps come when someone shadows an estimator.
- The customer's request counts as their go-ahead; there is no second approval from the customer.
- A customer who only asks "what would it cost?" still gets the same card; the estimator can say no.
- To use it a company saves the desk setup with its manufacturer connection (`POST /api/desk/setup`
  `{estimator, manufacturer_connector}`), or the demo seed with `manufacturer_url`. Not yet on any screen.

## Run it again

```
python3 scripts/changes_proof.py target/debug/ergon --key-file KEYFILE [--set hard --min-pass 7]
```
(needs the AI key in a file, never printed; `python3` and `target/debug/ergon` built with `cargo build`).
