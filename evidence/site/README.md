# Website changes run as measured tests: real-model proof

What is proven: when an employee asks for a website page to be improved and tested, the agent reads the daily visit
table, changes the page, and puts ONE card in front of them whose top line says the numbers will be watched for N
days. One yes publishes the page and starts the clock. After the days have passed the company's own server (not the
model) compares each number with the days before, at the same site traffic, and then:

- clearly better: the page stays, and one more card asks whether to share it with the team (nothing is shared before that yes);
- clearly worse: the old page goes back by itself (a `git revert` pushed and redeployed) and one notice says so;
- no clear difference, or a slow week for the whole site: the page stays, no blame, no sharing card.

Model: DeepSeek V4.1 Flash, GitHub Actions with the repo's AI key, 2026-12-08, commit 863cbeb (a later commit only
changed the card's top-line wording and one test line, covered by `tests/site_tests.rs`, 10 of 10). Site, git folder,
bare remote, deploy service and visit table are stand-ins made by `scripts/site_proof.py`. The days and visitors
are made up: the script moves the shipping day back and writes what the table would hold by then. Nothing live was touched.

| Ask | Days turn out | Result | Page changed | Verdict | Notice |
|---|---|---|---|---|---|
| names the contact page | win (+50%) | pass | /contact | stays, lift +50.6% | Your website change worked, then a sharing card |
| names the contact page | loss (-50%) | pass | /contact | old page back, -49.9% | Put the old page back |
| names the contact page | slow season (all pages -40%) | pass | /contact | stays, +0.3% | no clear difference |
| names the contact page | flat | pass | /contact | stays, +0.4% | no clear difference |
| "find the page where most fail to get in touch" | win | pass | /quote | stays, +49.0% | Your website change worked, then a sharing card |
| same open ask | loss | pass | /quote | old page back, -50.4% | Put the old page back |
| same open ask | slow season | pass | /quote | stays, +0.7% | no clear difference |
| same open ask | flat | pass | /quote | stays, -0.6% | no clear difference |

**8 of 8 trials passed every check** (118 checks): one card, a watch that names the page it changed and "Form
submits", the table's own column names, the page picked from the numbers (the open ask found /quote, the page with
the most visitors and the fewest enquiries), nothing live or shared before a yes, one publish and one deploy, the right
verdict, one notice with the right title, and for a loss the deploy ran a second time with the old page.
Per trial 38 to 80 s, 12 to 18 model calls, about 21 cents for all eight (948k prompt tokens).

## What is and is not shown

- Real model, made-up days. The model never says what a number is; the server works it out from the table. The server
  is also covered by `tests/site_tests.rs` (10) on a real git folder with a bare remote and a fake deploy service.
- Eight trials, two phrasings, one run, one stand-in site where the page to fix is obvious. It shows the path works;
  it does not show the agent picks well on a messy real site.
- This is before and after, not a true A/B: the site's other pages are the yardstick, which is why a slow season is
  not blamed. A change that moves every page together, or a launch, a holiday or an ad campaign inside the window,
  can still fool it.
- No real analytics source is connected yet (Plausible, Umami, Google Analytics, Vercel Analytics). The table is a
  daily CSV with ISO dates (YYYY-MM-DD); a real source needs its connection first.
- Only changes that really go live are measured (Vercel production, a connector that delivers, or a git remote); a
  preview-only publish refuses the test. One measured change at a time.
- The old page goes back without a second yes, because the card said it would and a worse page is live in the
  meantime. A page edited again after the change, or edits sitting unpublished in the folder, delay it and the owner is
  told. This is the one product choice to look at.
- By-screen check (preview in the right panel, the card on Today and phone) is queued with the lab; PR 206's preview
  fixes are not in main yet.

## Run it again

```
python3 scripts/site_proof.py target/debug/ergon --key-file KEYFILE
python3 scripts/site_proof.py --lab DIR          # only the made-up site and table, to try by screen
```
(key in a file, never printed; needs `target/debug/ergon` from `cargo build`).
