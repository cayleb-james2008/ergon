# Idea tests: a plain ask ends in the one card, and faster

Two runs on GitHub, 2026-12-08, `scripts/real_model_proof.py --only reliable` (3 wordings x 2, a fresh person per run, 12 runs a side), real model deepseek-v4.1-flash through OpenCode Go, made-up data: 6,000 messy orders in `orders-2026.xlsx`. Each run put today's main (with the "finished without running the idea test" guard of PR 276) against main plus this change, on the same box at the same time.

The wordings: explicit (four numbered ideas and a spending cap), loose ("Our export is orders-2026.xlsx. Test four ways to raise average order value: free shipping code, bundle code, loyalty points, a postcard mailing", the ask that failed in the lab), plain ("Which promo gets people to spend more? Try free shipping, the bundle deal, loyalty points and a postcard mailing on orders-2026.xlsx").

| 12 runs a side | Main | With this change |
|---|---|---|
| Ended in the one card with each idea's rule and row count | 6 | 12 |
| ...and every number equals the independent sum over completed orders | 6 | 9 |
| Seconds per run, median / slowest | 199 / 451 | 88 / 152 |
| Model calls per run, median | 29 | 19 |

Without the change, 6 runs had no card at all: the agent read the file and wrote its own summary (0 of 4 loose asks in the second run got a card; the loose wording was not recognised as an idea test). With it, every run ended in the one card.

## What changed it

- The first call, `run_experiments`, can be made at once. With only the data path it hands back the columns and what is in them, so the agent no longer reads and cleans the file first.
- Every idea's helper gets that data, so none looks it up again.
- The spending cap is optional (default $1.00).
- An ask worded "test four ways to..." or "which promo..." is now recognised as an idea test, so the earlier guard applies to it too.

## Not proven

- Twelve runs a side. The model's answers vary; read the counts, not one run.
- In 3 of the 12 runs the agent chose rows that included cancelled orders, so the lift differs from the completed-orders sum (for example +34.3% where the right figure is +30.6%). The card names the rows it used ("809 rows where Promo Code is BUNDLE10", "Normal is 196.9, from 3041 rows") so a person can see it, but nothing stops the choice. Which rows belong to an idea stays the agent's choice.
- The by-screen check on the Windows build is run separately by the lab.
