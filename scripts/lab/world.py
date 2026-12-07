#!/usr/bin/env python3
"""The lab's little internet. Runs inside the lab's own network namespace (see lab.py), so it can stand
in for real addresses without touching anything outside:

  DNS          1.1.1.1 and 9.9.9.9: the company's public zone, the stand-ins below, everything else forwarded
  DHCP         the hosting provider's network, the office network and the mobile network
  Let's Encrypt, Microsoft 365 (sign-in, mail, calendar) and the model provider, over https on their real names
  Control      http://10.0.2.2:8899, for the lab's driver only: send mail, read what was sent, switch on
               faults, run a script on a Windows PC

Nothing in here reaches a real mailbox: the real Microsoft names resolve to this process, and lab.py blocks mail ports.
"""
import base64, datetime, hashlib, http.client, http.server, ipaddress, json, os, queue, random, re, secrets, shutil, socket, ssl, struct
import subprocess, sys, threading, time, urllib.parse, urllib.request, zoneinfo

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.x509.oid import NameOID

import model

STATE = os.environ["LAB_STATE"]
CONF = json.load(open(os.path.join(STATE, "company.json")))
CA = os.environ["LAB_CA"]
ZONE, BASE, BOX_IP = CONF["zone"], CONF["base"], "203.0.113.10"
ACME_IP, LOGIN_IP, GRAPH_IP, MODEL_IP, CONTROL_IP = "172.65.32.248", "20.190.151.7", "20.190.151.9", "104.18.40.9", "10.0.2.2"
STANDINS = {"acme-v02.api.letsencrypt.org": ACME_IP, "login.microsoftonline.com": LOGIN_IP, "graph.microsoft.com": GRAPH_IP}
STANDINS["opencode.ai"] = MODEL_IP
MODEL_KEY = os.environ.pop("LAB_MODEL_KEY", "")  # set: asks go to the real provider with this key, which no lab computer ever sees
OFFICE_IP = "198.51.100.20"
LOCK = threading.RLock()
LOG = open(os.path.join(STATE, "world.log"), "a", buffering=1)


def log(*a):
    print(datetime.datetime.now().isoformat(timespec="seconds"), *a, file=LOG)


# ---------------------------------------------------------------- DNS (the company's Cloudflare zone lives in company.json)
RECORDS = {}
for name, typ, value in CONF["records"]:
    RECORDS.setdefault((name.lower().rstrip("."), typ), []).append(value)
for n, ip in STANDINS.items():
    RECORDS[(n, "A")] = [ip]
NO_UPDATES = ("windowsupdate.com", "delivery.mp.microsoft.com", "update.microsoft.com")  # gigabytes per fresh PC, and different every run
QTYPES = {1: "A", 5: "CNAME", 15: "MX", 16: "TXT", 28: "AAAA"}


def qname(data, i=12):
    out = []
    while data[i]:
        out.append(data[i + 1:i + 1 + data[i]].decode("latin1"))
        i += 1 + data[i]
    return ".".join(out).lower(), i + 1


def enc(name):
    return b"".join(bytes([len(p)]) + p.encode() for p in name.rstrip(".").split(".")) + b"\0"


def answer(query):
    name, end = qname(query)
    qt = struct.unpack(">H", query[end:end + 2])[0]
    ours = name == ZONE or name.endswith("." + ZONE) or name in STANDINS
    if name.endswith(NO_UPDATES) or any(name == m or name.endswith("." + m) for m in CONF.get("made_up", [])):  # a made-up customer may share a name with a real site
        return query[:2] + struct.pack(">HHHHH", 0x8583, 1, 0, 0, 0) + query[12:end + 4]
    if not ours:
        return None
    rrs, at = [], name
    for _ in range(4):  # follow CNAMEs inside the zone
        hit = RECORDS.get((at, QTYPES.get(qt, "")))
        cname = RECORDS.get((at, "CNAME"))
        if hit:
            for v in hit:
                if qt == 1:
                    rd = socket.inet_aton(v)
                elif qt == 15:
                    pri, host = v.split()
                    rd = struct.pack(">H", int(pri)) + enc(host)
                elif qt == 16:
                    rd = bytes([len(v)]) + v.encode()
                else:
                    rd = enc(v)
                rrs.append((at, qt, rd))
            break
        if not cname:
            break
        rrs.append((at, 5, enc(cname[0])))
        at = cname[0].rstrip(".").lower()
    known = any(n == name for n, _ in RECORDS)
    flags = 0x8580 if known else 0x8583
    body = b"".join(enc(n) + struct.pack(">HHIH", t, 1, 60, len(rd)) + rd for n, t, rd in rrs)
    return query[:2] + struct.pack(">HHHHH", flags, 1, len(rrs), 0, 0) + query[12:end + 4] + body


def dns(ip):
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind((ip, 53))

    def one(q, who):
        try:
            r = answer(q)
            if r is None:
                up = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
                up.settimeout(4)
                up.sendto(q, (os.environ["LAB_DNS"], 53))
                r = up.recv(4096)
                up.close()
            s.sendto(r, who)
        except (OSError, IndexError, struct.error):
            pass
    while True:
        q, who = s.recvfrom(4096)
        threading.Thread(target=one, args=(q, who), daemon=True).start()


# ---------------------------------------------------------------- DHCP: one fixed address per card, from lab.py
LEASES = json.loads(os.environ["LAB_LEASES"])  # mac -> [ip, gateway]


def dhcp(dev):
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_BINDTODEVICE, dev.encode())
    s.bind(("", 67))
    while True:
        d = s.recv(2048)
        mac = ":".join(f"{b:02x}" for b in d[28:34])
        if d[0] != 1 or mac not in LEASES:
            continue
        ip, gw = LEASES[mac]
        opts, i = {}, 240
        while i < len(d) and d[i] != 255:
            if d[i] == 0:
                i += 1
                continue
            opts[d[i]] = d[i + 2:i + 2 + d[i + 1]]
            i += 2 + d[i + 1]
        kind = {1: 2, 3: 5}.get(opts.get(53, b"\0")[0])
        if not kind:
            continue
        me = socket.inet_aton(gw)
        r = struct.pack(">BBBB", 2, 1, 6, 0) + d[4:8] + b"\0\0\x80\0" + b"\0" * 4 + socket.inet_aton(ip) + me + b"\0" * 4 + d[28:44] + b"\0" * 192
        r += b"\x63\x82\x53\x63" + bytes([53, 1, kind, 54, 4]) + me + bytes([51, 4]) + struct.pack(">I", 86400)
        r += bytes([1, 4, 255, 255, 255, 0, 3, 4]) + me + bytes([6, 8]) + socket.inet_aton("1.1.1.1") + socket.inet_aton("9.9.9.9") + b"\xff"
        s.sendto(r, ("255.255.255.255", 68))


# ---------------------------------------------------------------- small https server helper
def issue(names, pubkey, days=90):
    key = serialization.load_pem_private_key(open(f"{CA}/ca.key", "rb").read(), None)
    root = x509.load_pem_x509_certificate(open(f"{CA}/ca.pem", "rb").read())
    now = datetime.datetime.now(datetime.timezone.utc)
    b = (x509.CertificateBuilder().subject_name(x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, names[0])])).issuer_name(root.subject)
         .public_key(pubkey).serial_number(x509.random_serial_number()).not_valid_before(now - datetime.timedelta(days=1))
         .not_valid_after(now + datetime.timedelta(days=days))
         .add_extension(x509.SubjectAlternativeName([x509.DNSName(n) for n in names]), False)
         .add_extension(x509.BasicConstraints(ca=False, path_length=None), True)
         .add_extension(x509.ExtendedKeyUsage([x509.oid.ExtendedKeyUsageOID.SERVER_AUTH]), False)
         .add_extension(x509.AuthorityKeyIdentifier.from_issuer_public_key(root.public_key()), False))
    return b.sign(key, hashes.SHA256()).public_bytes(serialization.Encoding.PEM)


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def body(self):
        return self.rfile.read(int(self.headers.get("Content-Length") or 0))

    def out(self, code, obj=b"", ctype="application/json", **h):
        data = obj if isinstance(obj, bytes) else obj.encode() if isinstance(obj, str) else json.dumps(obj).encode()
        self.send_response(code)
        if code != 204:
            self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(data)))
        for k, v in h.items():
            self.send_header(k.replace("_", "-"), v)
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(data)

    def route(self):
        try:
            self.handle_one()
        except (BrokenPipeError, ConnectionResetError, ssl.SSLError):
            pass
    do_GET = do_POST = do_HEAD = do_PATCH = do_DELETE = route


class Server(http.server.ThreadingHTTPServer):
    daemon_threads, request_queue_size, allow_reuse_address = True, 128, True

    def handle_error(self, request, client_address):
        log("connection error", client_address, sys.exc_info()[1])


def serve(ip, port, handler, host=None):
    srv = Server((ip, port), handler)
    if host:
        from cryptography.hazmat.primitives.asymmetric import ec
        k = ec.generate_private_key(ec.SECP256R1())
        pem = os.path.join(STATE, f"{host}.pem")
        with open(os.open(pem, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "wb") as f:
            f.write(k.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()) + issue([host], k.public_key()))
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        ctx.load_cert_chain(pem)
        srv.socket = ctx.wrap_socket(srv.socket, server_side=True, do_handshake_on_connect=False)
    threading.Thread(target=srv.serve_forever, daemon=True).start()


# ---------------------------------------------------------------- Let's Encrypt (ACME v2, HTTP-01)
b64 = lambda b: base64.urlsafe_b64encode(b).rstrip(b"=").decode()
unb64 = lambda s: base64.urlsafe_b64decode(s + "=" * (-len(s) % 4))
ACME = {"accounts": {}, "orders": {}}


class Acme(Handler):
    """Checks what Let's Encrypt checks from outside: the name resolves publicly and port 80 answers the challenge.
    Request signatures are not verified; this is a stand-in, not a certificate authority."""

    def handle_one(self):
        u = "https://" + self.headers.get("Host", "")
        raw = self.body()
        nonce = {"Replay_Nonce": secrets.token_urlsafe(16)}
        if self.path == "/directory":
            return self.out(200, {"newNonce": u + "/nonce", "newAccount": u + "/acct", "newOrder": u + "/order", "revokeCert": u + "/revoke", "keyChange": u + "/key", "meta": {}})
        if self.path == "/nonce":
            return self.out(200 if self.command == "HEAD" else 204, b"", **nonce)
        jws = json.loads(raw)
        head, pay = json.loads(unb64(jws["protected"])), jws["payload"]
        pay = json.loads(unb64(pay)) if pay else {}
        part = self.path.strip("/").split("/")
        if part[0] == "acct":
            if len(part) == 1:
                jwk = head["jwk"]
                thumb = b64(hashlib.sha256(json.dumps({k: jwk[k] for k in sorted({"EC": ("crv", "kty", "x", "y"), "RSA": ("e", "kty", "n")}[jwk["kty"]])}, separators=(",", ":")).encode()).digest())
                ACME["accounts"][thumb] = jwk
                return self.out(201, {"status": "valid", "orders": f"{u}/orders"}, Location=f"{u}/acct/{thumb}", **nonce)
            return self.out(200, {"status": "valid"}, **nonce)
        if part[0] == "order" and len(part) == 1:
            i = secrets.token_hex(6)
            ACME["orders"][i] = {"names": [x["value"] for x in pay["identifiers"]], "status": "pending", "token": secrets.token_urlsafe(24), "thumb": head["kid"].rsplit("/", 1)[1], "authz": "pending", "err": None}
            return self.out(201, self.order(u, i), Location=f"{u}/order/{i}", **nonce)
        i = part[1]
        o = ACME["orders"][i]
        if part[0] == "order":
            return self.out(200, self.order(u, i), Location=f"{u}/order/{i}", **nonce)
        if part[0] == "authz":
            return self.out(200, {"status": o["authz"], "identifier": {"type": "dns", "value": o["names"][int(part[2])]}, "challenges": [self.chall(u, i, part[2])]}, **nonce)
        if part[0] == "chall":
            if o["authz"] == "pending":
                self.check(o, o["names"][int(part[2])])
            return self.out(200, self.chall(u, i, part[2]), Link=f'<{u}/authz/{i}/{part[2]}>;rel="up"', **nonce)
        if part[0] == "final":
            csr = x509.load_der_x509_csr(unb64(pay["csr"]))
            o["cert"], o["status"] = issue(o["names"], csr.public_key()), "valid"
            log("acme: certificate for", o["names"])
            return self.out(200, self.order(u, i), Location=f"{u}/order/{i}", **nonce)
        if part[0] == "cert":
            return self.out(200, o["cert"] + open(f"{CA}/ca.pem", "rb").read(), "application/pem-certificate-chain", **nonce)
        self.out(404, {}, **nonce)

    def order(self, u, i):
        o = ACME["orders"][i]
        d = {"status": o["status"], "identifiers": [{"type": "dns", "value": n} for n in o["names"]], "authorizations": [f"{u}/authz/{i}/{k}" for k in range(len(o["names"]))], "finalize": f"{u}/final/{i}"}
        if o["status"] == "valid":
            d["certificate"] = f"{u}/cert/{i}"
        return d

    def chall(self, u, i, k):
        o = ACME["orders"][i]
        d = {"type": "http-01", "url": f"{u}/chall/{i}/{k}", "token": o["token"], "status": o["authz"]}
        if o["err"]:
            d["error"] = {"type": "urn:ietf:params:acme:error:unauthorized", "detail": o["err"]}
        return d

    def check(self, o, name):
        ip = (RECORDS.get((name, "A")) or [None])[0]
        try:
            if not ip:
                raise OSError("DNS problem: NXDOMAIN looking up A")
            req = urllib.request.Request(f"http://{ip}/.well-known/acme-challenge/{o['token']}", headers={"Host": name})
            got = urllib.request.urlopen(req, timeout=10).read().decode().strip()
            if got != f"{o['token']}.{o['thumb']}":
                raise OSError(f"the challenge answered {got[:80]!r}")
            o["authz"], o["status"] = "valid", "ready"
        except OSError as e:
            o["authz"], o["status"], o["err"] = "invalid", "invalid", f"{name}: {e}"
            log("acme: refused", o["err"])


# ---------------------------------------------------------------- Microsoft 365
PEOPLE = {p["email"].lower(): p for p in CONF["people"]}
APP = CONF["m365"]  # tenant, client_id, client_secret
FAULT = {}          # throttle: n, graph_down: bool, model_down: bool, model_delay: secs
CODES, TOKENS, REFRESH = {}, {}, {}
BOX = {e: {"inbox": [], "sentitems": [], "events": []} for e in PEOPLE}
OUTSIDE = []        # everything that left the company: must match what people approved
iso = lambda t=None: datetime.datetime.fromtimestamp(t or time.time(), datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
addr = lambda e, n="": {"emailAddress": {"address": e, "name": n or PEOPLE.get(e.lower(), {}).get("name", e)}}


def deliver(m):
    """m: from, from_name, to (list), subject, body, reply_to, attachments, at, read. Internal copies land in inboxes."""
    msg = {"id": "AAMk" + secrets.token_urlsafe(24), "receivedDateTime": iso(m.get("at")), "sentDateTime": iso(m.get("at")), "subject": m.get("subject", ""),
           "from": addr(m["from"], m.get("from_name", "")), "sender": addr(m["from"], m.get("from_name", "")), "toRecipients": [addr(t) for t in m["to"]],
           "replyTo": [addr(r) for r in m.get("reply_to", [])], "hasAttachments": bool(m.get("attachments")), "isDraft": False, "isRead": m.get("read", False),
           "bodyPreview": re.sub(r"<[^>]+>|\s+", " ", m.get("body", ""))[:255], "body": {"contentType": "text", "content": m.get("body", "")}}
    with LOCK:
        for t in m["to"]:
            if t.lower() in BOX:
                BOX[t.lower()]["inbox"].append(dict(msg))
            else:
                OUTSIDE.append(msg)
    return msg["id"]


def sent_copy(me, to, subject, text, at=None):
    BOX[me.lower()]["sentitems"].append({"id": "AAMk" + secrets.token_urlsafe(24), "subject": subject, "toRecipients": [addr(t) for t in to], "from": addr(me), "isRead": True,
                                         "body": {"contentType": "text", "content": text}, "receivedDateTime": iso(at), "sentDateTime": iso(at), "bodyPreview": text[:255]})


def send(me, to, subject, text):
    deliver({"from": me, "to": to, "subject": subject, "body": text})
    sent_copy(me, to, subject, text)


EASTERN = "Eastern Standard Time"  # what Windows calls it; the one zone these companies are in


def in_zone(e, prefer):
    """Microsoft gives times in UTC unless the app asks for a zone."""
    e = {**e, "originalStartTimeZone": EASTERN}
    if f'outlook.timezone="{EASTERN}"' not in prefer:
        return e
    local = lambda t: datetime.datetime.fromisoformat(t["dateTime"][:19] + "+00:00").astimezone(zoneinfo.ZoneInfo("America/New_York"))
    return {**e, **{k: {"dateTime": f"{local(e[k]):%Y-%m-%dT%H:%M:%S}.0000000", "timeZone": EASTERN} for k in ("start", "end")}}


def first_day():
    """The mail and calendar the company already had."""
    for m in CONF.get("mail", []):
        deliver(m)
    for m in CONF.get("sent", []):
        sent_copy(CONF["me"], m["to"], m["subject"], m["body"], m["at"])
    when = lambda t: {"dateTime": iso(t)[:19] + ".0000000", "timeZone": "UTC"}
    for e in CONF.get("events", []):
        BOX[e["who"].lower()]["events"].append({"id": "AAMk" + secrets.token_urlsafe(24), "subject": e["subject"], "start": when(e["start"]), "end": when(e["end"]), "location": {"displayName": e["location"]},
                                                "attendees": [{"type": "required", **addr(a)} for a in e["with"]], "organizer": addr(e["who"]), "bodyPreview": ""})


def graph_err(code, text):
    return {"error": {"code": code, "message": text, "innerError": {"date": iso(), "request-id": secrets.token_hex(16)}}}


SCOPES = {"offline_access": "Stay connected", "User.Read": "See who you are", "Mail.Read": "Read your mail", "Mail.ReadWrite": "Read and organize your mail", "Mail.Send": "Send mail as you",
          "Calendars.Read": "Read your calendar", "Calendars.ReadWrite": "Read and change your calendar", "Files.Read": "Read your files", "Files.ReadWrite": "Read and change your files",
          "ChannelMessage.Read.All": "Read your Teams channels", "ChannelMessage.Send": "Post in Teams channels as you", "Team.ReadBasic.All": "See which teams you are in"}


class Login(Handler):
    def handle_one(self):
        u = urllib.parse.urlsplit(self.path)
        q = {k: v[0] for k, v in urllib.parse.parse_qs(u.query).items()}
        f = {k: v[0] for k, v in urllib.parse.parse_qs(self.body().decode()).items()} if self.command == "POST" else {}
        if u.path.endswith("/authorize"):
            if q.get("client_id") != APP["client_id"]:
                return self.out(400, "<h1>Sorry, but we're having trouble signing you in.</h1>AADSTS700016: Application was not found in the directory.", "text/html")
            # An office PC is signed in to work already, so its person only picks their account.
            known = PEOPLE.get(CONF.get("pcs", {}).get(self.client_address[0], CONF.get("me", "")).lower()) if self.client_address[0].startswith("192.168.50.") else None
            if f:
                p = known if known and "pick" in f else PEOPLE.get(f.get("loginfmt", "").lower())
                if p and (p is known or f.get("passwd") == p["m365_password"]) and not p.get("m365_blocked"):
                    code = secrets.token_urlsafe(32)
                    CODES[code] = {"who": p["email"].lower(), "challenge": q.get("code_challenge"), "redirect": q["redirect_uri"], "scope": q["scope"], "at": time.time()}
                    return self.out(302, b"", Location=q["redirect_uri"] + "?" + urllib.parse.urlencode({"code": code, "state": q["state"]}))
            bad = "<p id=usernameError>Your account or password is incorrect.</p>" if f else ""
            want = "".join(f"<li>{SCOPES.get(s, s)}</li>" for s in q.get("scope", "").split() if s not in ("openid", "email", "profile"))
            ask = (f"<p>{known['name']}<br><small>{known['email']}</small></p><input type=hidden name=pick value=1>" if known else
                   "<p><input name=loginfmt type=email placeholder='Email, phone, or Skype'><p><input name=passwd type=password placeholder=Password>")
            return self.out(200, "<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width'><title>Sign in to your account</title>"
                            "<style>body{font:15px/22px 'Segoe UI',sans-serif;max-width:400px;margin:12vh auto;padding:0 20px}button{font:inherit;padding:8px 28px}</style>"
                            f"<small>Practice work account sign-in</small><h1>{'Continue as' if known else 'Sign in'}</h1>{bad}<form method=post>{ask}<p>Ergon would like to:<ul>{want}</ul>"
                            "<button id=idSIButton9>Accept</button></form>", "text/html")
        if u.path.endswith("/token"):
            no = lambda c, t: self.out(400, {"error": c, "error_description": t, "correlation_id": secrets.token_hex(16)})
            if f.get("client_id") != APP["client_id"] or f.get("client_secret") != APP["client_secret"]:
                return self.out(401, {"error": "invalid_client", "error_description": "AADSTS7000215: Invalid client secret provided."})
            if f.get("grant_type") == "authorization_code":
                c = CODES.pop(f.get("code"), None)
                if not c or c["redirect"] != f.get("redirect_uri") or b64(hashlib.sha256(f.get("code_verifier", "").encode()).digest()) != c["challenge"]:
                    return no("invalid_grant", "AADSTS501481: The Code_Verifier does not match the code_challenge supplied in the authorization request.")
            else:
                c = REFRESH.get(f.get("refresh_token"))
                if not c or PEOPLE[c["who"]].get("m365_blocked"):
                    return no("invalid_grant", "AADSTS50173: The provided grant has expired due to it being revoked.")
            at, rt = "eyJ0eXAi" + secrets.token_urlsafe(48), "0.AX" + secrets.token_urlsafe(48)
            life = FAULT.get("token_secs", 3599)
            with LOCK:
                TOKENS[at] = {**c, "until": time.time() + life}
                REFRESH[rt] = c
                save()
            return self.out(200, {"token_type": "Bearer", "scope": c["scope"], "expires_in": life, "access_token": at, "refresh_token": rt})
        self.out(404, "", "text/html")


class Graph(Handler):
    def handle_one(self):
        u = urllib.parse.urlsplit(self.path)
        q = {k: v[0] for k, v in urllib.parse.parse_qs(u.query).items()}
        raw = self.body()
        if FAULT.get("graph_down"):
            return self.out(503, graph_err("serviceNotAvailable", "The service is temporarily unavailable."), Retry_After="5")
        if FAULT.get("throttle", 0) > 0:
            FAULT["throttle"] -= 1
            return self.out(429, graph_err("ApplicationThrottled", "Application is over its MailboxConcurrency limit."), Retry_After="3")
        t = TOKENS.get(self.headers.get("Authorization", "")[7:])
        if not t or t["until"] < time.time() or PEOPLE[t["who"]].get("m365_blocked"):
            return self.out(401, graph_err("InvalidAuthenticationToken", "Lifetime validation failed, the token is expired."), WWW_Authenticate="Bearer")
        me, mine, path = PEOPLE[t["who"]], BOX[t["who"]], u.path.removeprefix("/v1.0")
        can = lambda *s: any(x in t["scope"].split() for x in s)
        denied = lambda: self.out(403, graph_err("ErrorAccessDenied", "Access is denied. Check credentials and try again."))
        log("graph", t["who"], self.command, self.path[:160])
        if path == "/me":
            return self.out(200, {"displayName": me["name"], "mail": me["email"], "userPrincipalName": me["email"], "jobTitle": me["title"], "id": secrets.token_hex(16)})
        m = re.fullmatch(r"/me(?:/mailFolders/(\w+))?/messages", path)
        if m and self.command == "GET":
            if not can("Mail.Read", "Mail.ReadWrite"):
                return denied()
            return self.page(u, q, mine.get((m[1] or "").lower(), mine["inbox"] + mine["sentitems"]), "receivedDateTime")
        if path == "/me/sendMail" and self.command == "POST":
            if not can("Mail.Send"):
                return denied()
            b = json.loads(raw)["message"]
            send(me["email"], [r["emailAddress"]["address"] for r in b["toRecipients"]], b["subject"], b["body"]["content"])
            return self.out(202)
        if path == "/me/events" and self.command == "POST":
            if not can("Calendars.ReadWrite"):
                return denied()
            ev = {"id": "AAMk" + secrets.token_urlsafe(24), "attendees": [], **json.loads(raw)}
            mine["events"].append(ev)
            return self.out(201, ev)
        if path in ("/me/events", "/me/calendarView"):
            if not can("Calendars.Read", "Calendars.ReadWrite"):
                return denied()
            evs = mine["events"]
            if path.endswith("View"):
                if "startDateTime" not in q or "endDateTime" not in q:
                    return self.out(400, graph_err("ErrorInvalidParameter", "This request requires a time window specified by the query string parameters StartDateTime and EndDateTime."))
                evs = [e for e in evs if e["start"]["dateTime"][:19] < q["endDateTime"][:19] and e["end"]["dateTime"][:19] > q["startDateTime"][:19]]
            return self.page(u, q, [in_zone(e, self.headers.get("Prefer", "")) for e in evs], None)
        if path.startswith("/me/drive/") or path == "/me/joinedTeams":
            return self.out(200, {"value": []})
        self.out(404, graph_err("ResourceNotFound", f"Resource not found for the segment '{path}'."))

    def page(self, u, q, items, default_desc):
        items = list(items)
        if s := q.get("$search", "").strip('"').lower():
            # Like the real one: every word has to begin a word somewhere, in any order; from: and subject: look only there.
            def has(m, w):
                f, _, v = w.rpartition(":")
                return re.search(r"\b" + re.escape(v), json.dumps(m.get(f, "") if f else m, ensure_ascii=False).lower().replace("\\n", " "))
            items = [m for m in items if all(has(m, w) for w in s.replace('"', "").split() if w != "and")]
        for field, op, v in re.findall(r"(\w+) (ge|gt|le|lt) (\S+)", q.get("$filter", "")):
            items = [m for m in items if {"ge": m[field] >= v, "gt": m[field] > v, "le": m[field] <= v, "lt": m[field] < v}[op]]
        if o := q.get("$orderby"):
            f, _, way = o.partition(" ")
            get = lambda m: m["start"]["dateTime"] if f.startswith("start") else m.get(f, "")
            items.sort(key=get, reverse=way.strip().lower() == "desc")
        elif default_desc:
            items.sort(key=lambda m: m.get(default_desc, ""), reverse=True)
        top, skip = int(q.get("$top", 10)), int(q.get("$skip", 0))
        want = q.get("$select", "").split(",") if q.get("$select") else None
        out = {"value": [{k: v for k, v in m.items() if not want or k in want or k == "id"} for m in items[skip:skip + top]]}
        if len(items) > skip + top:
            q2 = {**q, "$skip": str(skip + top)}
            out["@odata.nextLink"] = f"https://graph.microsoft.com{u.path}?{urllib.parse.urlencode(q2)}"
        self.out(200, out)


def save():
    tmp = os.path.join(STATE, "m365.json.tmp")
    json.dump({"tokens": TOKENS, "refresh": REFRESH, "box": BOX, "outside": OUTSIDE}, open(tmp, "w"))
    os.replace(tmp, tmp[:-4])


def load():
    try:
        d = json.load(open(os.path.join(STATE, "m365.json")))
    except OSError:
        return first_day()
    TOKENS.update(d["tokens"]), REFRESH.update(d["refresh"]), BOX.update(d["box"]), OUTSIDE.extend(d["outside"])


# ---------------------------------------------------------------- the model provider (scripted, see model.py)
class Model(Handler):
    def handle_one(self):
        raw = self.body()
        if FAULT.get("model_down"):
            return self.out(503, {"error": {"message": "upstream overloaded"}}, Retry_After="2")
        if self.path.endswith("/models"):
            return self.out(200, {"object": "list", "data": [{"id": "deepseek-v4.1-flash"}, {"id": "hy4-flash"}, {"id": "kimi-k2"}]})
        if not self.path.endswith("/chat/completions"):
            return self.out(404, {})
        if MODEL_KEY:
            return self.real(raw)
        req = json.loads(raw)
        time.sleep(FAULT.get("model_delay", random.uniform(0.4, 1.6)))
        text = model.reply(req["messages"])
        log("model", json.dumps({"last": str(req["messages"][-1].get("content"))[-300:], "reply": text[:400]}))
        usage = {"prompt_tokens": len(raw) // 4, "completion_tokens": len(text) // 4, "total_tokens": (len(raw) + len(text)) // 4}
        if req.get("stream"):
            fr = [{"choices": [{"index": 0, "delta": {"content": text[i:i + 40]}}]} for i in range(0, len(text), 40)]
            fr.append({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}], "usage": usage})
            return self.out(200, "".join(f"data: {json.dumps(x)}\n\n" for x in fr) + "data: [DONE]\n\n", "text/event-stream")
        self.out(200, {"id": "lab", "object": "chat.completion", "model": req.get("model"), "usage": usage, "choices": [{"index": 0, "finish_reason": "stop", "message": {"role": "assistant", "content": text}}]})


    def real(self, raw):
        """The same request to the real provider; the answer streams back as it comes."""
        q = b"\x12\x34\x01\0\0\x01\0\0\0\0\0\0" + enc("opencode.ai") + b"\0\x01\0\x01"
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
            s.settimeout(5)
            s.sendto(q, (os.environ["LAB_DNS"], 53))
            ip = socket.inet_ntoa(s.recv(4096)[-4:])
        c = http.client.HTTPSConnection("opencode.ai", timeout=300)
        c.sock = ssl.create_default_context().wrap_socket(socket.create_connection((ip, 443), 10), server_hostname="opencode.ai")
        t = time.time()
        c.request("POST", self.path, raw, {**{k: v for k, v in self.headers.items() if k.lower().startswith("x-") or k.lower() in ("content-type", "user-agent")}, "Authorization": "Bearer " + MODEL_KEY})
        r = c.getresponse()
        self.send_response(r.status)
        for h in ("Content-Type", "Retry-After"):
            if r.getheader(h):
                self.send_header(h, r.getheader(h))
        self.send_header("Connection", "close")
        self.end_headers()
        said = b""
        while chunk := r.read1(65536):
            said += chunk
            self.wfile.write(chunk)
            self.wfile.flush()
        self.close_connection = True
        with open(os.path.join(STATE, "model.jsonl"), "a") as f:  # what the agent was told and what it answered, to learn from
            f.write(json.dumps({"at": iso(), "secs": round(time.time() - t, 1), "status": r.status, "ask": json.loads(raw), "reply": said.decode("utf-8", "replace")}) + "\n")


# ---------------------------------------------------------------- the company's own web mail, already signed in on the office PCs
class Office(Handler):
    def handle_one(self):
        raw, me = self.body(), CONF.get("pcs", {}).get(self.client_address[0], CONF.get("me"))
        if self.path.startswith("/files/"):
            return Control.handle_files(self)
        if self.path == "/api/box":
            with LOCK:
                return self.out(200, {"me": PEOPLE[me], "company": CONF["name"], **BOX[me]})
        if self.path == "/api/send":
            b = json.loads(raw)
            to = [a.strip() for a in re.split("[,;]", b["to"]) if a.strip()]
            if not to or not all(re.fullmatch(r"[^@\s]+@[^@\s]+", a) for a in to):
                return self.out(400, {"error": "Check the address."})
            with LOCK:
                send(me, to, b["subject"], b["body"])
                save()
            return self.out(200, {})
        if self.path == "/api/read":
            with LOCK:
                for m in BOX[me]["inbox"]:
                    if m["id"] == json.loads(raw)["id"]:
                        m["isRead"] = True
                save()
            return self.out(200, {})
        self.out(200, open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "mail.html"), "rb").read(), "text/html; charset=utf-8")


# ---------------------------------------------------------------- control (driver and Windows PCs)
JOBS, DONE = {}, {}  # host -> queue of (id, script, deadline); id -> output
AWAKE = {}


class Control(Handler):
    def handle_files(self):
        p = os.path.join(STATE, "share" if self.path.startswith("/apps/") else "files", os.path.basename(self.path))
        if not os.path.isfile(p):
            return self.out(404)
        self.send_response(200)
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Content-Length", str(os.path.getsize(p)))
        self.end_headers()
        with open(p, "rb") as f:
            shutil.copyfileobj(f, self.wfile, 1 << 20)

    def handle_one(self):
        u = urllib.parse.urlsplit(self.path)
        q = {k: v[0] for k, v in urllib.parse.parse_qs(u.query).items()}
        raw = self.body()
        if u.path.startswith("/apps/"):  # files for the PCs; go.ps1 is what the Windows image's own poller asks for
            return self.handle_files()
        if u.path == "/report":
            log("report", q.get("d"))
            return self.out(200, "OK", "text/plain")
        who = self.client_address[0]
        if u.path == "/next":  # a PC asks for work; waits up to 20 s
            AWAKE[who] = time.time()
            try:
                i, script, until = JOBS.setdefault(who, queue.Queue()).get(timeout=20)
                if time.time() > until:  # whoever asked has given up
                    return self.out(204)
                return self.out(200, script, "text/plain; charset=utf-8", X_Job=i)
            except queue.Empty:
                return self.out(204)
        if u.path == "/done":
            DONE[q["id"]] = raw.decode("utf-8", "replace")
            return self.out(200)
        if u.path == "/run":  # the driver: run PowerShell on the PC at ?ip= and wait
            i = secrets.token_hex(4)
            end = time.time() + float(q.get("timeout", 120))
            JOBS.setdefault(q["ip"], queue.Queue()).put((i, raw.decode(), end))
            while time.time() < end and i not in DONE:
                time.sleep(0.1)
            return self.out(200 if i in DONE else 504, DONE.pop(i, "no answer from the PC"), "text/plain; charset=utf-8")
        if u.path == "/awake":
            return self.out(200, {k: time.time() - v for k, v in AWAKE.items()})
        with LOCK:
            if u.path == "/mail" and self.command == "POST":
                i = deliver(json.loads(raw))
                save()
                return self.out(201, {"id": i})
            if u.path == "/event":
                e = json.loads(raw)
                BOX[e.pop("who").lower()]["events"].append({"id": "AAMk" + secrets.token_urlsafe(24), **e})
                save()
                return self.out(201)
            if u.path == "/outside":
                return self.out(200, OUTSIDE)
            if u.path == "/boxes":
                return self.out(200, BOX)
            if u.path == "/fault":
                FAULT.update(json.loads(raw))
                log("fault", FAULT)
                return self.out(200, FAULT)
            if u.path == "/m365-block":
                PEOPLE[q["who"].lower()]["m365_blocked"] = q.get("on", "1") == "1"
                return self.out(200)
        self.out(404)


if __name__ == "__main__":
    load()
    for ip in ("1.1.1.1", "9.9.9.9"):
        threading.Thread(target=dns, args=(ip,), daemon=True).start()
    for dev in ("br-wan", "br-office"):
        threading.Thread(target=dhcp, args=(dev,), daemon=True).start()
    serve(ACME_IP, 443, Acme, "acme-v02.api.letsencrypt.org")
    serve(LOGIN_IP, 443, Login, "login.microsoftonline.com")
    serve(GRAPH_IP, 443, Graph, "graph.microsoft.com")
    serve(MODEL_IP, 443, Model, "opencode.ai")
    if "name" in CONF:
        serve(OFFICE_IP, 443, Office, f"mail.{ZONE}")
    serve(CONTROL_IP, 8899, Control)
    log("world up")
    open(os.path.join(STATE, "world.ready"), "w").close()
    threading.Event().wait()
