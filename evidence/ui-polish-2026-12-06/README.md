# Screen polish, 6 Dec 2026

What changed and how it was checked. Pictures use the test company's example data.

## Audit: where each part comes from (before)

| Part | Source before | After |
|---|---|---|
| Empty-state pictures (bell for approvals, file chute for team, drawer cabinet for done work) | Illos Isometric, mapped to the wrong meaning in `Illo.tsx` | Arc `empty-state` with an icon that names the place; Illos Interface "Team invite" only where people are added |
| Section headings | hand-rolled 14px grey labels | `SectionTitle`: 16px ink, lucide icon, count beside it |
| KPI tiles on Company | Arc `metric-card` | replaced by a live "how work moves" row of Kibo `Pill`s (running, waiting on you, done), hidden at zero |
| Done-work rows | one hand-rolled card per row | one bordered list with dividers and a state icon |
| Health checks | hand-rolled cards, numbers in Geist Mono | same cards, sans with tabular figures, an icon per check |
| Approval cards | Kokonut UI `approval-card` (MIT, not listed in STACK.lock.md) | unchanged |
| Buttons, inputs, tabs, badges | COSS UI | unchanged |
| Help-request board with no requests | Kibo `kanban`, five empty columns | Arc `empty-state` until the first request |
| Arc token bridge `.arc-scope` | ad-hoc spacing (space-4 = 4px, space-8 = 8px) | Arc's own foundation scale |

Type: body 14 to 15px, row titles 15 to 16px, page titles 20 to 26px, captions 12 to 13px. Secondary grey darkened (light #616a81 to #4f5668, dark #9aa1b2 to #b1b7c4); icon grey darkened to match.

## Checks

- `npm run check:ui`: gate 56/56, accounts 11/11, workday 13/13 (after rebasing on main).
- Reading probe (`~/Work/shared-workflows/house-frontend/taste/scripts/reading-probe.mjs`) on the employee Today page at 1440: before, 5 of 7 rules failed (body 14px, headings 14px and grey at 5.0:1, no heading icons, one secondary line under 5.5:1); after, 7 of 7 pass.
- Found and fixed on the way: on phones the help sheet opens at 65% height and the larger text pushed "Send request" out of reach. Sheets now open fully once you start typing.

Not checked: the Advanced tabs beyond a screenshot (left as they were), Windows desktop app rendering.
