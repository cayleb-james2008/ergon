#!/usr/bin/env python3
"""The maintainer's judge: did the merged fix make anything worse on a company's own recent work?

    python3 scripts/maintainer_judge.py --key-file KEY --before BIN --after BIN [--out judge.json]

Not a second judge: a box running `before` is asked to update to `after` through the real update route, so it gives the verdict
every box gives before it installs a new version (src/update_replay.rs: tasks that got worse, and what costs clearly more or
runs much slower). The company comes from scripts/update_replay_proof.py, made with the real AI.
Exit 0: it would install, nothing got worse. 1: held, one plain line says why. 2: could not be judged.
"""
import argparse, json, os, shutil, sys, tempfile

import update_replay_proof as up


def newer(version):
    """A version above any real one, the same length (a build's version text is replaced in place)."""
    text = "99.1" + "0" * max(len(version) - 6, 0) + ".0"
    assert len(text) == len(version), f"version too short to replace in place: {version}"  # shortcut: 6+ characters, true for x.y.z
    return text


def verdict(r):
    """(exit code, one plain line) from what the admin would have seen when the box was asked to install."""
    if r["status"] == 409 and r["held"]:
        return 1, r["held"]
    if r["status"] == 200 and r["file_swapped"]:
        return 0, r["tried"] or "Nothing got worse."
    return 2, f"The trial could not be run (HTTP {r['status']}: {r['error']})."


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--key-file", required=True)
    ap.add_argument("--base-url", default="https://opencode.ai/inference/go/openai/v1")
    ap.add_argument("--model", default="deepseek-v4.1-flash")
    ap.add_argument("--before", required=True)
    ap.add_argument("--after", required=True)
    ap.add_argument("--out")
    args = ap.parse_args()
    key = open(os.path.expanduser(args.key_file)).read().strip()
    version = up.current_version(args.before)
    up.NEXT = newer(version)
    root = tempfile.mkdtemp(prefix="ergon-judge-")
    try:
        company = up.build_company(args.before, root, key, args)
        candidate = up.with_version(args.after, os.path.join(root, "candidate"), version, up.NEXT)
        result = up.scenario("merged", candidate, "ergon-x86_64-unknown-linux-gnu", args.before, company, root, key, args)
    finally:
        shutil.rmtree(root, ignore_errors=True)
    code, line = verdict(result)
    print(f"judge: {('installed', 'held', 'not judged')[code]}: {line}")
    if args.out:
        json.dump({"code": code, "line": line, "result": result}, open(args.out, "w"), indent=1)
    return code


if __name__ == "__main__":
    sys.exit(main())
