# The first day

What it takes to get from nothing to a first useful result. A "click" is a click or tap; typed
fields are counted separately. Minutes are estimates from walking the screens, not timed with
real users. Installing, and signing in to Microsoft or Google, happen on other companies'
screens and were not measured.

## Owner or administrator

| Step | Before | After | Minutes (estimate) |
|---|---|---|---|
| Install | installer or server setup | unchanged | not measured |
| Create the first account | 3 fields, 1 click (plus a setup code on a server) | unchanged | 1 |
| Give Ergon its AI key | Model keys screen, 1 field | unchanged, still required before any answer | 1 |
| Add people | open People, type a line each, 3 clicks | unchanged | 1 to 3 |
| Hand out sign-ins | copy the sheet; each person gets a username and a 14 character password | 1 Copy per person: a one-tap link, no password | 1 |
| Connect mail and calendar | 1 click, then the provider's sign-in (needs the company app registered once) | unchanged | 2, plus the registration |
| Bring in old data | Settings, Bring in old data | unchanged; can also be asked for in chat | 2 or more |
| Draw the first picture of the company | type the people, jobs, clients and tools in by hand | say "map my company" (or wait: a box with mail, calendar and files and no people list does it by itself); one card, one yes | 1 click, up to 15 minutes of reading in the background |

## Employee

| Step | Before | After |
|---|---|---|
| Open Ergon | open the address | tap the link |
| Sign in | type the email and the 14 character password, 1 click | 1 tap ("Open Ergon"), nothing typed |
| First useful result | type a request | unchanged |
| Estimated time to signed in | 2 minutes | under 30 seconds |

Someone who came in by link stays signed in for 30 days. After that an administrator sends a new
link (People, Manage, New sign-in link). A link built while Ergon is opened as 127.0.0.1 only works
on that computer.

## Phone

Settings has one code for the phone ("Put Ergon on your phone"; a phone or tablet does not show it, since the code is for another device). Scan it with the camera and tap
once: the phone is signed in as that person, with nothing typed, and stays signed in for 30 days.
The code works once and lasts 10 minutes; a new one replaces the old. A used or run-out code says so and
points to New code on the computer.

Ergon then offers to sit on the home screen (Add to Home Screen) and a slim bar offers alerts.
After one tap on "Turn on alerts", a question that needs a yes wakes the phone even with Ergon
closed. The alert carries no content through Apple, Google or Mozilla: it only wakes Ergon, which
then fetches the question itself. A plain yes-or-no question has Yes and Not now on the lock
screen. Anything about money, security, deleting or a choice opens Ergon instead, so it is read
before it is answered. On an iPhone the alerts need Ergon on the Home Screen first (an Apple rule);
the bar says so.

Where the company uses a private network, the phone still has to join it first: install the
network app, set the server address, and ask your agent to "add my phone" (an administrator can
also paste the code the phone shows). The network app cannot be driven from outside, so that part
stays a few taps in the app itself. Settings lists the steps under the code ("Phone can't open it?"). A box reachable by a public address (a trial box on a sslip.io name) shows a phone that has not joined a page saying so instead of a bare "Forbidden"; a box on its own private name simply does not open for that phone.

## How the one-tap link is kept safe

It works once, lasts 7 days, only the newest one works, and only its hash is stored. Only an
administrator can make one: for a new person, or for someone with no password. Never for an
administrator or a company single sign-on account. Signing in with a password, a password reset or
turning the account off ends it, and turning the account off also signs the person out.
