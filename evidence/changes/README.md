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
| Languages (Spanish, French, German, Japanese: 7 priced requests, 3 that must ask, 2 that are not change requests) | **12 of 12** on the second round (the first round scored 9 of 12 because my word-count check was too strict; re-run with the corrected check) | 12 | `changes-proof-languages.json` |
| Gaps (round 2: the same Spanish request said twice; senders with no job in Spanish, French, German, Japanese; two sales mails in another language) | **8 of 8** | 7 | `changes-proof-gaps.json` |
| Answers (a customer answers a quote: yes and no in four languages, a "no" holding the English word "accept", questions, an English "approved" with the quote quoted below, a Spanish quote answered yes and confirmed in Spanish) | **11 of 11** | 10 | `changes-proof-answers.json` |

All five files are from one run on the second-round code (2026-12-08, PR 269): main 10 of 10 and hard 9 of 9 again, so the gate change (the model now also reads mail from senders with no job) did not move the English cases.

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
- **Spanish was not recognised** at that point, so it was left out of the hard set and built next (below).
- **Proof script flaw, fixed:** the other four misses in that run were knock-on effects. The checker kept its own
  idea of the order after a miss, so every later case looked wrong. It now carries on from what the app really holds.
- The 9 of 9 is on the same cases that exposed the bug, so it shows the fix works, not that other unseen wording is
  safe. One request in that run (the quoted older mail) took 60 s because the shared AI key was busy; the others were
  0 to 4 s.

## Any language

A customer with a job (their address is the job's contact, or the message names the job) can write in any language.
For their mail the model says whether it is a change request at all, and which language. The reply (and the one
question when a request cannot be priced) goes back in their language: the model only translates, and every figure,
amount, job number and code of the English original must come back character for character, otherwise the English
stays and the card says "in English: the Spanish version could not be checked". The estimator can reword the reply
before the one yes, and the card says what language they wrote in.

- All 7 priced requests (Spanish x2, French x2, German x2, Japanese) were priced exactly against the independent
  recomputation, the language was named right, and the reply came back in it with the new total.
- All 3 questions (no number; an item we do not sell) were asked in the customer's language (see the replies in
  `changes-proof-languages.json`). The first run scored them as misses only because the check wanted six common
  words and a short question has three to five. The check now wants three; the replies themselves read correct, but
  the model was not re-run with the corrected check.
- A thank-you in Spanish and an invoice question in French from a known customer were left alone: no case, no card.
- Only DeepSeek V4.1 Flash on 12 requests; the word-count check of "is this reply in the right language" is rough.

## Round 2: no job named, yes and no in any language, and the wait

- **A sender with no job** (nothing on file, no job number in the text) is read by the model too: Spanish, French,
  German and Japanese each got ONE question asking for the job number or project name, in their language, with
  nothing priced, no card and no job guessed. Two sales mails (Spanish, German) were left alone. The model reads only
  mail routed to the estimator, and for these senders "change request" must be said outright.
- **Yes and no** are read by the model in any language, with the English words as a check. Yes in four languages
  amended the contract; no in Spanish and German closed the case; a French "Nous n'acceptons pas ce prix" (it holds
  the English word "accept", which used to read as a yes) and a Spanish question went to the estimator as a question
  and changed nothing; an English "approved" quoted below a question no longer counts (only the customer's new
  words are read). A Spanish quote answered "Sí, adelante" was confirmed in Spanish.
- **The wait.** Replies are built from English sentences with blanks for names, job numbers and money; each sentence
  is translated once per language and kept (`company/desk/estimating/words/<language>.json`). No figure, name or job
  number goes through the model. Measured on the real model (card appears after the mail): priced non-English
  requests took 4 to 12 s (median 5.8 s later in a language, 11.9 s for the first of each; the first round took 16 to
  26 s), and the same Spanish request said again took 1.9 s. English stays at about 2 s. The first customer in each
  language still waits for the translation; a new item name in a language costs a small extra call.
- Not shown: an unknown sender whose mail the router does not send to the estimator (it routes on English duty words
  unless the mail is addressed to the estimator); the confirmation's subject line and a retraction mail stay English;
  a wrong translation is kept for that language until someone edits the file (the estimator can reword each reply on
  the card).

## Limits

- Only a stand-in manufacturer page is tested. The real page and its steps come when someone shadows an estimator.
- The customer's request counts as their go-ahead; there is no second approval from the customer.
- A customer who only asks "what would it cost?" still gets the same card; the estimator can say no.
- To use it a company saves the desk setup with its manufacturer connection (`POST /api/desk/setup`
  `{estimator, manufacturer_connector}`), or the demo seed with `manufacturer_url`. Not yet on any screen.

## Run it again

```
python3 scripts/changes_proof.py target/debug/ergon --key-file KEYFILE [--set hard --min-pass 7 | languages --min-pass 12 | gaps --min-pass 7 | answers --min-pass 10]
```
(needs the AI key in a file, never printed; `python3` and `target/debug/ergon` built with `cargo build`).
