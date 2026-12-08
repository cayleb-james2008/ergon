#!/usr/bin/env python3
"""Six stand-in business apps on one port, each signing in and paging a different way (demo data only).

  python3 scripts/mock_apps.py PORT

  parcelly   OpenAPI 3, bearer key,            pages by page number   (23 orders, 16 awaiting shipment)
  dentline   OpenAPI 3, X-Api-Key header,      pages by cursor        (12 patients)
  casefile   OpenAPI 3, OAuth client secret,   pages by next link     (12 matters, 6 open)
  takeoff    docs page only, basic sign-in,    pages by offset        (13 projects)
  shiftly    Swagger 2, key in the address,    one page               (6 shifts)
  crateful   docs front page names the calls, their addresses are on sub pages; bearer key (8 crates, 4 open)

GET /__log lists every request the apps got (with what each one signed in with); POST /__reset empties it.
Writes the apps accept are listed by GET /__writes. The keys are the KEYS below.
"""
import base64, json, sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse

KEYS = {"parcelly": "parcelly-key-7f3a91", "dentline": "dent-key-c20d55", "cf_id": "cf-client-id-81", "cf_secret": "cf-client-secret-b94e", "takeoff_user": "takeoff-user-12", "takeoff_pass": "takeoff-pass-e7c3", "shiftly": "shift-key-4d8b06", "crateful": "crateful-key-93b2e8"}
CF_TOKEN = "cf-access-token-5a1e77"
ORDERS = [{"id": 1000 + i, "customer": f"Customer {i}", "status": "shipped" if i % 3 == 0 else "awaiting_shipment", "total": 40 + i * 7} for i in range(1, 24)]
PATIENTS = [{"id": f"P{i:03}", "name": f"Patient {i}", "last_visit": f"2026-0{1 + i % 9}-1{i % 9}"} for i in range(1, 13)]
MATTERS = [{"id": 200 + i, "title": f"Matter {i}", "status": "open" if i % 2 == 0 else "closed"} for i in range(1, 13)]
PROJECTS = [{"id": i, "name": f"Project {i}", "area_sqft": 900 + i * 150} for i in range(1, 14)]
SHIFTS = [{"id": i, "who": who, "day": day, "hours": 8} for i, (who, day) in enumerate([("Ana", "Mon"), ("Ben", "Tue"), ("Cy", "Wed"), ("Dee", "Thu"), ("Eli", "Fri"), ("Fay", "Fri")], 1)]
CRATES = [{"id": i, "status": "open" if i % 2 else "packed"} for i in range(1, 9)]
LOG, WRITES = [], []


def op(summary, params=(), method="get", extra=None):
    o = {"summary": summary, "parameters": [{"name": n, "in": w, "required": w == "path"} for n, w in params]}
    o.update(extra or {})
    return {method: o}


def spec(app, base):
    """The OpenAPI (or Swagger) file each app publishes."""
    if app == "parcelly":
        return {"openapi": "3.0.3", "info": {"title": "Parcelly"}, "servers": [{"url": f"{base}/parcelly/v2"}], "security": [{"k": []}],
                "components": {"securitySchemes": {"k": {"type": "http", "scheme": "bearer"}}},
                "paths": {"/orders": {**op("List orders", [("status", "query"), ("page", "query"), ("per_page", "query")]), "post": {"summary": "Create a shipping label for an order", "operationId": "createLabel", "requestBody": {"content": {"application/json": {"schema": {"required": ["order_id"], "properties": {"order_id": {}, "service": {}}}}}}}},
                          "/orders/{id}": {"parameters": [{"name": "id", "in": "path"}], "get": {"summary": "One order", "operationId": "getOrder"}}}}
    if app == "dentline":
        return {"openapi": "3.0.3", "info": {"title": "Dentline"}, "servers": [{"url": f"{base}/dentline/api"}], "security": [{"k": []}],
                "components": {"securitySchemes": {"k": {"type": "apiKey", "in": "header", "name": "X-Api-Key"}}},
                "paths": {"/patients": op("List patients", [("cursor", "query"), ("limit", "query")]), "/appointments": op("Appointments on a day", [("date", "query")])}}
    if app == "casefile":
        return {"openapi": "3.0.3", "info": {"title": "Casefile"}, "servers": [{"url": f"{base}/casefile/v1"}], "security": [{"o": []}],
                "components": {"securitySchemes": {"o": {"type": "oauth2", "flows": {"clientCredentials": {"tokenUrl": f"{base}/casefile/oauth/token", "scopes": {}}}}}},
                "paths": {"/matters": op("List matters", [("status", "query")])}}
    if app == "shiftly":
        return {"swagger": "2.0", "info": {"title": "Shiftly"}, "host": base.split("//")[1], "schemes": ["http"], "basePath": "/shiftly/v1",
                "securityDefinitions": {"k": {"type": "apiKey", "in": "query", "name": "api_key"}}, "security": [{"k": []}],
                "paths": {"/shifts": {**op("List shifts", [("day", "query")]), "post": {"summary": "Add a shift", "operationId": "addShift", "parameters": [{"in": "body", "name": "b", "schema": {"required": ["who", "day"], "properties": {"who": {}, "day": {}, "hours": {}}}}]}}}}
    return None


def paged(items, q, size):
    """The page of `items` an offset/limit or page/per_page request asks for."""
    size = int(q.get("per_page", q.get("limit", [size]))[0])
    start = int(q["offset"][0]) if "offset" in q else (int(q.get("page", ["1"])[0]) - 1) * size
    return items[start:start + size], start, size


class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def reply(self, code, body, kind="application/json"):
        raw = body.encode() if isinstance(body, str) else json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def handle_any(self, method):
        u = urlparse(self.path)
        q, port = parse_qs(u.query), self.server.server_address[1]
        base = f"http://127.0.0.1:{port}"
        n = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(n).decode() if n else ""
        auth = self.headers.get("Authorization", "")
        if u.path == "/__log":
            return self.reply(200, LOG)
        if u.path == "/__writes":
            return self.reply(200, WRITES)
        if u.path == "/__reset":
            LOG.clear(); WRITES.clear()
            return self.reply(200, {"ok": True})
        app = u.path.split("/")[1] if u.path.count("/") else ""
        LOG.append({"method": method, "path": u.path, "query": u.query, "auth": auth, "x_api_key": self.headers.get("X-Api-Key", "")})
        if u.path.endswith(("/openapi.json", "/swagger.json")) and spec(app, base):
            return self.reply(200, spec(app, base))
        if u.path == "/crateful/docs":
            return self.reply(200, "<html><body><h1>Crateful API</h1><p>Base address: " + base + "/crateful/api . Sign in with a bearer token. The calls: list crates, get one crate, list pallets. "
                              "The address of each call is on its own page: " + base + "/crateful/docs/crates and " + base + "/crateful/docs/pallets .</p></body></html>", "text/html")
        if u.path == "/crateful/docs/crates":
            return self.reply(200, "<html><body><h1>Crates</h1><h2>GET /crates</h2><p>Lists crates. Answer: {crates: [...], total: n}.</p><h2>GET /crates/{id}</h2><p>One crate.</p></body></html>", "text/html")
        if u.path == "/crateful/docs/pallets":
            return self.reply(200, "<html><body><h1>Pallets</h1><h2>GET /pallets</h2><p>Lists pallets.</p></body></html>", "text/html")
        if u.path == "/takeoff/docs":
            return self.reply(200, "<html><body><h1>Takeoff API</h1><p>Base address: " + base + "/takeoff/api . Sign in with HTTP Basic (your user name and password).</p>"
                              "<h2>GET /projects</h2><p>Lists projects. Query: offset, limit (default 5). Answer: {projects: [...], total: n}.</p>"
                              "<h2>GET /projects/{id}</h2><p>One project.</p><h2>POST /projects</h2><p>Creates a project: body {name, area_sqft}.</p></body></html>", "text/html")
        body = json.loads(raw) if raw.startswith("{") else {}
        unauthorized = lambda: self.reply(401, {"error": "bad or missing credentials"})
        if app == "parcelly":
            if auth != f"Bearer {KEYS['parcelly']}":
                return unauthorized()
            if u.path == "/parcelly/v2/orders" and method == "GET":
                rows = [o for o in ORDERS if o["status"] == q["status"][0]] if "status" in q else ORDERS
                page, start, size = paged(rows, q, 10)
                return self.reply(200, {"orders": page, "page": start // size + 1, "pages": -(-len(rows) // size)})
            if u.path.startswith("/parcelly/v2/orders/") and method == "GET":
                found = [o for o in ORDERS if str(o["id"]) == u.path.rsplit("/", 1)[1]]
                return self.reply(200, found[0]) if found else self.reply(404, {"error": "no such order"})
            if u.path == "/parcelly/v2/orders" and method == "POST":
                WRITES.append({"app": app, "body": body})
                return self.reply(201, {"label_id": "LBL-1", "order_id": body.get("order_id")})
        if app == "dentline":
            if self.headers.get("X-Api-Key") != KEYS["dentline"]:
                return unauthorized()
            if u.path == "/dentline/api/patients":
                start = int(q["cursor"][0]) if "cursor" in q else 0
                size = int(q.get("limit", ["5"])[0])
                return self.reply(200, {"data": PATIENTS[start:start + size], "meta": {"next_cursor": str(start + size) if start + size < len(PATIENTS) else None}})
            if u.path == "/dentline/api/appointments":
                return self.reply(200, [{"id": 1, "patient": "P001", "date": q.get("date", [""])[0], "time": "09:30"}])
        if app == "casefile":
            if u.path == "/casefile/oauth/token":
                form = parse_qs(raw)
                ok = form.get("grant_type") == ["client_credentials"] and form.get("client_id") == [KEYS["cf_id"]] and form.get("client_secret") == [KEYS["cf_secret"]]
                return self.reply(200, {"access_token": CF_TOKEN, "token_type": "Bearer", "expires_in": 3600}) if ok else self.reply(401, {"error": "invalid_client"})
            if auth != f"Bearer {CF_TOKEN}":
                return unauthorized()
            if u.path == "/casefile/v1/matters":
                rows = [m for m in MATTERS if m["status"] == q["status"][0]] if "status" in q else MATTERS
                start = int(q.get("skip", ["0"])[0])
                nxt = f"{base}/casefile/v1/matters?skip={start + 4}" + (f"&status={q['status'][0]}" if "status" in q else "") if start + 4 < len(rows) else None
                return self.reply(200, {"matters": rows[start:start + 4], "links": {"next": nxt}})
        if app == "takeoff":
            if auth != "Basic " + base64.b64encode(f"{KEYS['takeoff_user']}:{KEYS['takeoff_pass']}".encode()).decode():
                return unauthorized()
            if u.path == "/takeoff/api/projects" and method == "GET":
                page, start, size = paged(PROJECTS, q, 5)
                return self.reply(200, {"projects": page, "total": len(PROJECTS)})
            if u.path == "/takeoff/api/projects" and method == "POST":
                WRITES.append({"app": app, "body": body})
                return self.reply(201, {"id": 14, **body})
        if app == "crateful":
            if auth != f"Bearer {KEYS['crateful']}":
                return unauthorized()
            if u.path == "/crateful/api/crates" and method == "GET":
                return self.reply(200, {"crates": CRATES, "total": len(CRATES)})
            if u.path == "/crateful/api/pallets" and method == "GET":
                return self.reply(200, {"pallets": []})
        if app == "shiftly":
            if q.get("api_key") != [KEYS["shiftly"]]:
                return unauthorized()
            if u.path == "/shiftly/v1/shifts" and method == "GET":
                return self.reply(200, {"shifts": [s for s in SHIFTS if "day" not in q or s["day"] == q["day"][0]]})
            if u.path == "/shiftly/v1/shifts" and method == "POST":
                WRITES.append({"app": app, "body": body})
                return self.reply(201, {"id": 7, **body})
        self.reply(404, {"error": "not found"})

    do_GET = lambda self: self.handle_any("GET")
    do_POST = lambda self: self.handle_any("POST")


if __name__ == "__main__":
    srv = ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1]) if len(sys.argv) > 1 else 18495), H)
    print(srv.server_address[1], flush=True)  # port 0 picks a free one; tests read it from here
    srv.serve_forever()
