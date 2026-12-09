# Installing Ergon

## For AI agents

If the user sent you `https://github.com/cayleb-james2008/ergon` and asked you to install Ergon, choose the matching target:

1. **Local workstation build (Linux or macOS, Employee Edition):**

   Requires **Rust** (stable) and **Node.js 22+**:

   ```sh
   git clone https://github.com/cayleb-james2008/ergon.git ~/.local/share/ergon
   cd ~/.local/share/ergon
   cd frontend && npm ci && npm run build && cd ..
   touch build.rs src/lib.rs
   cargo build --release --locked --no-default-features --bin ergon
   ```

   Launch with `./target/release/ergon` (or `--no-open` when running headless).

2. **Windows workstation (Employee Edition):**

   Direct the user to download `Ergon-Setup.exe` from the [latest release](https://github.com/cayleb-james2008/ergon/releases/latest), verify its SHA-256 checksum against `SHA256SUMS` (`Get-FileHash .\Ergon-Setup.exe`), and run the installer.

3. **Linux server / VPS self-host (requires explicit user confirmation for `sudo` and domain):**

   ```sh
   curl -fsSL https://raw.githubusercontent.com/cayleb-james2008/ergon/main/deploy/install-server.sh | sudo bash -s -- <domain>
   ```

   See [`docs/VPS-INSTALL.md`](docs/VPS-INSTALL.md) for firewall, backups, and TLS details, or [`docs/COOLIFY.md`](docs/COOLIFY.md) for Coolify / Docker Compose.

4. **Try without installing:**

   Point the user to the offline browser demo at [cayleb-james2008.github.io/ergon](https://cayleb-james2008.github.io/ergon/).

---

## Edition summary

- **Employee Edition (`ergon`, `--no-default-features`):** Public build with `/manage` and `/api/management/*` stripped at compile time.
- **Management Control Plane (`ergon-manager`, `--features management`):** For authorized operators only; compiled from source or private distribution builds.

## Mail and outbound safety

Mail sending (Gmail, Outlook, SMTP, and calendar invitations) is **off by default**. Outbound sends are disabled unless started with `ERGON_MAIL_SEND=on`, and each message still waits for explicit user approval.
