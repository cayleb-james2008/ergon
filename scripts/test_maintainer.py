"""Tests for scripts/maintainer.py: what the maintainer refuses, and the version bump a release needs.
Run: python3 -m unittest scripts/test_maintainer.py"""
import os, subprocess, sys, tempfile, unittest

sys.path.insert(0, os.path.dirname(__file__))
import maintainer as m


def git(root, *a):
    subprocess.run(["git", "-C", root, "-c", "user.name=t", "-c", "user.email=t@t", *a], check=True, capture_output=True)


def put(root, path, text):
    os.makedirs(os.path.dirname(os.path.join(root, path)), exist_ok=True)
    with open(os.path.join(root, path), "w") as f:
        f.write(text)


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
                text = open(os.path.join(d, p)).read()
                self.assertIn('version = "0.51.9"', text, p)
                self.assertNotIn("0.51.8", text, p)
            self.assertIn('version = "=0.62.2"', open(os.path.join(d, "Cargo.toml")).read())
            log = open(os.path.join(d, "CHANGELOG.md")).read()
            self.assertEqual(log.index("## Unreleased") < log.index("## 0.51.9 - 2026-12-08") < log.index("## 0.51.8"), True)
            self.assertIn("- **Money is not cut in two** (Ergon fixed it itself, ticket #12)\n- earlier", log)
            self.assertEqual(m.next_version("0.51.9"), "0.51.10")


if __name__ == "__main__":
    unittest.main()
