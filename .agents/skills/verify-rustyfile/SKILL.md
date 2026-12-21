---
name: verify-rustyfile
description: Verify RustyFile changes using an isolated server, Chromium, API tests and release checks.
---

# Verify RustyFile

Run from the repository root on Linux with Rust 1.91.0, Node 24, pnpm 12.21.0 and unzip.
Check available space before building.
Use the [feature map](features.md) to choose checks.
Record git revision, dirty paths and test output outside the checkout.
The browser test prints the binary digest.
Use an absolute CHROME environment path to select an installed Chromium, or install the Playwright browser.

```sh
git rev-parse HEAD
git status --short
(cd frontend && pnpm install --frozen-lockfile && pnpm lint && pnpm build)
(cd frontend && pnpm exec playwright install chromium)
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
node frontend/tests/release.mjs target/release/rustyfile
```

The browser driver creates its own temporary server, root, database, cache and administrator.
It verifies the real embedded client and checks the resulting files before closing the browser and server and removing only its fixtures.
A successful run ends with PASS release smoke test.
A health response alone does not establish a usable build.
Keep the output and hashes after cleanup.
