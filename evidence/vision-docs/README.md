# Vision & Canonical Claims Ledger Proof (`VISION-0`)

This directory records verification for Item 0 (putting the Ergon vision and single canonical claims ledger in place).

## Checks Verified

- `cargo test --locked --test vision_docs` (run via `env -u RUSTUP_TOOLCHAIN CARGO_TARGET_DIR=/home/cayleb/Work/scratch/ergon-vision/cargo-target ./scripts/lab/heavy cargo test --locked --test vision_docs`):
  - Observed initial failure (`0 passed; 3 failed`) before doc edits: missing `docs/VISION.md`, missing `Vision promise` column in `CLAIMS.md`, and conflicting 93-line table in `docs/CLAIMS.md`.
  - After writing `docs/VISION.md`, `AGENTS.md`, updating `README.md`, merging `docs/CLAIMS.md` into `CLAIMS.md`, and replacing `docs/CLAIMS.md` with a 5-line redirect: all 3 tests in `tests/vision_docs.rs` pass.
