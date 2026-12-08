#!/usr/bin/env bash
# $1 = key file. Real-model proof of growth ideas from company numbers.
set -u
python3 scripts/growth_ideas_proof.py target/debug/ergon --key-file "$1" --out out/growth-ideas "${@:2}"
echo "EXIT $?"
