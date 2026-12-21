# Feature map

| User entry | Control | Expected result and scope |
|---|---|---|
| First run and folder download | Browser driver in SKILL.md | Account created, prefix-matching user file preserved, ZIP contents and CRC pass and server stays healthy |
| Browse and delete | Same driver | Deleting a symbolic link preserves target bytes and bulk deletion preserves hidden siblings |
| Share dialog | Same driver | Keyboard focus stays inside, returns to trigger, recipient sees the chosen folder |
| Browse and search | Same driver | Three open tabs allow requests and the last item is reachable through both pagers |
| Upload | Same driver | Nested and empty files exist with expected bytes |
| Editor | Same driver | Loading and large files resist accidental saves, stale edits and original revision survive session expiry and same-account sign-in |
| Narrow screen | Same driver | Chromium touch emulation at 390 by 844 can create, select, share and remove a folder and keep the active editor |
| Live updates | `cargo test --locked --test events --test search_test` | Linux real filesystem changes propagate without a read loop |
| File and session API | `cargo test --locked --test storage_regression --test release_regression` | Concurrent writes, conditional downloads, same-second refresh and upload conflicts preserve data |
| Published binary | Verify the release archive checksum and version from README, then pass the extracted binary to the driver | Record tag, SHA, asset digest and matching version alongside the same user actions |
| Container | `scripts/container-smoke.sh ghcr.io/zaakirio/rustyfile:0.2.0` | Docker required. Record image digest, healthy startup on separate empty mounts and embedded client asset reference |

Use the same viewport, theme, seed and state before and after a visual change.
Physical touch devices and a deployed server require separate checks.
