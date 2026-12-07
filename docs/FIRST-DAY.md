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
| Add people | open People, type a line each, 3 clicks | the same form. "Set up by chatting" asks questions instead, but takes more taps: a yes per person, then New password and Copy for each | 1 to 3 |
| Hand out sign-ins | copy the sheet; each person gets a username and a 14 character password | 1 Copy per person: a one-tap link, with the password for later | 1 |
| Connect mail and calendar | 1 click, then the provider's sign-in (needs the company app registered once) | unchanged | 2, plus the registration |
| Bring in old data | Settings, Bring in old data | unchanged; can also be asked for in chat | 2 or more |

## Employee

| Step | Before | After |
|---|---|---|
| Open Ergon | open the address | tap the link |
| Sign in | type the email and the 14 character password, 1 click | 1 tap ("Open Ergon"), nothing typed |
| First useful result | type a request | unchanged |
| Estimated time to signed in | 2 minutes | under 30 seconds |

A sign-in lasts 12 hours unless the server is set otherwise. After that the person types the password
from the same message. A link built while Ergon is opened as 127.0.0.1 only works on that computer.

## Phone

Where the company uses a private network, the phone still has to join it first: install the
network app, set the server address, and an administrator pastes the code the phone shows.
The one-tap link does not remove that. A QR code for "open this on my phone" is not built.

## How the one-tap link is kept safe

It works once, lasts 7 days, only the newest one works, and only its hash is stored. It can
only be made by an administrator, only for someone who has never signed in, and never for an
administrator. A password reset or turning the account off ends it.
