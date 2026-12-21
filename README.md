<p align="center">
  <img src="https://raw.githubusercontent.com/zaakirio/RustyFile/v0.2.0/assets/banner.png" alt="RustyFile" width="500" />
</p>

<p align="center">Browse, edit and share files on your own server.</p>

<p align="center">
  <a href="https://rustyfile.io/">Documentation</a> ·
  <a href="https://github.com/zaakirio/RustyFile/releases/tag/v0.2.0">Release v0.2.0</a> ·
  <a href="https://github.com/zaakirio/RustyFile/actions/workflows/ci.yml">CI</a> ·
  <a href="LICENSE">MIT license</a>
</p>

RustyFile serves a local directory through a web interface embedded in a Rust binary.
It stores accounts, share links and the search index in SQLite.
Your files stay in the directory you choose.

## Quick start

Choose one installation method.
These examples bind to the local machine and disable secure cookies for local HTTP only.
Open [localhost:8080](http://localhost:8080) and create the administrator account within five minutes of startup.
If setup expires, restart RustyFile.

### Linux binary

The [release](https://github.com/zaakirio/RustyFile/releases/tag/v0.2.0) includes Linux builds for AMD64 and ARM64.
Use `arch=arm64` on 64-bit ARM machines.

```bash
(
set -e
version=0.2.0
arch=amd64
archive="rustyfile-${version}-linux-${arch}"
url="https://github.com/zaakirio/RustyFile/releases/download/v${version}"
curl -fsSLO "$url/$archive.tar.gz"
curl -fsSLO "$url/$archive.tar.gz.sha256"
sha256sum --check "$archive.tar.gz.sha256"
tar -xzf "$archive.tar.gz"
"./$archive/rustyfile" --host 127.0.0.1 --root ./files --secure-cookie false
)
```

The archive extracts into a versioned directory.
The command above serves `./files` and creates `./rustyfile-data` in your working directory.

### Docker

```bash
mkdir -p files
docker run -d --name rustyfile --restart unless-stopped \
  -p 127.0.0.1:8080:80 \
  -v "$PWD/files:/data" \
  -v rustyfile_state:/config \
  -e RUSTYFILE_SECURE_COOKIE=false \
  ghcr.io/zaakirio/rustyfile:0.2.0
```

The image runs as UID 1000.
Give that user read and write access to the mounted folder.
Keep the `/config` volume when you replace the container.
It holds the database and the default cache at `/config/cache`.

## Working with files

| Task | Behaviour and limits |
|---|---|
| Browse | Sort by name, size, date or type. Folders appear first. The browser requests 100 entries per page and listens for changes. |
| Search | Press Ctrl+F or Cmd+F and enter at least two characters. Search names, contents or both in the current folder and its descendants. Content indexing covers [supported text types](https://github.com/zaakirio/RustyFile/blob/v0.2.0/src/services/search_index.rs) up to 1 MiB. |
| Edit | Open UTF-8 text up to 5 MiB. Use Ctrl+S or Cmd+S to save. If someone changed the file, copy your draft before reloading and merging the edits. Blocked extensions also apply to saves. |
| Upload | Drop files or use Upload. Pause and resume in the current browser session. Each upload keeps its original destination. If that name already exists, choose another name and retry. |
| Share | Create a download link to a file or folder, or an upload-only drop link to a folder. Set a password or expiry if needed. Revoke links under Shares. Drop uploads add a numeric suffix on name conflicts. |
| Archive | Download a folder or selection as ZIP. Extract ZIP, TAR.GZ and TGZ into a sibling folder. Extraction stops on conflicts and allows up to 100,000 entries, 4 GiB per entry and 10 GiB total. |
| Preview | View images and play browser-supported audio and video directly. Seeking uses HTTP byte ranges. The separate HLS API requires `ffmpeg` and `ffprobe`, both included in the Docker image. |

Deletion is permanent.
Deleting a symbolic link removes the link and leaves its target intact.

## Configuration and deployment

Command-line flags take priority over `RUSTYFILE_*` environment variables, then `config.toml` in the working directory, then built-in defaults.
See [config.toml.example](https://github.com/zaakirio/RustyFile/blob/v0.2.0/config.toml.example) and run `rustyfile --help` for all options.

```toml
[default]
host = "127.0.0.1"
port = 8080
root = "/srv/files"
data_dir = "/var/lib/rustyfile"
cache_dir = "/var/lib/rustyfile/cache"
```

| Variable | Binary default | Purpose |
|---|---|---|
| `RUSTYFILE_HOST`, `RUSTYFILE_PORT` | `0.0.0.0`, `8080` | Listen address and port. The container listens on port 80. |
| `RUSTYFILE_ROOT` | `./data` | Files to serve |
| `RUSTYFILE_DATA_DIR` | `./rustyfile-data` | Database, thumbnail cache and HLS cache |
| `RUSTYFILE_CACHE_DIR` | `./rustyfile-data/cache` | Temporary upload storage |
| `RUSTYFILE_MAX_UPLOAD_BYTES` | `52428800` | Maximum TUS file size and request body limit, 50 MiB |
| `RUSTYFILE_TUS_EXPIRY_HOURS` | `24` | Lifetime of incomplete uploads |
| `RUSTYFILE_MAX_LISTING_ITEMS` | `10000` | Maximum entries per directory page |
| `RUSTYFILE_BLOCKED_UPLOAD_EXTENSIONS` | [Default list](https://github.com/zaakirio/RustyFile/blob/v0.2.0/src/config.rs) | Comma-separated extensions including the dot |
| `RUSTYFILE_SECURE_COOKIE` | `true` | Require HTTPS for the session cookie |
| `RUSTYFILE_TRUSTED_PROXIES` | `127.0.0.1` | Proxy IPs trusted to supply forwarding headers |
| `RUSTYFILE_CORS_ORIGINS` | `same-origin` | Allowed origins |
| `RUSTYFILE_JWT_EXPIRY_HOURS` | `2` | Session token lifetime |
| `RUSTYFILE_SETUP_TIMEOUT_MINUTES` | `5` | First-run setup window |

Complete setup before allowing remote access.
For a public deployment, use an HTTPS reverse proxy, keep secure cookies enabled and forward the original Host header.
Configure trusted proxy IPs, allow uploads up to your chosen limit and disable response buffering for `/api/events`.
Keep the database and cache outside the served root.
Back up both the files and persistent state before upgrading.
RustyFile applies database migrations at startup.

## API reference

Check `GET /api/health` for `{"status":"ok","db":"connected"}`.
Use `GET /api/setup/status` to check onboarding and `POST /api/setup/admin` with `username`, `password` and `password_confirm` to create the first account.
Setup and `POST /api/auth/login` set an HttpOnly session cookie.
Use `POST /api/auth/refresh` to renew it and `POST /api/auth/logout` to sign out.
Protected endpoints also accept `Authorization: Bearer <token>`.

Paths are relative to the served root.
Encode each URL path segment separately.
Use `/api/entries` for file operations, especially when a path starts with `search` or `download`.
The original `/api/fs` file routes remain available alongside their reserved search and download endpoints.

| Request | Behaviour |
|---|---|
| `GET /api/entries` or `GET /api/entries/{path}` | List a folder or read metadata. Use `sort=name\|size\|modified\|type`, `order=asc\|desc`, `limit` and `offset`. Listings include `total` and `truncated`. |
| `GET /api/entries/{path}?content=true` | Read editable text with its `revision`. |
| `PUT /api/entries/{path}` | Send raw bytes. Pass the returned revision verbatim as `If-Match` to reject stale saves with HTTP 412. A successful save returns the new revision. Unconditional writes can overwrite existing files. |
| `POST /api/entries/{path}` | Create a folder with `{"type":"directory"}`. |
| `PATCH /api/entries/{path}` | Rename or move with `{"destination":"new/path"}`. Overwrite defaults to false. |
| `DELETE /api/entries/{path}` | Delete a file, link or directory tree. |
| `GET /api/fs/download/{path}` | Download a file with Range and conditional request support. Request inline display with `?inline=true`. |
| `GET /api/fs/search?q=report` | Select `scope=names\|content\|both`. Filter by `type`, `path`, `min_size`, `max_size`, `after` or `before`. Use `limit` and `offset` for paging. The default is 50 hits and the maximum is 200. |
| `GET /api/events` | Subscribe to directory changes with server-sent events. |
| `GET /api/archive/download?path=folder` | Stream one folder as ZIP. Use POST with `{"paths":["a","b"]}` for a selection of up to 10,000 paths. |
| `POST /api/archive/extract` | Extract with `{"path":"notes.zip"}` and optional `dest`. |
| `GET /api/thumbs/{path}` | Request a cached JPEG thumbnail up to 300 pixels per side. |
| `GET /api/hls/playlist/{path}` | Fetch the playlist and follow its `/api/hls/segment/{key}/{index}.ts` URLs to receive transcoded segments. |

### Resumable uploads

Send `OPTIONS /api/tus` to discover capabilities.
Start an upload with `POST /api/tus`, `Tus-Resumable: 1.0.0`, `Upload-Length` and `Upload-Metadata`.
Base64-encode the values for `filename` and `destination` separately.
The destination is a folder relative to the root.
Omit it for the root folder.
An empty upload completes at creation.

Use the returned `Location` for HEAD to read the current offset, PATCH to append bytes or DELETE to cancel.
Supply `Upload-Offset` and `Content-Type: application/offset+octet-stream` on PATCH.
HTTP 409 can indicate an offset mismatch or a destination conflict.
Check the current offset before retrying.

### Sharing

Use `POST /api/shares` with `path`, `kind` (`download` or `drop`), optional `password` and optional `expires_in_hours`.
Use `GET /api/shares` to list links and `DELETE /api/shares/{token}` to revoke one.
Recipients open `/share/{token}` without an account.
The public API uses `GET /api/public/shares/{token}` for metadata, `POST /verify` to check a password, `GET /download` for files or folder ZIPs and `POST /upload` for multipart drops.
Append these operation paths to the metadata URL.
For protected links, send the password as JSON to the verification endpoint and pass its short-lived `download_token` in the `X-Share-Token` header for subsequent requests.
Direct download URLs also accept the short-lived token in the `t` query parameter.

## Development

See [CONTRIBUTING.md](https://github.com/zaakirio/RustyFile/blob/v0.2.0/CONTRIBUTING.md) to build from source, run the tests or submit a change.
