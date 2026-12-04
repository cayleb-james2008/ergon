## Summary

<!-- Describe what this change does and why. -->

## Verification

- [ ] `cd frontend && npm run build && npm run build:web`
- [ ] `cargo clippy --no-default-features --lib --bin ergon -- -D clippy::correctness`
- [ ] `cargo clippy --all-targets -- -D clippy::correctness`
- [ ] `cargo test -- --test-threads=1`

## Security & Hygiene Checklist

- [ ] No secrets, tokens, or workstation paths added
- [ ] Management-only code and routes remain behind `#[cfg(feature = "management")]`
