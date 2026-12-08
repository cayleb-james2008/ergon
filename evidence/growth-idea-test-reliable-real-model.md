# Idea tests: a plain ask ends in the one card, and faster

Run 2026-12-08 on GitHub with `scripts/real_model_proof.py --only reliable` (3 wordings x 2 each, a fresh person per run), real model deepseek-v4.1-flash through OpenCode Go, on made-up data: 6,000 messy orders in `orders-2026.xlsx`. The same six asks were run on the code before the change (base 0597b021a) and after it, in parallel on the same box.

The wordings: explicit (four numbered ideas and a spending cap), loose ("Our export is orders-2026.xlsx. Test four ways to raise average order value: free shipping code, bundle code, loyalty points, a postcard mailing"), plain ("Which promo gets people to spend more? Try free shipping, the bundle deal, loyalty points and a postcard mailing on orders-2026.xlsx").

A run passes when the person gets exactly ONE card, and its lines for the three promo codes each carry the rule, the row count (771, 723, 809) and the lift (+15.2%, +30.6%, -2.4%) the independent sums give.

| | Before | After |
|---|---|---|
| Ended in the one right card | 3 of 6 (the other 3: no card at all, the agent counted by hand and wrote its own summary) | 6 of 6 |
| Seconds per run (median / slowest) | 162 / 265 | 53 / 151 |
| Model calls per run (median) | 33 | 18 |
| Tokens in, all six runs | 2.17 million | 0.84 million |

## What changed it

- The first call, `run_experiments`, can be made at once. With only the data path it hands back the columns and what is in them, so the agent no longer reads and cleans the file first.
- Every idea's helper gets that same data, so none looks it up again.
- A spending cap is optional (default $1.00).
- The prompt tells the agent to start with that call, and an agent that finishes by hand after looking at data is sent back once.

## Not proven

- Six runs a side. The model's answers vary; read the counts, not one run.
- In one "plain" run the agent gave the postcard idea a line on the rows no promo claimed ("+0.0%", 2764 rows where Promo Code is blank), a measurement of nothing it could test. The card says which rows were used, so it can be seen, but it is not stopped.
- The by-screen check on the Windows build is run separately by the lab.
