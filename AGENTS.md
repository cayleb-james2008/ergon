# Ergon Agent Instructions

Ergon moves an entire company to be digital-native and scales from its existing workflows through three promises:
1. Move the whole company to digital-native (learn workflows from mail, files, calendars, old systems, and people).
2. One agent per human worker, shaped to their role, learning from every approval, denial, and edit.
3. Agents on a shared database and connected to each other so they hand off work and improve tools together.

Standing engineering rules:
- Vision and owner rules: read [`docs/VISION.md`](docs/VISION.md) and [`docs/SINGLE-WAY.md`](docs/SINGLE-WAY.md) (one app, one best way per job, Windows and Linux only, never macOS).
- Claims ledger: [`CLAIMS.md`](CLAIMS.md) is the single canonical ledger. Never remove or weaken existing claims; mark obsolete items `retired`.
- Proof rule: run real-model verification first on DeepSeek V4.1 Flash (no fallback model; fix bad replies at the root). Never present scripted or stubbed runs as live proof.
- Terminology: use plain user-facing names (Workflows, Strategies, Game Systems, Routing Rules) and never expose internal engine names or private owner names.
