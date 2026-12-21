# RustyFile 0.2.1

Back up your files and state directory before upgrading.
Startup migrates the database from schema 3 to 5 and rebuilds the search index.
Keep the state directory private because the index contains searchable text.

## What changed

- The editor checks revisions before saving and keeps drafts when a save conflicts.
- After a session expires, sign in with the same account in the same tab to recover a draft.
  Reloading or closing the tab clears it.
- Deletion acts on the selected link or visible files and asks for confirmation.
- Uploads keep their original destination and refuse to overwrite existing files.
- Search supports file contents, and directory and search results have page controls.
- Share links support downloads and upload-only folders.
- ZIP downloads, live updates, keyboard navigation and mobile controls have new regression checks.

## Installation

Use the versioned Linux archive and verify its SHA-256 checksum, or run `ghcr.io/zaakirio/rustyfile:0.2.1`.
The container needs write access to `/data` and `/config` as UID 1000.
Use HTTPS for the default secure session cookie.
See the [installation guide](https://rustyfile.io/getting-started/installation/).
