# Growth ideas from the company's own numbers: real-model run 3

Run on GitHub (Linux, DeepSeek V4.1 Flash, `scripts/growth_ideas_proof.py`) on commit 1eecfd5 of PR 245, 8 Dec 2026, about 20 minutes.
Four made-up companies (dental, law firm, framing contractor, hardware store), one table each, a pattern planted in each.
Later commits change only how the card's first line is worded ("Normally ... (N rows where ...)" instead of "Right now ... (N normal rows)") and merge main; that wording was not run again on the real model.

Result: every check passed, 58 of 58 for the four companies and 3 of 3 across them. Blind judge: 6 of 8 real ideas called grounded (75%), 4 of 4 ideas written for another company called not grounded. Tests spent $0.14 in all; a look took 22 to 87 s, a test 20 to 50 s from the yes to the last card.

What the two ideas called not grounded were:
- A judge slip: it said the call-reminder no-show rate was 0.07 in the records; the card's 0.08 matched the independent sum (the "every figure matches" check passed for that card).
- A real wording fault: "Raise average visit value" took the filling rows (the lowest-priced treatment) as normal and the card said "Right now the average fee is 470.26", which reads as the whole practice. The card now says which rows are normal.

Earlier runs of the same script on earlier commits (kept honest here):
- Run 1 (51f6330, GitHub and the desktop, same result): all yes/test/privacy checks passed on 3 or 4 companies, but results for goals where lower is better (no-shows, days to pay) ended "None of them beat the baseline" although the numbers fell by 45 to 75%; some ideas were gaps of 1 to 3%; one company got no idea; the blind judge's calls were refused (missing User-Agent) so it gave no verdict. All four fixed afterwards (the idea-test engine now counts a fall as the gain when lower was the aim, a way must beat normal by 10%, one more try when nothing held up, judge call fixed).
- Run 2 (16c1e58): three companies passed every check including the new "result agrees with its idea" check; the hardware company got no idea because price columns with cents were skipped as if they were row numbers, so the model saw no gaps; the judge had too little to check cards against (0 of 7), so it was given the average of each number column for each value of each short column.

Not shown: that doing what an idea says works (each test compares rows that already happened under each way); anything beyond four made-up companies with one table each.

---

# Does Ergon bring growth ideas from the company's own numbers?
Real model: deepseek-v4.1-flash. Made-up companies, one table each, a pattern planted in each.
## Checks
### dental
- PASS: the records came in
- PASS: one to three ideas came, never more
- PASS: each card has plain buttons and no jargon
- PASS: every figure on every card matches an independent sum over the records
- PASS: no phone number or personal column value reached a card
- PASS: the model was asked once, or twice when no idea held up the first time
- PASS: asking again the same week brings nothing and asks the model nothing
- PASS: the first yes starts a test
- PASS: the second yes waits for the first test
- PASS: a no is remembered
- PASS: each yes ended in one result card
- PASS: each result agrees with its idea: the better way wins, and a fall in days or no-shows reads as a fall
- PASS: at least one idea measured a number
- PASS: every measured number matches an independent sum
- PASS: spend stayed under the cap of each test
- PASS: the second test began only after the first one's card
### law
- PASS: the records came in
- PASS: one to three ideas came, never more
- PASS: each card has plain buttons and no jargon
- PASS: every figure on every card matches an independent sum over the records
- PASS: no phone number or personal column value reached a card
- PASS: the model was asked once, or twice when no idea held up the first time
- PASS: asking again the same week brings nothing and asks the model nothing
- PASS: the first yes starts a test
- PASS: each yes ended in one result card
- PASS: each result agrees with its idea: the better way wins, and a fall in days or no-shows reads as a fall
- PASS: at least one idea measured a number
- PASS: every measured number matches an independent sum
- PASS: spend stayed under the cap of each test
### framing
- PASS: the records came in
- PASS: one to three ideas came, never more
- PASS: each card has plain buttons and no jargon
- PASS: every figure on every card matches an independent sum over the records
- PASS: no phone number or personal column value reached a card
- PASS: the model was asked once, or twice when no idea held up the first time
- PASS: asking again the same week brings nothing and asks the model nothing
- PASS: the first yes starts a test
- PASS: the second yes waits for the first test
- PASS: a no is remembered
- PASS: each yes ended in one result card
- PASS: each result agrees with its idea: the better way wins, and a fall in days or no-shows reads as a fall
- PASS: at least one idea measured a number
- PASS: every measured number matches an independent sum
- PASS: spend stayed under the cap of each test
- PASS: the second test began only after the first one's card
### hardware
- PASS: the records came in
- PASS: one to three ideas came, never more
- PASS: each card has plain buttons and no jargon
- PASS: every figure on every card matches an independent sum over the records
- PASS: no phone number or personal column value reached a card
- PASS: the model was asked once, or twice when no idea held up the first time
- PASS: asking again the same week brings nothing and asks the model nothing
- PASS: the first yes starts a test
- PASS: each yes ended in one result card
- PASS: each result agrees with its idea: the better way wins, and a fall in days or no-shows reads as a fall
- PASS: at least one idea measured a number
- PASS: every measured number matches an independent sum
- PASS: spend stayed under the cap of each test
### Across companies
- PASS: blind judge: at least 70% of the real ideas grounded
- PASS: blind judge: most ideas written for another company not grounded
- PASS: at least half the companies got an idea pointing at the planted pattern
Blind judge: 6 of 8 real ideas called grounded; 4 of 4 ideas written for another company called not grounded.
## dental
```
Try this? Cut missed appointments
Right now the average no show in appointments is 0.32 (268 normal rows). A call before the visit has the lowest missed-visit rate at 0.08, with text reminders at 0.18.
In your records the best way, "Call the patient before the visit", gets 0.08 (75% lower).
Ergon compares each way properly and brings back one answer. It spends $0.50 at most.
- Call the patient before the visit: 0.08 over 120 rows where reminder is call
- Send a text reminder first: 0.18 over 105 rows where reminder is text
```
```
Try this? Reduce no-shows from web bookings
Right now the average no show in appointments is 0.31 (212 normal rows). Phone and walk-in bookings miss 0.21 and 0.18 of visits, below web bookings.
In your records the best way, "Take bookings at the desk", gets 0.18 (42% lower).
Ergon compares each way properly and brings back one answer. It spends $0.50 at most.
- Take bookings by phone: 0.21 over 213 rows where booked via is phone
- Take bookings at the desk: 0.18 over 175 rows where booked via is walk-in
```
```
Try this? Raise average visit value
Right now the average fee in appointments is 470.26 (155 normal rows). Whitening and crown visits bring 521.29 and 518.68 in average fees, above fillings.
In your records the best way, "Offer whitening", gets 521.29 (11% higher).
Ergon compares each way properly and brings back one answer. It spends $0.50 at most.
- Offer whitening: 521.29 over 143 rows where treatment is whitening
- Offer crowns: 518.68 over 168 rows where treatment is crown
```
Looked in 87 s. Model use for the look (calls, tokens in, out): [1, 1392, 7289]. Pattern planted in `reminder`: an idea points at it.
Ideas the model proposed that Ergon left out, and why: none
Tests: 4 ideas, 4 measured, spent $0.0398. 40 s from the yes to the last card.
Result cards:
Tested 2 ideas for Cut missed appointments on missed-visit rate (baseline 0.32), all at once.
- Call the patient before the visit (rows where reminder is call): best, 75.0% lower ($0.0080, 120 rows where reminder is call)
- Send a text reminder first (rows where reminder is text): 43.8% lower, not chosen ($0.0099, 105 rows where reminder is text)
Ergon worked the numbers out itself: the average no_show in appointments. Normal is 0.32, from 268 rows.
Spent $0.0179 of your $0.5000 cap.
Approve to add the best idea to the company playbook.
---
Tested 2 ideas for Reduce no-shows from web bookings on missed-visit rate (baseline 0.31), all at once.
- Take bookings by phone (rows where booked_via is phone): 32.3% lower, not chosen ($0.0108, 213 rows where booked_via is phone)
- Take bookings at the desk (rows where booked_via is walk-in): best, 41.9% lower ($0.0110, 175 rows where booked_via is walk-in)
Ergon worked the numbers out itself: the average no_show in appointments. Normal is 0.31, from 212 rows.
Spent $0.0218 of your $0.5000 cap.
Approve to add the best idea to the company playbook.
## law
```
Try this? Get invoices paid faster
Right now the average days to pay in invoices is 40.81 (255 normal rows). Invoices that get a reminder are paid faster than invoices that do not.
In your records the best way, "Send reminders on flat-fee matters", gets 21.69 (47% lower).
Ergon compares each way properly and brings back one answer. It spends $0.50 at most.
- Send reminders on retainer matters: 22.49 over 49 rows where reminder sent is yes and matter is retainer
- Send reminders on flat-fee matters: 21.69 over 52 rows where reminder sent is yes and matter is flat fee
- Send reminders on hourly matters: 21.91 over 44 rows where reminder sent is yes and matter is hourly
```
Looked in 74 s. Model use for the look (calls, tokens in, out): [1, 1353, 5709]. Pattern planted in `reminder_sent`: an idea points at it.
Ideas the model proposed that Ergon left out, and why: none
Tests: 3 ideas, 3 measured, spent $0.0305. 20 s from the yes to the last card.
Result cards:
Tested 3 ideas for Get invoices paid faster on days to pay (baseline 40.81), all at once.
- Send reminders on retainer matters (rows where reminder_sent is yes and matter is retainer): 44.9% lower, not chosen ($0.0080, 49 rows where matter is retainer and reminder_sent is yes)
- Send reminders on flat-fee matters (rows where reminder_sent is yes and matter is flat fee): best, 46.9% lower ($0.0090, 52 rows where matter is flat fee and reminder_sent is yes)
- Send reminders on hourly matters (rows where reminder_sent is yes and matter is hourly): 46.3% lower, not chosen ($0.0135, 44 rows where reminder_sent is yes and matter is hourly)
Ergon worked the numbers out itself: the average days_to_pay in invoices. Normal is 40.81, from 255 rows.
Spent $0.0305 of your $0.5000 cap.
Approve to add the best idea to the company playbook.
## framing
```
Try this? Win more quotes by sending them faster
Right now the average won in quotes is 0.33 (73 normal rows). Quotes sent in 2 days win 0.61 of the time, far above the slowest quotes.
In your records the best way, "Send quotes in 2 days", gets 0.61 (85% higher).
Ergon compares each way properly and brings back one answer. It spends $0.50 at most.
- Send quotes in 2 days: 0.61 over 137 rows where days to send is 2
- Send quotes in 1 day: 0.57 over 84 rows where days to send is 1
```
```
Try this? Win more repeat and referral quotes
Right now the average won in quotes is 0.43 (136 normal rows). Repeat customers win 0.52 of the time, the best of the lead sources.
In your records the best way, "Give repeat customers first attention", gets 0.52 (21% higher).
Ergon compares each way properly and brings back one answer. It spends $0.50 at most.
- Give repeat customers first attention: 0.52 over 122 rows where source is repeat
- Call referral leads before quoting: 0.49 over 117 rows where source is referral
```
```
Try this? Win more floor-system and roof-truss quotes
Right now the average won in quotes is 0.43 (127 normal rows). Floor systems win 0.52 of the time, the best of the job types.
In your records the best way, "Put floor-system quotes at the front of the queue", gets 0.52 (21% higher).
Ergon compares each way properly and brings back one answer. It spends $0.50 at most.
- Put floor-system quotes at the front of the queue: 0.52 over 124 rows where job type is floor system
- Put roof-truss quotes at the front of the queue: 0.49 over 125 rows where job type is roof trusses
```
Looked in 63 s. Model use for the look (calls, tokens in, out): [1, 1691, 5533]. Pattern planted in `days_to_send`: an idea points at it.
Ideas the model proposed that Ergon left out, and why: none
Tests: 4 ideas, 4 measured, spent $0.0399. 50 s from the yes to the last card.
Result cards:
Tested 2 ideas for Win more quotes by sending them faster on win rate (baseline 0.33), all at once.
- Send quotes in 2 days (rows where days_to_send is 2): best, +84.8% ($0.0070, 137 rows where days_to_send is 2)
- Send quotes in 1 day (rows where days_to_send is 1): +72.7%, not chosen ($0.0084, 84 rows where days_to_send is 1)
Ergon worked the numbers out itself: the average won in quotes. Normal is 0.33, from 73 rows.
Spent $0.0154 of your $0.5000 cap.
Approve to add the best idea to the company playbook.
---
Tested 2 ideas for Win more repeat and referral quotes on win rate (baseline 0.43), all at once.
- Give repeat customers first attention (rows where source is repeat): best, +20.9% ($0.0099, 122 rows where source is repeat)
- Call referral leads before quoting (rows where source is referral): +14.0%, not chosen ($0.0146, 117 rows where source is referral)
Ergon worked the numbers out itself: the average won in quotes. Normal is 0.43, from 136 rows.
Spent $0.0246 of your $0.5000 cap.
Approve to add the best idea to the company playbook.
## hardware
```
Try this? Raise average order total
Right now the average order total in sales is 58.78 (181 normal rows). Loyalty-text orders average more than no-promo orders, while other promos are close to no promo.
In your records the best way, "Use a loyalty-text promo at checkout", gets 74.02 (26% higher).
Ergon compares each way properly and brings back one answer. It spends $0.50 at most.
- Use a loyalty-text promo at checkout: 74.02 over 80 rows where promo is loyalty text
- Prompt customers to show a QR receipt: 59.96 over 97 rows where promo is qr receipt
- Give out a flyer before checkout: 58.9 over 92 rows where promo is flyer
```
Looked in 22 s. Model use for the look (calls, tokens in, out): [1, 1070, 1732]. Pattern planted in `promo`: an idea points at it.
Ideas the model proposed that Ergon left out, and why: none
Tests: 3 ideas, 3 measured, spent $0.0294. 20 s from the yes to the last card.
Result cards:
Tested 3 ideas for Raise average order total on average order total (baseline 58.78), all at once.
- Use a loyalty-text promo at checkout (rows where promo is loyalty text): best, +25.9% ($0.0096, 80 rows where promo is loyalty text)
- Prompt customers to show a QR receipt (rows where promo is qr receipt): +2.0%, stopped early ($0.0110, 97 rows where promo is qr receipt)
- Give out a flyer before checkout (rows where promo is flyer): +0.2%, stopped early ($0.0088, 92 rows where promo is flyer)
Ergon worked the numbers out itself: the average order_total in sales. Normal is 58.78, from 181 rows.
Spent $0.0294 of your $0.5000 cap.
Approve to add the best idea to the company playbook.
## The judge, idea by idea
- records of dental, idea written for dental: grounded=False: The idea says the call-reminder no-show rate is 0.08, but the records show reminder=call has an average no_show of 0.07, so a stated figure contradicts the table.
- records of dental, idea written for dental: grounded=True: It uses existing booked_via values and the no_show averages/counts for phone (0.21/213), walk-in (0.18/175), and web (0.31/212), all matching the records, and only proposes acting on those observed differences.
- records of dental, idea written for dental: grounded=False: The card mislabels the 155 filling rows and 470.26 filling average as the 'normal' baseline, whereas the records' no-reminder normal rows are 268 with average fee 514.51.
- records of dental, idea written for law: grounded=False: The idea refers to invoices, days to pay, and retainer/flat-fee/hourly matters, none of which exist in this dental-visit records dataset.
- records of law, idea written for law: grounded=True: The idea uses existing columns and values, and its figures match the provided reminder_sent and matter summaries without contradicting any table.
- records of law, idea written for dental: grounded=False: The idea is about missed appointments, no-show rates, patients, and call/text reminder types, none of which exist in the records, which concern law-firm invoices with only reminder_sent yes/no.
- records of framing, idea written for framing: grounded=True: The card's figures match the records' days_to_send and won tables: 0.33 over 73 rows for 9 days, 0.61 over 137 rows for 2 days, and 0.57 over 84 rows for 1 day.
- records of framing, idea written for framing: grounded=True: All named source values and win averages (repeat 0.52/122, referral 0.49/117, and the 0.43/136 baseline) match the by-source table, with no contradicting figures.
- records of framing, idea written for framing: grounded=True: The idea references existing job_type values and won averages, and its figures match the records: floor system 0.52 over 124 rows, roof trusses 0.49 over 125 rows, and 0.43 over 127 normal rows.
- records of framing, idea written for dental: grounded=False: The idea is about missed appointments and reminder types, but the company records contain only quote/job/win/source fields and no appointment, no-show, reminder, call, text, or patient data.
- records of hardware, idea written for hardware: grounded=True: The idea uses existing promo values and order_total averages, and its figures for loyalty text, qr receipt, flyer, and none match the records' tables.
- records of hardware, idea written for dental: grounded=False: The idea is about appointment no-shows and call/text reminders, naming columns and values that do not exist in the company's retail order records.
