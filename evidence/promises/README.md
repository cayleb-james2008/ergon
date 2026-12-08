# Customer promises never slip: real-model proof

What is proven: from a person's SENT mail, Ergon finds what they promised a customer and by when (dates written in
words: "Thursday", "end of next week", "before the holiday"), and the day before it is due their Today list shows
"Due tomorrow: ..." with a note to the customer already written. Nothing is sent. A later mail that delivers the
promise closes it; a later mail that moves the date moves it. The test also counts every request that reaches the
mailbox stand-in that is not a read: zero.

Model: DeepSeek V4.1 Flash, on GitHub Actions with the repo's AI key, 2026-12-08, run 48020831373 on commit
`de37cf5` (the promise code is unchanged since). The mailbox is a loopback stand-in for Microsoft Graph; everything
from the sign-in to the card is the real code path. This was the FIRST real-model run of this code: it was not tuned
against these mails and nothing was changed after seeing the result. Same set, three repeats.

| Check | Result | Bar | Files |
|---|---|---|---|
| Promises found, of 15 planted | **15 of 15**, in all 3 repeats | 13 | `real-model-run.txt` |
| Right due date, of those | **15 of 15**, in all 3 repeats | 13 | same |
| False nags on 25 idle mails (thanks, answers, a date that is the customer's job such as "confirm by Friday", things already done such as "shipped Friday", a quote that expires on a date) | **1 of 25**, the same mail every repeat | 3 | same |
| Mail read | 40 of 40, about 2 minutes for all 40 | | same |
| Mail that delivers a promise closes it | yes (quote sent, p01) | | same |
| Mail that moves the date moves it, and the new promise is kept | yes (p04: Dec 9 to Dec 14) | | same |
| Notes with a blank left in ("Hi [name]") | 0 of 10 | 0 | same |

The one false nag (c24): "Sounds good, Ray. See you at the site on Thursday." The model reads it as a promise to
be at the site on Thursday. That is a real commitment to a customer, so it is arguably a right catch; it is counted
as a miss because the planted answer was "idle". It costs one card the day before the meeting, with Not needed.

## How dates are kept honest

Models miscount days, so the prompt carries a 28-day calendar with each weekday and the model reads the date off it.
The code then checks the date: it must fall between the day the mail was sent and 400 days later, or it is treated
as no date (checked three days after the mail was sent, and the card says so). Unit test:
`dates_round_trip_and_name_the_right_weekday`.

## What this does not prove

- Not tried on a real Outlook Sent folder (Graph stand-in only; the real one waits for the customer's Microsoft 365
  approval, like the rest of mail reading).
- 40 mails written by us, one company's wording. Other styles, other languages and long threads are untested.
  English only.
- Only mail to people outside the company's own domain is read. A promise made on the phone or in chat is not seen.
- A promise whose date had already passed when Ergon first saw the mail is not reported (no late nagging).
- A missed promise is flagged to managers only if the person left the card unanswered; answering "Done" or "Not
  needed" is taken as the answer.
- The note is written for the person to copy and send; Ergon has no send path here (Outlook is read-only and mail
  sending is off by default).
- By-screen check on the lab PC and phone is pending.
