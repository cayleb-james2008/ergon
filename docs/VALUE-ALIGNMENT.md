# Value alignment: is Ergon building what a 25-person company will pay for?

Written 2026-12-06. It checks every planned workflow and the self-improvement loop against outside evidence, then says what to keep, reshape, cut or add. "The pilot customer" means a furniture dealer and installer of about 25 people, the kind of company Ergon is first aimed at.

## Plain-language summary

1. **What small companies say stops them from using AI is security, proof of value, and cost surprises. It is not lack of features.** Every outside source below puts data security first or second, and "will this pay back" next.
2. **Most agent projects fail on value and control, not on technology.** Gartner expects over 40% of agent projects to be cancelled by the end of 2027 because of cost, unclear value or weak risk controls. Ergon's design (asks before anything that matters, keeps an audit trail, runs on the company's own box) answers that, but only if it can also *show* the value every week.
3. **So the self-improvement loop must be a trust feature first and a cleverness feature second.** Every change is a proposal, tested on past cases, approved by an admin, undoable in one step, and reported in plain words ("Ergon got better this week: 3 changes, approvals up from 61% to 78%"). A loop that changes things silently would work against what buyers say they fear.
4. **The money is in a few boring workflows, not in clever ones.** Quotes that go quiet, invoices that are not chased, a morning list of what needs a person, and the IT chores nobody owns (access, backups, phishing). These are the standing duties. They get built before anything else.
5. **Cut or hold:** anything that learns across customers (no second customer yet, and the privacy risk is high), a bid watcher and damage-claim drafting (ideas with no evidence yet from the customer), and any dollar figure we cannot measure. Dollar figures stay labelled "modeled".

## What the evidence says

Source quality is marked. **Independent** means a government, academic or standards source. **Vendor** means a company selling something in that area, so the number is a lead and not a fact. Nothing below was measured on Ergon.

### Who uses AI, and who is not served

| Finding | Source | Quality |
|---|---|---|
| 58% of small businesses (under 250 staff) say they use generative AI, up from 40% a year earlier. Survey of 3,870 firms, June 2025. | [U.S. Chamber of Commerce, Empowering Small Business 2025](https://www.uschamber.com/technology/artificial-intelligence/u-s-chambers-latest-empowering-small-business-report-shows-majority-of-businesses-in-all-50-states-are-embracing-ai) | Trade body; large sample |
| About 18% of firms used AI in a business function at the end of 2025. Use rose among firms with 20+ employees and did not change significantly for firms under 20. 57% of adopters use it in three or fewer functions. | [Census Bureau, Business Trends and Outlook Survey](https://census.gov/library/stories/2026/05/ai-use-businesses.html); [Federal Reserve note](https://www.federalreserve.gov/econres/notes/feds-notes/monitoring-ai-adoption-in-the-u-s-economy-20260403.html) | Independent |
| The two numbers differ because the questions differ. Read them as "many small firms try chat tools; far fewer run AI inside real work." | The two sources above | Our reading |

**What it means for Ergon.** A 25-person company is at the edge of the group that is adopting. Almost everyone has tried a chat tool. Almost nobody has an assistant that does their routine office work. That gap is the product.

### What holds buyers back

| Finding | Source | Quality |
|---|---|---|
| Data security and compliance is the top barrier to AI agents (27%), then uncertain return (24%). Among small and mid-size firms, privacy and security is cited by 49%. | [Upwork, State of AI in SMBs 2026](https://www.upwork.com/resources/state-of-ai-in-smbs) | Vendor survey, 195 leaders |
| Cybersecurity 53%, data quality 47%, integration complexity 47%. Unpredictable cost makes firms hesitate on pilots. | [Techaisle via AWS](https://aws.amazon.com/smart-business/resources-for-smb/techaisle-ai-adoption/) | Vendor survey |
| "Implementing new technology securely" ranks above budget, user adoption and lack of IT staff. Small firms prefer predictable total cost over the lowest sticker price. | [IDC, June 2026](https://www.idc.com/resource-center/blog/from-wait-and-see-to-all-in-how-smbs-are-rewriting-their-ai-story/) | Analyst firm |
| Over 40% of agent projects will be cancelled by end of 2027 for cost, unclear value or inadequate risk controls. Only about 130 of thousands of "agent" vendors offer real agent features. | [Gartner press release, June 2025](https://www.gartner.com/en/newsroom/press-releases/2025-06-25-gartner-predicts-over-40-percent-of-agentic-ai-projects-will-be-canceled-by-end-of-2027) | Analyst forecast, not a measurement |
| Trust falls as stakes rise: only 10% of owners would let AI handle their business insurance. | [Simply Business survey](https://www.simplybusiness.com/?p=43116) (as reported) | Vendor survey |

**What it means for Ergon.** The pitch must lead with control: it asks first, it runs on your own box, here is the record of everything it did. Price must be a flat, predictable number. The product must show its value without being asked.

### What the big incumbent gets wrong for this buyer

| Finding | Source | Quality |
|---|---|---|
| Microsoft 365 Copilot is $30 per user per month. A promotional "Business" add-on starts at $18. Outcomes depend on how clean the company's permissions and files already are. | [Rackspace (Microsoft partner)](https://www.rackspace.com/blog/microsoft-365-copilot-business-signals-new-phase-ai-adoption-smbs) | Partner blog |
| Rollouts were slowed by data-access worries and trouble proving return. | [Computerworld, 2024](https://www.computerworld.com/article/3542000/microsoft-365-copilot-rollouts-slowed-by-data-security-roi-concerns.html) | Trade press, dated |
| In a six-month Australian government trial, only one in three participants used Copilot daily. | [Petri](https://petri.com/microsoft-copilot-adoption-roi/) | Trade press; not a small business |

**What it means for Ergon.** Chat inside the office suite does not by itself change how work gets done. Daily use is the thing to design for: a morning list, held drafts, and one-tap decisions, not another place to type.

### What this kind of company actually struggles with

| Finding | Source | Quality |
|---|---|---|
| Ransomware is in 88% of breaches at small and mid-size businesses (39% at large firms). Human action is involved in about 60% of breaches overall, mostly stolen sign-ins and tricks by email. | [Verizon 2025 Data Breach Investigations Report, SMB snapshot](https://www.verizon.com/business/resources/infographics/2025-dbir-smb-snapshot.pdf); [DomainTools summary](https://www.domaintools.com/blog/reflections-2025-verizon-dbir) | Primary report plus summary |
| Typical small-company IT pain: security, downtime, old equipment, no in-house expertise, weak backups. Outsourced IT is commonly quoted at $100 to $250 per user per month. No survey isolates 25-person firms. | [Mirazon white paper](https://www.mirazon.com/smb-pain-points-and-msp-solutions-whitepaper/); [Petronella pricing guide](https://petronellatech.com/blog/it-support-for-small-business/) | Vendor |
| Furniture dealers lose quotes to slow answers and no second contact. One vendor cites a sales survey saying 48% of reps never follow up after sending a proposal. Quote tracking is often a spreadsheet. | [Zigaflow](https://www.zigaflow.com/insights/why-commercial-furniture-dealers-lose-quotes) | Vendor; the survey behind it is not named |
| Final payments after installation are the most likely money to sit unpaid. Worked example from a window-furnishing vendor: a $35,000 job with a 15% final payment leaves $5,250 waiting. | [Blinq](https://www.blinq.com.au/get-paid-faster-payment-tracking-blinds-software) | Vendor; an illustration, not a rate |

**Gaps we could not close from the web.** No independent data on late payment rates for furniture dealers. No data on how many quotes a dealer of this size sends. No independent price for a 25-person company's IT. These belong in the discovery questions already in the meeting reference ("How many quotes go quiet?"). Until the customer answers, every dollar figure about them is **modeled**.

## Every planned piece against the evidence

Business value is written the way an owner would say it. "Modeled" means an estimate from stated assumptions, not a measurement.

| Piece | Evidence it matters | Business value | Verdict |
|---|---|---|---|
| **Daily brief per employee** (what needs you, what got done, what waits) | Daily use is the weak point of incumbents. Small firms adopt in only a few functions. | Time: replaces the "what is on fire" scan of mail and files each morning. Also the habit that makes everything else get used. | **Keep. First to build.** |
| **Follow-up on unpaid invoices** (held drafts, person approves each send) | Final payments are the usual late money; follow-up is the thing people skip. | Money: shortens the days between install and cash. Risk: no message goes out unapproved. | **Keep. Build now.** |
| **Follow-up on unanswered quotes** | First reply and a second contact decide many orders (vendor-cited). | Money earned: the cheapest sale is one already quoted. | **Keep. Build now.** |
| **Meeting prep** (who, last emails, open quotes, open invoices) | Not specific in the evidence. | Time: ten minutes per meeting. Moderate. | **Keep, small.** Reuse the brief's data. No new screen. |
| **"Would this help?" tool proposals** (approve or deny) | Control is the barrier buyers name. | Trust, and a way to grow the product to each company. | **Keep.** It is the same card as every other proposal. |
| **Estimate drafting** (price from the contract, hold big or thin-margin jobs) | Quote speed (vendor-cited). | Time and error: exact cents, a human on anything large. | **Keep.** Best candidate for the measured before/after demo. |
| **IT desk duties** (access review, phishing hold, backups, updates) | Security is the top barrier and the top real risk (ransomware, stolen sign-ins). Nobody at a 25-person firm owns IT. | Risk reduced; replaces part of an outsourced IT bill (modeled, $100-250 per user per month is the vendor quote to beat). | **Keep. Already built.** Sell it as the security answer. |
| **Self-improvement loop** | Buyers fear silent change; they also need proof of value (Gartner: unclear value is a top cause of cancellation). | Proof: a weekly report that says what got better, by how much, and who approved it. Risk: nothing changes without an admin and one step undoes it. | **Reshape.** Proposal first, approval always, report every week. See `docs/SELF-IMPROVEMENT.md`. |
| **Agents file bug and friction reports about Ergon itself** | Support cost is real for a small vendor; buyers want a named person fixing things. | Faster fixes for us; fewer "it did not work" calls for them. | **Keep, as proposals.** Reviewed by a human, never applied by an agent. |
| **Cross-company learning** | Only one pilot customer. Privacy is the number-one barrier. | None until there is more than one customer. | **Hold as design only.** Opt-in, shared patterns only, never documents or names. |
| **Self-updating the update system** | Updates are an IT chore; a bad update is a serious risk. | Risk. | **Design only.** The Windows update thread owns it. |
| **Bid watcher, damage and freight claims, punch lists, "where is my order" replies** | No evidence yet that this customer wants them. | Unknown. | **Hold as ideas** until the customer answers the discovery question. Do not claim them. |
| **Manufacturer line lookup and website concept** | Not part of the deployment plan. | Marketing, not operations. | **Cut from claims.** |
| **Faster on office work (2.8x, 5.5x)** | Measured on test data with a different model. | Real but narrow. | **Keep, labelled "measured on test data".** |

## What was missing, and is now added

1. **A visible value ledger.** Time saved, sends held for approval, mistakes caught, money chased. Built from the real approval log, shown in the weekly report. Without it a buyer cannot answer "will this pay back", which is the second barrier in every survey. Dollar values stay "modeled" until the customer supplies their own rates.
2. **A flat, predictable price statement.** Buyers prefer a total they can predict. This is a business decision for Cayleb, not code. It is listed under "needs your decision" in the proof summary.
3. **Zero-training use.** Everything arrives as a card with Approve and Deny. No prompts to learn. This is how daily use gets above one in three.
4. **A security one-pager that matches the product.** Local box, approvals, audit trail, one-step undo. All four exist and are tested; the loop adds a fifth (replay before adoption).

## How this reshaped the order of work

1. Standing duties first: daily brief, unpaid invoice follow-up, unanswered quote follow-up, meeting prep.
2. The proposal queue second, because every other kind of improvement goes through it and it is the control story.
3. Before and after measurement third, because it is the value story.
4. Cross-company learning, bid watcher and the rest stay unbuilt and unclaimed.

## Limits of this document

- Most numbers come from vendor surveys. Where a source is independent the table says so. None of it is about this exact customer.
- No source gave a rate for late payments or lost quotes at furniture dealers. We do not quote one.
- The pilot customer's own answers will outrank everything here. Update this file after the first real conversation.
