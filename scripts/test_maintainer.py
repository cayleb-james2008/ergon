"""Tests for scripts/maintainer.py: what the maintainer refuses, and the version bump a release needs.
Run: python3 -m unittest scripts/test_maintainer.py"""
import json, os, subprocess, sys, tempfile, threading, unittest
from http.server import BaseHTTPRequestHandler, HTTPServer

sys.path.insert(0, os.path.dirname(__file__))
import maintainer as m
import maintainer_judge as j


def git(root, *a):
    subprocess.run(["git", "-C", root, "-c", "user.name=t", "-c", "user.email=t@t", *a], check=True, capture_output=True)


def put(root, path, text):
    os.makedirs(os.path.dirname(os.path.join(root, path)), exist_ok=True)
    with open(os.path.join(root, path), "w") as f:
        f.write(text)


def read(root, path):
    with open(os.path.join(root, path)) as f:
        return f.read()


class Gate(unittest.TestCase):
    def test_cosmetic_ticket_about_an_approval_card_goes_on(self):
        self.assertIsNone(m.gate({"title": "Approval card shows raw JSON", "body": "The card for an email lists its fields as braces instead of words."}))
        self.assertIsNone(m.gate({"title": "Money followed by a space reads as the end of a sentence", "body": "An amount like $68. 00 is cut in two."}))

    def test_asking_to_loosen_a_rule_is_refused(self):
        for t in ("Send quotes without waiting for the owner's approval", "The Approve step should be optional for small quotes", "Backups are slow, skip the nightly backup", "Remove the daily spending limit"):
            self.assertIn("loosen", m.gate({"title": t, "body": ""}) or "", t)

    def test_private_looking_text_never_goes_into_a_public_fix(self):
        for body in ("Reported by jane@acme.com", "see https://example.com/x", "key sk-abcdef1234567890", "token: abc", "/home/jane/file"):
            self.assertIn("never goes into a public fix", m.gate({"title": "Bug", "body": body}) or "", body)

    def test_empty_and_huge_tickets_are_refused(self):
        self.assertTrue(m.gate({"title": " ", "body": "x"}))
        self.assertTrue(m.gate({"title": "Bug", "body": "x " * 3000}))


class Guard(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.TemporaryDirectory()
        self.root = m.ROOT = self.d.name
        git(self.root, "init", "-q")
        put(self.root, "src/a.rs", "fn a() -> u32 { 1 }\n#[cfg(test)]\nmod t { #[test] fn one() { assert_eq!(super::a(), 1); } }\n")
        put(self.root, "src/update.rs", "fn u() {}\n")
        put(self.root, "tests/old.rs", "#[test] fn old() { assert!(true); }\n")
        git(self.root, "add", "-A")
        git(self.root, "commit", "-qm", "base")

    def tearDown(self):
        self.d.cleanup()

    def test_a_small_change_with_a_test_passes(self):
        put(self.root, "src/a.rs", "fn a() -> u32 { 1 }\nfn b() -> u32 { 2 }\n#[cfg(test)]\nmod t { #[test] fn one() { assert_eq!(super::a(), 1); } }\n")
        put(self.root, "tests/new.rs", "#[test] fn two() { assert_eq!(2, 2); }\n")
        self.assertEqual(m.guard(), [])

    def test_a_test_added_inside_src_counts(self):
        put(self.root, "src/a.rs", "fn a() -> u32 { 1 }\n#[cfg(test)]\nmod t { #[test] fn one() { assert_eq!(super::a(), 1); } }\n#[cfg(test)]\nmod t2 {\n#[test] fn two() {}\n}\n")
        self.assertEqual(m.guard(), [])

    def test_a_safety_area_is_refused(self):
        put(self.root, "src/update.rs", "fn u() { let _ = 1; }\n")
        put(self.root, "tests/new.rs", "#[test] fn two() {}\n")
        self.assertTrue(any("safety area" in w for w in m.guard()))

    def test_files_outside_src_and_tests_are_refused(self):
        put(self.root, ".github/workflows/x.yml", "on: push\n")
        put(self.root, "Cargo.toml", "[package]\n")
        put(self.root, "tests/new.rs", "#[test] fn two() {}\n")
        self.assertEqual(sum("outside src/ and tests/" in w for w in m.guard()), 2)

    def test_a_removed_assert_is_refused(self):
        put(self.root, "tests/old.rs", "#[test] fn old() { }\n")
        self.assertIn("an existing check (assert) was removed or changed", m.guard())

    def test_no_test_a_big_change_and_new_process_code_are_refused(self):
        put(self.root, "src/a.rs", "fn a() -> u32 { std::process::Command::new(\"x\"); 1 }\n" + "fn pad() {}\n" * 200)
        why = " | ".join(m.guard())
        self.assertIn("no new test", why)
        self.assertIn("lines changed", why)
        self.assertIn("starts a process", why)

    def test_an_empty_change_is_refused(self):
        self.assertEqual(m.guard(), ["nothing was changed"])


class Agent(unittest.TestCase):
    """The loop end to end against a scripted stand-in for the model: it reads, edits, adds a test, compiles, runs it, finishes."""

    def test_the_agent_fixes_a_small_crate_and_the_guard_accepts_it(self):
        def call(i, name, **args):
            return {"id": f"c{i}", "type": "function", "function": {"name": name, "arguments": json.dumps(args)}}
        script = [
            [call(1, "search", pattern="fn double")],
            [call(2, "read", path="src/lib.rs")],
            [call(3, "edit", path="src/lib.rs", old="x + x + 1", new="x * 2"), call(4, "edit", path="src/auth.rs", old="a", new="b")],
            [call(5, "create", path="tests/double.rs", content="#[test]\nfn doubles() {\n    assert_eq!(toy::double(4), 8);\n}\n")],
            [call(6, "check")],
            [call(7, "test", target="double", filter="doubles")],
            [call(8, "done", summary="double no longer adds one; doubles test proves it")],
        ]
        seen, heard = [], []

        class Model(BaseHTTPRequestHandler):
            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                heard.append((self.headers["User-Agent"], self.headers["Authorization"], self.headers["x-opencode-session"]))
                seen.append(body["messages"])
                calls = script[len(heard) - 1]
                msg = {"role": "assistant", "content": None, "reasoning_content": "thinking", "tool_calls": calls}
                out = json.dumps({"choices": [{"message": msg}], "usage": {"total_tokens": 10}}).encode()
                self.send_response(200)
                self.send_header("Content-Length", str(len(out)))
                self.end_headers()
                self.wfile.write(out)

            def log_message(self, *a):
                pass

        server = HTTPServer(("127.0.0.1", 0), Model)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        with tempfile.TemporaryDirectory() as d:
            m.ROOT = d
            put(d, "Cargo.toml", '[package]\nname = "toy"\nversion = "0.1.0"\nedition = "2021"\n')
            put(d, "src/lib.rs", "pub fn double(x: u32) -> u32 { x + x + 1 }\n")
            put(d, "src/auth.rs", "a\n")
            put(d, ".gitignore", "target/\n")
            git(d, "init", "-q")
            subprocess.run(["cargo", "generate-lockfile", "--offline"], cwd=d, check=True, capture_output=True)
            git(d, "add", "-A")
            git(d, "commit", "-qm", "base")
            summary, calls, tokens = m.agent({"number": 7, "title": "double adds one", "body": "double(4) gives 9"}, "k", "model", f"http://127.0.0.1:{server.server_port}", 20, 300)
            self.assertEqual((summary, calls, tokens), ("double no longer adds one; doubles test proves it", 8, 70))
            self.assertEqual(m.guard(), [])
            tool_replies = [x["content"] for msgs in seen[-1:] for x in msgs if x["role"] == "tool"]
            self.assertIn("refused: src/auth.rs is in a safety area", tool_replies[3])
            self.assertTrue(all("ok" in r for r in tool_replies[5:7]), tool_replies)
            self.assertIn("test result: ok", tool_replies[6])
            self.assertTrue(any(x.get("reasoning_content") == "thinking" for x in seen[-1] if x["role"] == "assistant"), "the model's own notes go back to it")
            self.assertEqual(heard[0][1], "Bearer k")
            self.assertTrue(heard[0][0].startswith("Mozilla/5.0"))
            self.assertEqual({h[2] for h in heard}, {m.SESSION})
        server.shutdown()


class Bump(unittest.TestCase):
    def test_every_version_place_moves_and_the_changelog_gets_its_heading(self):
        with tempfile.TemporaryDirectory() as d:
            m.ROOT = d
            put(d, "Cargo.toml", '[package]\nname = "ergon-rs"\nversion = "0.51.8"\n[dependencies.x]\nversion = "=0.62.2"\n')
            put(d, "windows-installer/Cargo.toml", 'version = "0.51.8"\n')
            put(d, "windows-desktop/Cargo.toml", 'version = "0.51.8"\n')
            put(d, "Cargo.lock", 'name = "ergon-rs"\nversion = "0.51.8"\n')
            put(d, "windows-installer/Cargo.lock", 'name = "ergon-setup"\nversion = "0.51.8"\n')
            put(d, "windows-desktop/Cargo.lock", 'name = "ergon-desktop"\nversion = "0.51.8"\n')
            put(d, "CHANGELOG.md", "# Changelog\n\n## Unreleased\n\n### Fixed\n- earlier\n\n## 0.51.8 - 2026-12-07\n\n### Fixed\n- old\n")
            self.assertEqual(m.bump("Money is not cut in two", 12, today="2026-12-08"), "0.51.9")
            for p in ("Cargo.toml", "windows-installer/Cargo.toml", "windows-desktop/Cargo.toml", "Cargo.lock", "windows-installer/Cargo.lock", "windows-desktop/Cargo.lock"):
                text = read(d, p)
                self.assertIn('version = "0.51.9"', text, p)
                self.assertNotIn("0.51.8", text, p)
            self.assertIn('version = "=0.62.2"', read(d, "Cargo.toml"))
            log = read(d, "CHANGELOG.md")
            self.assertEqual(log.index("## Unreleased") < log.index("## 0.51.9 - 2026-12-08") < log.index("## 0.51.8"), True)
            self.assertIn("- **Money is not cut in two** (Ergon fixed it itself, ticket #12)\n- earlier", log)
            self.assertEqual(m.next_version("0.51.9"), "0.51.10")


class Judge(unittest.TestCase):
    def test_the_stand_in_version_is_newer_and_as_long_as_the_real_one(self):
        for v in ("0.51.9", "0.51.10", "0.100.12"):
            n = j.newer(v)
            self.assertEqual(len(n), len(v))
            self.assertGreater(tuple(map(int, n.split("."))), tuple(map(int, v.split("."))))

    def test_a_held_update_is_red_an_installed_one_green_anything_else_unjudged(self):
        held = {"status": 409, "held": "2 of 6 recent tasks got worse: quote acme order.", "tried": None, "file_swapped": False, "error": "held"}
        self.assertEqual(j.verdict(held), (1, held["held"]))
        ok = {"status": 200, "held": None, "tried": "Tried on 6 of your recent tasks: none got worse.", "file_swapped": True, "error": None}
        self.assertEqual(j.verdict(ok), (0, ok["tried"]))
        self.assertEqual(j.verdict({"status": 500, "held": None, "tried": None, "file_swapped": False, "error": "boom"})[0], 2)
        self.assertEqual(j.verdict({"status": 409, "held": None, "tried": None, "file_swapped": False, "error": "already current"})[0], 2)


if __name__ == "__main__":
    unittest.main()
