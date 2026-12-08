# Connect any app from its docs

Say "connect our ShipStation" and the agent does the rest: it reads the app's API docs (an OpenAPI file when there is one), saves a connector, shows one sign-in button for the key, answers from the app, and asks before it changes anything.

## How it works

- **One tool, `connect_app {app, docs}`.** `docs` is an OpenAPI/Swagger file or a docs page. From a page it finds the file (`/openapi.json`, `/swagger.json`, `/v3/api-docs`, or a link on the page). With no file it hands the docs text back, and the agent writes the calls itself and calls the tool again with a `spec`.
- **The connector is a plugin.** It is saved as `app-<name>` and used through `use_app` (which runs `run_plugin_action`), so approvals, sign-in cards, the activity list and the "From:" line work as for any connector. Nothing new for the person to learn.
- **Calls come from the docs, not from memory.** A connection written from a docs page is accepted only if each call's address is on a page the tool handed the agent (`connect_app {app, docs: <page>}`, once per page, when a front page only names the calls). A call that is on no such page is refused with the list. The method (GET, POST, PUT) is not checked against the page: a wrong one fails safely when sent, and every change waits for a yes first.
- **Reads first.** Every GET is listed at once. Calls that change data (anything that is not GET) appear only after one real read has worked, and each one is parked on an approval card until a person says yes. Admin-run or not, there is no way to send a change without that yes.
- **The key goes through the sign-in card only.** The card says "sent only to {host}". The key is stored in the vault per person (`plugin:app-<name>:<field>`), never in the saved connector, the model's messages, logs or errors (the exact key, its URL-encoded form and its base64 form are scrubbed from anything shown).
- **A key belongs to one address.** It is saved together with the address it was typed for (the card names it); if the connection is ever made again at a different address, the old key is not sent there and the person gets a new sign-in button.
- **Kinds of sign-in:** no key, bearer, a header, a query parameter, username and password, and OAuth client credentials (client id and secret, the token is fetched and cached for you).
- **Paging:** next link, cursor, page number, offset. The agent can ask for `max_pages` (up to 10, 500 items). Only same-site next links are followed.
- **Who gets it:** an administrator's connection is for the whole company (everyone signs in with their own key); anyone else's is theirs alone. Someone else cannot overwrite a colleague's connector.
- **Safety:** https only (plain http only to this computer), redirects refused, the company's outbound rules and the local-only switch apply, an address with a login inside it or something that looks like a key inside the saved file is refused, and at most 60 calls are kept.

## Limits, in plain words

- Keys are per person. There is no company-wide shared key yet.
- An app whose only sign-in is a browser pop-up (authorization-code OAuth) is not connected yet. Client credentials are.
- A search that is a POST is treated as a change and waits for a yes.
- YAML OpenAPI files are not read by the tool; the agent writes the calls from the text instead.
- No retry on a rate-limit answer.
- If a docs page tells the agent to point the connector at some other site, the card shows that site before the key is typed. That is the only guard against a misleading docs page.
- Proof is against six stand-in apps on this computer, not against ShipStation or any other real product.

## Proof

- `tests/app_connect.rs`: five apps connect, answer, page, hold changes, leak nothing; dead address; admin vs colleague; unsafe docs refused; a scripted model through the real server (card, submit, read, held change, yes, sent once).
- `scripts/mock_apps.py` and `scripts/connect_apps_proof.py`: the real model (DeepSeek V4.1 Flash) is asked to connect each stand-in app from its docs and answer a real question. Results are in `evidence/connect-apps/`.
