# Contributing to Ergon

Thank you for helping improve Ergon.

## Development Workflow

1. Fork the repository and create a topic branch from `main`.
2. Ensure Rust (stable toolchain) and Node.js 22+ are installed.
3. Build the frontend assets and touch the embedded asset triggers before running Rust checks (this rewrites `assets/` on your machine; never commit it, a workflow rebuilds and commits `assets/` on main after each merge that changes `frontend/`):

```bash
cd frontend && npm ci && npm run build && npm run build:web
cd ..
touch build.rs src/lib.rs
cargo clippy --locked --all-targets -- -D clippy::correctness
cargo nextest run --locked   # what CI runs; plain `cargo test -- --test-threads=1` also works, just slower
```

4. Keep Employee Edition (`cargo check --no-default-features --lib --bin ergon`) green alongside full workspace checks.
5. Verify no secrets or local workstation paths appear in commits before opening a pull request.

## Pull Request Expectations

- Describe the change, threat model or UI impact, and exact verification commands executed.
- Keep commits focused and free of build artifacts, generated screenshots, or IDE state.
- Follow the security reporting instructions in [SECURITY.md](SECURITY.md) rather than opening public issues for vulnerabilities.
