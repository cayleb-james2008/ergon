# Office desk demo scripts

Three tools, three kinds of people, one shared company database. All data is made up. Every claim below is
backed by `tests/desk_demo.rs` (run with `cargo test --test desk_demo`) and by a recorded run of the real
program: `evidence/desk/screenshots/run.txt`, `evidence/desk/transcript.txt` and `evidence/desk/screenshots/`.
Re-record with `node evidence/desk/record.mjs <ergon-binary> <out-dir>`.

Setup: an admin loads the demo with `POST /api/desk/demo/seed` and the mailbox to send from
(`{"smtp": {host, port, security, username, password, from}}`; any SMTP account works, including a throwaway
test mailbox). Then open **Office desk** in the left rail.

## 1. Warehouse board (for the warehouse team)
The shared board of lines A to S that staff and agents update. Source and tests live in the board's own repo
(unit 121/121, browser tests 102 pass). Run it with `VITE_BACKEND=demo npx vite` for test data, no network.
Walk-through: open the board, change a job's status, watch a second window update within seconds, then show the
phone-size view.

## 2. Automatic estimating (for the estimator)
Say: "A customer emails a change. The estimator only verifies at the end."
1. Pick **Draft for approval**, click *Customer asks Joe for a price change*. Joe is an account exec, so his agent
   hands it to Dana (the estimator) and says why. The price is worked out from the price book in exact cents and a
   reply is drafted. Nothing has been sent yet (Estimates tab shows "reply held").
2. Switch to Dana, approve. Only now does the email leave.
3. The customer replies "Approved". The agent amends the contract (v2), emails the new contract as an attachment,
   and leaves Dana one **Verify** button. Approve it: the contract is marked verified. Deny it instead and the
   contract goes back to its earlier terms and a retraction email waits for Dana's approval.
4. Pick **Send automatically** and run it again with the bleacher request: the reply goes out with no approval, and
   Dana still gets the end-of-process verification.
Safety to point out: if a request is unclear ("we need 40 chairs": add or total?) or the sender matches no contract,
the agent never guesses a price. It drafts a question for a human, even in auto mode.

## 3. Company mail routing (for everyone)
Say: "Every agent sees all company mail, so nothing lands with the wrong person, and nobody sees more than they need."
1. *Install date lands with Joe*: Joe's agent recognises Sasha's job and routes it to Sasha, with the reason.
2. *Past-due invoice lands with Marcus* goes to Lena. *Damaged pallets land with Lena* goes to Marcus.
3. In **Company mail**, switch "Viewing as" between Sasha, Lena, Dana and Joe. Each sees only their own mail; a
   person whose duties are touched gets a one-line heads-up without the message. Dana sees none of these.
4. Tick **Audit view** (admin) to show the full log.
Safety: ambiguous mail stays with its recipient and is flagged "agent unsure"; mail is routed at most once.

## What is simulated, honestly
- Incoming mail arrives through `POST /api/desk/inbound` (the same fields a mail connector delivers); it is not yet
  wired to the live inbox poller.
- Matching of items and owners is rule-based on the price book and employee duty list, not a language model, so it
  is exact and testable. A model can be added for free-form wording later.
- Outbound mail is real SMTP; the tests and recording use a loopback mailbox that keeps every message.
