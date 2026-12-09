# Does Ergon notice repeated work and workflows across people?

Real model: deepseek-v4.1-flash. Made-up data.

## Summary Metrics

- cards_sent: 8
- chain_cards_sent: 1
- shared_tools_built: 1
- wrong_merges: 0
- tools_built: 5
- tools_passed_tests: 5
- minutes_saved: 39.46

## Checks

- PASS: the housekeeping pass ran
- PASS: nobody with only one-offs was offered anything
- PASS: nothing unrelated was suggested to the people who repeat a job
- PASS: sales totals: a Would-this-help card is waiting
- PASS: sales totals: the tool passed its own tests
- PASS: sales totals: it was tried on a real earlier file before asking
- PASS: sales totals: the card is plain words
- PASS: reorder list: a Would-this-help card is waiting
- PASS: reorder list: the tool passed its own tests
- PASS: reorder list: it was tried on a real earlier file before asking
- PASS: reorder list: the card is plain words
- PASS: meeting actions: a Would-this-help card is waiting
- PASS: meeting actions: the tool passed its own tests
- PASS: meeting actions: it was tried on a real earlier file before asking
- PASS: meeting actions: the card is plain words
- PASS: quote from price list: a Would-this-help card is waiting
- PASS: quote from price list: the tool passed its own tests
- PASS: quote from price list: it was tried on a real earlier file before asking
- PASS: quote from price list: the card is plain words
- PASS: nothing was shared before the yes
- PASS: 3-role chain: ONE coordinated chain card sent to owners
- PASS: 3-person same-job: ONE shared parameterized tool proposed instead of 3
- PASS: 3-person same-job: shared tool has parameters and passed its own tests
- PASS: control: similar-sounding unrelated jobs did NOT merge (wrong_merges == 0)
- PASS: 3-role chain: approving coordinated card settles for all owners and saves company pipeline
- PASS: library received one tool per single-person job plus ONE shared tool (never 3)
- PASS: sales totals: next time it ran the tool, and the numbers match
- PASS: sales totals: the tool's own answer had the right numbers
- PASS: sales totals: the reply gets the row count right (or leaves it out)
- PASS: reorder list: next time it ran the tool, and the numbers match
- PASS: meeting actions: next time it ran the tool, and the numbers match
- PASS: quote from price list: next time it ran the tool, and the numbers match
- PASS: quote from price list: the tool's own answer had the right numbers
- PASS: a coworker's agent used the shared tool and got the right numbers
- PASS: same-job alex (5%): ran shared tool with right numbers
- PASS: same-job blair (8%): ran shared tool with right numbers
- PASS: same-job casey (6%): ran shared tool with right numbers
- PASS: 3-person same-job: all 3 employees ran the SAME shared tool id
- PASS: same-job measured run succeeded
- PASS: 3-role chain: company pipeline persisted and visible to step owner
- PASS: 3-role chain: cross-person pipeline executed end-to-end via handoff
- PASS: 3-role chain: run history exposed to all step owners & admin, blocked for non-owners
- PASS: 3-role chain: zero private memory leaks in run history

## The jobs

- erin job 2026-12-01: right
- erin job 2026-12-02: right
- erin job 2026-12-03: right
- sam job 2026-11-10: right
- sam job 2026-11-17: right
- sam job 2026-11-24: right
- lena job 2026-12-01: right
- lena job 2026-12-02: right
- lena job 2026-12-03: right
- omar job 2026-12-01: right
- omar job 2026-12-02: right
- omar job 2026-12-03: right
- chain harbor 2026-12-01: right
- chain beacon 2026-12-02: right
- same-job alex (5%) 2026-12-01: right
- same-job alex (5%) 2026-12-02: right
- same-job alex (5%) 2026-12-03: right
- same-job blair (8%) 2026-12-01: right
- same-job blair (8%) 2026-12-02: right
- same-job blair (8%) 2026-12-03: right
- same-job casey (6%) 2026-12-01: right
- same-job casey (6%) 2026-12-02: right
- same-job casey (6%) 2026-12-03: right

Job phase elapsed: 347 s.

## The wait

From housekeeping to last card: 190 s. Model calls: {'ergon-main': [0, 0, 0], 'ergon-proactive-offers': [8, 7455, 799], 'ergon-t1796831927988-0': [7, 90414, 11161], 'ergon-t1796831930104-1': [3, 32979, 1398], 'ergon-t1796831946163-2': [5, 59672, 7928], 'ergon-t1796832031811-3': [4, 43399, 2222], 'ergon-t1796832047286-4': [3, 31045, 5720], 'ergon-t1796832059308-5': [4, 45662, 2901], 'ergon-t1796832094168-6': [3, 30850, 1425]}.

## Chain card

Unique chain card IDs: ['dc1796831925790-0']; cards: {
  "ivy": [
    {
      "coordinated_owners": [
        "ivy-intake",
        "fay-pricing",
        "gus-dispatch"
      ],
      "detail": "Ivy Intake, Fay Pricing, Gus Dispatch pass work along this same 3-step chain (2 times). Approve once to connect it as a shared cross-person workflow.",
      "id": "dc1796831925790-0",
      "key": "chain:ivy-intake-fay-pricing-gus-dispatch",
      "kind": "chain_offer",
      "outcome": null,
      "path": null,
      "pipeline": {
        "description": "Ivy Intake, Fay Pricing, Gus Dispatch pass work along this same 3-step chain (2 times). Approve once to connect it as a shared cross-person workflow.",
        "name": "Ivy Intake -> Fay Pricing -> Gus Dispatch handoff workflow",
        "steps_v2": [
          {
            "id": "step_1",
            "kind": "agent",
            "label": "intake (ivy-intake)",
            "owner": "ivy-intake",
            "prompt": "Read {{inputs.file}} and save a clean CSV table intake-{{inputs.client}}-{{inputs.date}}.csv with columns item,qty."
          },
          {
            "attach": [
              "{{steps.step_1.files[0]}}"
            ],
            "id": "step_2",
            "kind": "agent",
            "label": "priced (fay-pricing)",
            "owner": "fay-pricing",
            "prompt": "Price {{steps.step_1.files[0]}} using catalog.csv and save priced-{{inputs.client}}-{{inputs.date}}.csv with columns item,qty,unit_price,line_total."
          },
          {
            "attach": [
              "{{steps.step_2.files[0]}}"
            ],
            "id": "step_3",
            "kind": "agent",
            "label": "dispatch (gus-dispatch)",
            "owner": "gus-dispatch",
            "prompt": "Create dispatch sheet dispatch-{{inputs.client}}-{{inputs.date}}.csv from {{steps.step_2.files[0]}} with dock B2 and columns item,qty,line_total,dock."
          }
        ]
      },
      "resolved_ts": null,
      "severity": "info",
      "status": "pending",
      "summary": "Would this help? Connect your 3-step workflow: Ivy Intake -> Fay Pricing -> Gus Dispatch handoff workflow",
      "thread_id": "",
      "ts": 1796831925790
    }
  ],
  "fay": [
    {
      "coordinated_owners": [
        "ivy-intake",
        "fay-pricing",
        "gus-dispatch"
      ],
      "detail": "Ivy Intake, Fay Pricing, Gus Dispatch pass work along this same 3-step chain (2 times). Approve once to connect it as a shared cross-person workflow.",
      "id": "dc1796831925790-0",
      "key": "chain:ivy-intake-fay-pricing-gus-dispatch",
      "kind": "chain_offer",
      "outcome": null,
      "path": null,
      "pipeline": {
        "description": "Ivy Intake, Fay Pricing, Gus Dispatch pass work along this same 3-step chain (2 times). Approve once to connect it as a shared cross-person workflow.",
        "name": "Ivy Intake -> Fay Pricing -> Gus Dispatch handoff workflow",
        "steps_v2": [
          {
            "id": "step_1",
            "kind": "agent",
            "label": "intake (ivy-intake)",
            "owner": "ivy-intake",
            "prompt": "Read {{inputs.file}} and save a clean CSV table intake-{{inputs.client}}-{{inputs.date}}.csv with columns item,qty."
          },
          {
            "attach": [
              "{{steps.step_1.files[0]}}"
            ],
            "id": "step_2",
            "kind": "agent",
            "label": "priced (fay-pricing)",
            "owner": "fay-pricing",
            "prompt": "Price {{steps.step_1.files[0]}} using catalog.csv and save priced-{{inputs.client}}-{{inputs.date}}.csv with columns item,qty,unit_price,line_total."
          },
          {
            "attach": [
              "{{steps.step_2.files[0]}}"
            ],
            "id": "step_3",
            "kind": "agent",
            "label": "dispatch (gus-dispatch)",
            "owner": "gus-dispatch",
            "prompt": "Create dispatch sheet dispatch-{{inputs.client}}-{{inputs.date}}.csv from {{steps.step_2.files[0]}} with dock B2 and columns item,qty,line_total,dock."
          }
        ]
      },
      "resolved_ts": null,
      "severity": "info",
      "status": "pending",
      "summary": "Would this help? Connect your 3-step workflow: Ivy Intake -> Fay Pricing -> Gus Dispatch handoff workflow",
      "thread_id": "",
      "ts": 1796831925790
    }
  ],
  "gus": [
    {
      "coordinated_owners": [
        "ivy-intake",
        "fay-pricing",
        "gus-dispatch"
      ],
      "detail": "Ivy Intake, Fay Pricing, Gus Dispatch pass work along this same 3-step chain (2 times). Approve once to connect it as a shared cross-person workflow.",
      "id": "dc1796831925790-0",
      "key": "chain:ivy-intake-fay-pricing-gus-dispatch",
      "kind": "chain_offer",
      "outcome": null,
      "path": null,
      "pipeline": {
        "description": "Ivy Intake, Fay Pricing, Gus Dispatch pass work along this same 3-step chain (2 times). Approve once to connect it as a shared cross-person workflow.",
        "name": "Ivy Intake -> Fay Pricing -> Gus Dispatch handoff workflow",
        "steps_v2": [
          {
            "id": "step_1",
            "kind": "agent",
            "label": "intake (ivy-intake)",
            "owner": "ivy-intake",
            "prompt": "Read {{inputs.file}} and save a clean CSV table intake-{{inputs.client}}-{{inputs.date}}.csv with columns item,qty."
          },
          {
            "attach": [
              "{{steps.step_1.files[0]}}"
            ],
            "id": "step_2",
            "kind": "agent",
            "label": "priced (fay-pricing)",
            "owner": "fay-pricing",
            "prompt": "Price {{steps.step_1.files[0]}} using catalog.csv and save priced-{{inputs.client}}-{{inputs.date}}.csv with columns item,qty,unit_price,line_total."
          },
          {
            "attach": [
              "{{steps.step_2.files[0]}}"
            ],
            "id": "step_3",
            "kind": "agent",
            "label": "dispatch (gus-dispatch)",
            "owner": "gus-dispatch",
            "prompt": "Create dispatch sheet dispatch-{{inputs.client}}-{{inputs.date}}.csv from {{steps.step_2.files[0]}} with dock B2 and columns item,qty,line_total,dock."
          }
        ]
      },
      "resolved_ts": null,
      "severity": "info",
      "status": "pending",
      "summary": "Would this help? Connect your 3-step workflow: Ivy Intake -> Fay Pricing -> Gus Dispatch handoff workflow",
      "thread_id": "",
      "ts": 1796831925790
    }
  ]
}

## Same-job shared tool

Unique pkg IDs: ['tp-branch-sales-tax-totals-1796832038393-2']; sample card: {
  "description": "Totals a branch sales CSV by category, applies the tax rate given in tax_rate_pct, and writes a CSV with columns category,subtotal,tax,total to out_file. All three are parameters; nothing about a branch, rate or filename is hardcoded.",
  "detail": "You do this often, so I made it ready. Totals a branch sales CSV by category, applies the tax rate given in tax_rate_pct, and writes a CSV with columns category,subtotal,tax,total to out_file. All three are parameters; nothing about a branch, rate or filename is hardcoded. It passed all 3 of its checks. Tried on copies of your files, it made try-branch-taxed-north-2026-12-03.csv. Say yes to keep it and share it in the company library.",
  "id": "d1796832038396-3",
  "kind": "tool_offer",
  "noticed": true,
  "outcome": null,
  "params": [
    "input_file",
    "tax_rate_pct",
    "out_file"
  ],
  "path": "tries/branch-sales-tax-totals/try-branch-taxed-north-2026-12-03.csv",
  "resolved_ts": null,
  "severity": "info",
  "shared_owners": [
    "alex-north",
    "blair-south",
    "casey-west"
  ],
  "shared_tool": true,
  "status": "pending",
  "summary": "Would this help? New shared tool: Branch sales tax totals",
  "test_report": {
    "all_passed": true,
    "cases": [
      {
        "error": null,
        "name": "8 percent on the north 12-05 numbers",
        "ok": true,
        "output": "Wrote test-out-8.csv from test-sales-north.csv at 8% tax (3 categories)\ncategory,subtotal,tax,total\npastry,27.22,2.18,29.40\ndrinks,17.96,1.44,19.40\nbread,12.39,0.99,13.38\n",
        "passed": true
      },
      {
        "error": null,
        "name": "6 percent on a different branch file",
        "ok": true,
        "output": "Wrote test-out-6.csv from test-sales-west.csv at 6% tax (2 categories)\ncategory,subtotal,tax,total\ndrinks,15.05,0.90,15.95\npastry,4.44,0.27,4.71\n",
        "passed": true
      },
      {
        "error": null,
        "name": "5 percent reproduces the north branch method",
        "ok": true,
        "output": "Wrote test-out-5.csv from test-sales-north.csv at 5% tax (3 categories)\ncategory,subtotal,tax,total\npastry,27.22,1.36,28.58\ndrinks,17.96,0.90,18.86\nbread,12.39,0.62,13.01\n",
        "passed": true
      }
    ],
    "duration_ms": 169,
    "passed": 3,
    "ran_at_ms": 1796832038393,
    "source_sha256": "5ea9019950bd8d43f3406d602ce0274752240468677092aecd9ccf13848ce80c",
    "total": 3
  },
  "thread_id": "",
  "tool_name": "Branch sales tax totals",
  "tool_package_id": "tp-branch-sales-tax-totals-1796832038393-2",
  "ts": 1796832038396
}
