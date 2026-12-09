# Does Ergon notice repeated work and workflows across people?

Real model: deepseek-v4.1-flash. Made-up data.

## Summary Metrics

- cards_sent: 7
- chain_cards_sent: 1
- shared_tools_built: 1
- wrong_merges: 0
- tools_built: 4
- tools_passed_tests: 4
- minutes_saved: 39.49

## Checks

- PASS: the housekeeping pass ran
- PASS: nobody with only one-offs was offered anything
- PASS: nothing unrelated was suggested to the people who repeat a job
- PASS: sales totals: a Would-this-help card is waiting
- PASS: sales totals: the tool passed its own tests
- PASS: sales totals: it was tried on a real earlier file before asking
- PASS: sales totals: the card is plain words
- FAIL: reorder list: a Would-this-help card is waiting
- FAIL: reorder list: the tool passed its own tests
- FAIL: reorder list: it was tried on a real earlier file before asking
- FAIL: reorder list: the card is plain words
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
- FAIL: library received one tool per single-person job plus ONE shared tool (never 3)
- PASS: sales totals: next time it ran the tool, and the numbers match
- PASS: sales totals: the tool's own answer had the right numbers
- PASS: sales totals: the reply gets the row count right (or leaves it out)
- FAIL: reorder list: next time it ran the tool, and the numbers match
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

Job phase elapsed: 312 s.

## The wait

From housekeeping to last card: 917 s. Model calls: {'ergon-main': [0, 0, 0], 'ergon-proactive-offers': [8, 7508, 818], 'ergon-t1796830261272-1': [4, 43819, 2223], 'ergon-t1796830259888-0': [6, 72473, 5634], 'ergon-t1796830282173-2': [6, 76419, 11935], 'ergon-t1796830324218-3': [4, 43771, 2334], 'ergon-t1796830353021-4': [7, 97524, 14534], 'ergon-t1796830383069-5': [6, 69968, 6747], 'ergon-t1796830453024-6': [5, 56865, 4148]}.

## Chain card

Unique chain card IDs: ['dc1796830258626-0']; cards: {
  "ivy": [
    {
      "coordinated_owners": [
        "ivy-intake",
        "fay-pricing",
        "gus-dispatch"
      ],
      "detail": "Ivy Intake, Fay Pricing, Gus Dispatch pass work along this same 3-step chain (2 times). Approve once to connect it as a shared cross-person workflow.",
      "id": "dc1796830258626-0",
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
      "ts": 1796830258626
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
      "id": "dc1796830258626-0",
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
      "ts": 1796830258626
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
      "id": "dc1796830258626-0",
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
      "ts": 1796830258626
    }
  ]
}

## Same-job shared tool

Unique pkg IDs: ['tp-branch-sales-tax-1796830314942-1']; sample card: {
  "description": "Totals any branch sales CSV by category, applies the given tax rate percent, and writes a CSV with category, subtotal, tax, total. Parameters: input_file, tax_rate_pct, out_file.",
  "detail": "You do this often, so I made it ready. Totals any branch sales CSV by category, applies the given tax rate percent, and writes a CSV with category, subtotal, tax, total. Parameters: input_file, tax_rate_pct, out_file. It passed all 2 of its checks. Tried on copies of your files, it made branch-taxed-north-2026-12-03.csv. Say yes to keep it and share it in the company library.",
  "id": "d1796830314950-2",
  "kind": "tool_offer",
  "noticed": true,
  "outcome": null,
  "params": [
    "input_file",
    "tax_rate_pct",
    "out_file"
  ],
  "path": "tries/branch-sales-tax/branch-taxed-north-2026-12-03.csv",
  "resolved_ts": null,
  "severity": "info",
  "shared_owners": [
    "alex-north",
    "blair-south",
    "casey-west"
  ],
  "shared_tool": true,
  "status": "pending",
  "summary": "Would this help? New shared tool: Branch sales tax",
  "test_report": {
    "all_passed": true,
    "cases": [
      {
        "error": null,
        "name": "8% rate, south-style file",
        "ok": true,
        "output": "Wrote branch-test-south-taxed.csv from branch-test-south.csv: 3 categories at 8.0% tax\ncategory,subtotal,tax,total\ndrinks,45.97,3.68,49.65\nbread,20.92,1.67,22.59\npastry,10.86,0.87,11.73\n",
        "passed": true
      },
      {
        "error": null,
        "name": "6% rate, simple two-category file",
        "ok": true,
        "output": "Wrote branch-test-west-taxed.csv from branch-test-west.csv: 2 categories at 6.0% tax\ncategory,subtotal,tax,total\ndrinks,20.00,1.20,21.20\npastry,15.00,0.90,15.90\n",
        "passed": true
      }
    ],
    "duration_ms": 141,
    "passed": 2,
    "ran_at_ms": 1796830314942,
    "source_sha256": "76796216c91e968cb9daedb7f11235be0386c85b9c7006aa5cba437b964e6713",
    "total": 2
  },
  "thread_id": "",
  "tool_name": "Branch sales tax",
  "tool_package_id": "tp-branch-sales-tax-1796830314942-1",
  "ts": 1796830314950
}
