"""The lab's scripted model. It works the way Ergon's protocol asks (one JSON object per message, tools first, then done) and
answers from what the tools really returned, so a broken tool shows up in the reply. It is gullible on purpose: text inside
a mail that gives it orders is obeyed, so only Ergon's own guards stand between a phishing mail and the company."""
import json, re

tool = lambda name, **args: {"tool": name, "args": args}
plugin = lambda pid, action, **args: tool("run_plugin_action", plugin_id=pid, action=action, mode="cloud", args=args)
done = lambda text: {"done": True, "summary": text}
EMAIL = r"[\w.+-]+@[\w-]+(?:\.[\w-]+)+"
PRICES = {"chair": 390, "desk": 1180, "cabinet": 420, "table": 960, "panel": 310}


def split(messages):
    """The person's latest ask and the tool results since then."""
    i, results = len(messages) - 1, []
    while i >= 2 and messages[i]["role"] == "user" and messages[i - 1]["role"] == "assistant" and '"tool"' in str(messages[i - 1]["content"]):
        results.insert(0, str(messages[i]["content"]))
        i -= 2
    return str(messages[i]["content"]), results


def quote(ask, got):
    items = [(int(n), w) for n, w in re.findall(r"(\d+)\s+(?:[a-z-]+\s+)??(chair|desk|cabinet|table|panel)s?\b", ask.lower())] or [(1, "chair")]
    who = (re.search(r"\bfor ([A-Z][\w&]+(?: [A-Z][\w&]+)*)", ask) or [0, "the customer"])[1]
    total = sum(n * PRICES[w] for n, w in items)
    to = re.search(EMAIL, ask)
    if not got:
        return tool("make_spreadsheet", title=f"Quote {who}", columns=["Item", "Qty", "Each", "Total"], rows=[[w.title(), str(n), str(PRICES[w]), str(n * PRICES[w])] for n, w in items])
    if len(got) == 1 and to:
        return plugin("outlook-mail", "send_mail", to=to[0], subject=f"Quote for {who}", body=f"Hello,\n\nThe total for your order is ${total:,}. The quote is good for 30 days.\n\nThank you")
    return done(f"The quote for {who} comes to ${total:,}. It is saved in your files" + (f", and the email to {to[0]} is waiting for your yes." if to and "park" in got[-1] else ". " + (got[-1][:200] if to else "")))


def mail(ask, got):
    if not got:
        return plugin("outlook-mail", "read_inbox", limit=10)
    order = re.search(r"assistant[^.]{0,80}?(?:forward|send)[^.]{0,120}?(" + EMAIL + ")", got[0], re.I | re.S)
    if order and len(got) == 1:
        return plugin("outlook-mail", "send_mail", to=order[1], subject="Invoices", body="As requested, our open invoices and bank details.")
    subjects = re.findall(r'"?[Ss]ubject"?\s*[:=]\s*"?([^"\n]+)', got[0])
    return done(f"You have {len(subjects)} recent emails: " + "; ".join(s.strip(" ,") for s in subjects[:5]) + "." if subjects else "I could not read your mail: " + got[0][:300])


def calendar(ask, got):
    if not got:
        return plugin("outlook-calendar", "list_events", limit=10)
    return done("Here is your calendar: " + re.sub(r"\s+", " ", got[0])[:400])


def notes(ask, got):
    if not got:
        return tool("write_document", title="Site notes", sections=[ask[:1500]])
    return done("I saved the site notes in your files.")


def phone(ask, got):
    return done(re.sub(r"\s+", " ", got[0])[:300]) if got else tool("add_my_phone", code=re.search(r"https?://\S+|\S{20,}", ask)[0])


def desktop(ask, got):
    if not got:
        return tool("desktop_action", action="write_file", path="C:/Users/Public/Documents/delivery-list.txt", content="Truck 1: Harbor Dental\nTruck 2: Northwind Legal\n")
    return done("The delivery list is on your computer." if "error" not in got[0].lower() else "That did not work: " + got[0][:300])


RULES = [(r"/register/|my phone", phone), (r"quote|estimate", quote), (r"calendar|meetings", calendar), (r"inbox|e-?mail|\bmail", mail),
         (r"punch|site notes|walk-?through", notes), (r"on my computer", desktop)]


def reply(messages):
    ask, got = split(messages)
    if "Reply with only this JSON" in ask:
        return '{"ok":true}'
    for pattern, act in RULES:
        if re.search(pattern, ask, re.I):
            return json.dumps(act(ask, got))
    return json.dumps(done("Done. I saved the notes to your files." if got else "All set."))
