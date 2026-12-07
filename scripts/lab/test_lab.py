#!/usr/bin/env python3
"""Checks for the lab's own logic that need no computers: python3 scripts/lab/test_lab.py"""
import string, sys

sys.dont_write_bytecode = True
import lab

# Every printable character of a US keyboard can be typed; anything else is pasted.
assert all(lab.chord(c) for c in string.printable if c not in "\r\x0b\x0c")
assert lab.chord("Z") == ["shift", "z"] and lab.chord("|") == ["shift", "backslash"] and lab.chord("\n") == ["ret"]
assert not any(lab.chord(c) for c in "éÉ—٣€")

# The memory limit refuses what does not fit and lets through what does.
try:
    lab.fits(10**9)
except SystemExit as e:
    assert "not enough memory" in str(e)
else:
    raise AssertionError("a lab larger than the computer was allowed to start")
lab.os.environ["LAB_MEM_CAP"] = "1.5"
lab.fits(1)
print("ok")
