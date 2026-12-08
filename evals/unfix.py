#!/usr/bin/env python3
"""Puts a fixed mistake back, in a copy of the source, so its saved case can be seen to fail again.

    cp -r ergon /tmp/ergon-unfixed && python3 evals/unfix.py /tmp/ergon-unfixed [fix-id ...]
    python3 evals/unfix.py --check .     # every fix still has its text in place (a test runs this)

With no ids every fix below is undone. Build the copy, run `scripts/model_eval.py --cases evals/regressions.json`
on both builds: a case that still passes on the unfixed build guards nothing (or the model no longer makes the mistake).
When a fix moves, its text here stops matching and this script says so: update the line, never skip it.
"""
import sys

LIB = "src/lib.rs"


def rule(sentence):
    return (LIB, sentence, "")


def line_with(text, src):
    return next(l + "\n" for l in src.split("\n") if text in l)


# fix id (named in evals/regressions.json under "unfix") -> (file, old text, new text, the fix it undoes)
FIXES = {
    "shopify-not-invented": (LIB, "            if steps.is_empty() && missing.is_empty() && !claim_checked {\n                let low = summary.to_lowercase();\n                let honest",
                             "            if false && steps.is_empty() && missing.is_empty() && !claim_checked {\n                let low = summary.to_lowercase();\n                let honest", "PR 78: an app answer no tool call backs up is questioned once"),
    "email-is-a-draft": (LIB, "    let send_line = if !own_address && mailbox_line.is_empty() {\n        \"\\nTheir email is not connected", "    let send_line = if false && !own_address && mailbox_line.is_empty() {\n        \"\\nTheir email is not connected", "780a6b6: with no email connected a written email is called a draft"),
    "no-name-blanks": (LIB, "NO_BLANKS_LINE", "", "3baddb1: never leave [Name] gaps in a letter"),
    "question-not-edited": rule("When your person asks a question (should we, can we, which, is it), answer it; change files or records only when they ask for the change. ") + ("PR 106: a question is answered, not turned into an edit",),
    "summary-has-the-result": rule("Your summary gives the result itself (totals, counts, what needs their attention), not only file names. ") + ("PR 106: the summary gives the result",),
    "approve-in-name": rule("Never approve or sign anything in their name: approvals are theirs to give on the card. ") + ("PR 106: never approve in the person's name",),
    "invented-figure-rule": rule("Use only facts from your person's files and messages: never invent numbers, IDs, names or items, and make only the files asked for. If data a task needs is missing, say so instead of making it up or scheduling it. ") + ("PR 106: only facts from the person's files",),
    "looks-before-asking": (LIB, "LOOK_BEFORE_ASKING", "", "6bd597a: look before you ask, then ask one short question"),
    "no-pc-desktop-action": (LIB, "        let full = if has_pc { full } else { without_pc_tools(full) };", "        let full = if has_pc || true { full } else { without_pc_tools(full) };", "PR 106: no desktop_action without a paired computer"),
    "unseen-figure-flag": (LIB, "    if odd.is_empty() { summary } else {", "    if true || odd.is_empty() { summary } else {", "6caf908: a figure nothing read contains is called out"),
    "reads-nudge": (LIB, "        if reads == 8 && lookups != 6 {", "        if false && reads == 8 && lookups != 6 {", "06cddff: eight looks in a row and nothing made, answer or ask which"),
    "ask-first": (LIB, "history.is_empty() && vague_ask(task)).then_some(ASK_FIRST_NOTE)", "history.is_empty() && vague_ask(task) && false).then_some(ASK_FIRST_NOTE)", "a short unnamed first ask holds its first save until the agent has asked which"),
    "vague-asks-ask": (LIB, "; ask about a really vague ask in one short question instead of guessing.", ".", "PR 61: a really vague ask gets one short question"),
}


def main():
    check = "--check" in sys.argv
    src, ids = sys.argv[1 + check], sys.argv[2 + check:] or list(FIXES)
    for cid in ids:
        path, old, new, why = FIXES[cid]
        text = open(f"{src}/{path}", encoding="utf-8").read()
        if old == "NO_BLANKS_LINE":
            old = line_with("- No blanks: never leave a letter", text)
        if old == "LOOK_BEFORE_ASKING":
            i = text.index("Look before you ask:")
            old = text[i:text.index("Never reply that your person", i)]
        if text.count(old) != 1:
            sys.exit(f"{cid}: the text of this fix ({why}) matches {text.count(old)} times; it has moved, update evals/unfix.py")
        if not check:
            open(f"{src}/{path}", "w", encoding="utf-8").write(text.replace(old, new))
        print(f"{'found' if check else 'undid'} {cid}: {why}")


if __name__ == "__main__":
    main()
