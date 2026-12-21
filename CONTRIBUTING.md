# Contributing to RustyFile

Start with [the user guide](https://rustyfile.io/) and the [API reference](README.md#api-reference).
Base changes on `master`.

## Build and run

Use Rust 1.91.0 with rustfmt and Clippy, Node.js 24 and pnpm 12.21.0.
The [toolchain file](rust-toolchain.toml) selects the Rust version when you use rustup.
Testing HLS playback requires `ffmpeg` and `ffprobe` on PATH.

```bash
git clone https://github.com/zaakirio/RustyFile.git
cd RustyFile
git switch -c fix/my-change origin/master
npm install --global pnpm@12.21.0
cd frontend
pnpm install --frozen-lockfile
pnpm build
cd ..
cargo run --locked -- --host 127.0.0.1 --port 8080 \
  --root ./test-data --data-dir ./tmp-data --cache-dir ./tmp-data/cache \
  --secure-cookie false
```

Use disposable data for development.
Open [localhost:8080](http://localhost:8080) to create the first administrator within five minutes.
Restart the server if setup expires.
The local HTTP example disables secure cookies only for development.

For frontend hot reload, keep the backend running and run `pnpm dev` from `frontend/` in a second terminal.
Open [localhost:5173](http://localhost:5173).
Vite proxies `/api` to the backend on port 8080.

## Verify the change

Reproduce the problem in the running app and add a regression test that fails before the fix.
Use `tests/helpers/mod.rs` to launch a real server with a temporary root, SQLite database and ephemeral port.
Check response bodies and the resulting files or database rows.
For an edit conflict, for example, verify that the stale save returns 412 and the first writer's bytes remain on disk.

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cd frontend
pnpm lint
pnpm build
pnpm exec playwright install chromium
cd ..
cargo test --locked
cargo build --release --locked
node frontend/tests/release.mjs target/release/rustyfile
```

Build the frontend before compiling the release binary so Rust embeds the current interface.
Run `./target/release/rustyfile` with the same local flags and repeat the affected journey.
For a ZIP download, check the archive contents and then confirm that `GET /api/health` still reports a connected database.

## Where changes belong

| Area | Guidance |
|---|---|
| `frontend/src/` | Keep API calls in `api/`, reusable UI in `components/` and routes in `pages/`. Test keyboard and touch access. |
| `src/api/` | Register routes in `mod.rs`. Protect authenticated routes with `require_auth`, use `AppError` and test rejected requests. |
| `src/services/` | Resolve paths under the configured root. Use `safe_resolve` to access a target and `resolve_entry` to rename or delete the link itself. Keep blocking work off Tokio workers. |
| `src/db/` and `migrations/` | Use `db::interact` for SQLite work. Add the next numbered migration, register it in `run_migrations` and test fresh setup, upgrade and restart. |

## Submit a pull request

Use [Conventional Commits](https://www.conventionalcommits.org/) and keep each change independently reviewable.
Include the observed failure, what changed, test commands, results and any limits on verification.
For interface changes, include the affected route, viewport and before-and-after evidence.
Update the README and [documentation site](https://github.com/zaakirio/RustyFile-Docs) when setup, limits or API behaviour change.
