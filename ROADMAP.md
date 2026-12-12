# Roadmap

`winks` 0.1.0 is the command-line client for Will's Winks shortener. The server (winks-LTS) owns the links (Go, SQLite, and the `/admin` dashboard). This repository only calls that server's HTTP API. It does not store links, and it does not talk to the iOS app (winks-ios) or to the dashboard. Those clients use the same API on their own.

The product is a single-operator shortener at `https://willc.pro`, plus a local server when Will is developing. People, shell scripts, and agents share one command surface: stable JSON, a machine-readable error code, and a documented exit status. The admin token is a secret the CLI stores and sends, and never prints.

Shipped is what this tree actually does. Next is work that fits the current API and would make that daily loop trustworthy, ranked by what breaks first. Later needs a server change or a new install target. There are no dates.

The server contract this plan uses is the API table and explicit v1 non-goals in winks-LTS `FEATURES.md`, plus the live checks in `internal/winks/validation.go`. A standalone OpenAPI document is still planned as winks-LTS#3.

## Shipped

Package version `0.1.0` (`Cargo.toml`). `schema_version` is `1`. Fourteen commits sit on `main` after the `v0.1.0` tag (`c2b50ab`, published 2026-10-16, the only GitHub Release): ten add commands or change behavior, three are CI, docs, and formula changes, and one is the roadmap itself. The published binary predates all of it, which is why cutting the next tag is the first item under Next.

### Link commands

| Command | Behavior |
| --- | --- |
| `create TARGET [--slug SLUG] [--idempotent] [--expires TIMESTAMP]` | `POST /api/links`, then `PATCH` for the deadline. `--idempotent` requires `--slug`. |
| `import FILE` | Each row of list JSON or a `slug`/`targetURL` TSV through the create path. Exits 5 when any row conflicted. |
| `list` | `GET /api/links`, then filter, sort, and limit in the client. |
| `get LINK` | One link by hyphenated UUID (`GET /api/links/:id`) or by exact slug (full list, then scan). |
| `update LINK [TARGET] [--slug NEW] [--expires TS \| --clear-expires]` | `PATCH /api/links/:id`, including `slug` for an in-place rename. Alias `edit`. |
| `delete LINK` | `DELETE /api/links/:id`. Prompts on a terminal; otherwise requires `--yes`. |
| `stats [LINK]` | Click totals for one link or for every link, with the same click window as `list`. Alias `clicks`. |
| `qr LINK [-o FILE] [--terminal]` | SVG from public `GET /qr/:slug`, or a Unicode QR of `shortURL` with `--terminal`. |
| `resolve LINK` | `HEAD` the public `shortURL` without a token and without following it, so no click is counted. |
| `open LINK` | Opens `link.shortURL` in a browser. The server counts a click. |
| `copy LINK` | Clipboard copy, plus OSC 52 when stdout is a terminal. |
| `health` | Public `GET /health`. Process liveness only. |
| `status [--auth]` | Resolved URL, token source, and `GET /health`. `--auth` also presents the token. |
| `auth login\|logout\|status` | OS keychain item. Login does not call the server. |
| `config show\|path\|set\|unset` | One key, `url`. |
| `skill` | Prints `skills/winks/SKILL.md` for this package version. |
| `completions` | Shell script from `clap_complete`. bash, zsh, fish, powershell, elvish. |
| `upgrade` | Replaces an `install.sh` binary after checking `SHA256SUMS`. Refuses a brew or cargo build. |

`LINK` is a 36-character hyphenated UUID (hex, case-insensitive, normalized to uppercase) or a slug. Slugs are 1–32 ASCII letters or digits and are case-sensitive. Local validation runs before the request, including the server's full reserved-slug list, checked ahead of the character rules so `sitemap.xml` and `icon-512.png` report `reserved` rather than `invalidCharacters`.

List filters: `--slug` is a case-sensitive substring, `--target` is a case-insensitive substring of `targetURL`, `--min-clicks` and `--max-clicks` are an inclusive window, `--sort` is `created`, `clicks`, `slug`, or `target`, `--order` overrides the default (clicks and created descend; slug and target ascend), `--limit` applies after the filter. `total` is the match count before the limit. An inverted click range is exit 3 with no request. The server itself returns every link, newest first, and has no query parameters. Created-at sorting parses RFC 3339, including fractional seconds, and breaks ties by id.

`get`, `stats`, `qr`, `copy`, and `resolve` do not request the redirect, so they do not count a click. `open` does. Public QR by slug sends no token; if a token is already configured, the CLI also loads the link so the JSON can include it. `qr UUID` and `qr --terminal` need the token. QR bytes are written atomically when `-o` is set, and the parent directory must already exist.

`--idempotent` compares the stored `targetURL` with the argument after the server's normalization (`target_url.rs` ports `NormalizeTargetURL`: percent-encoding, IDNA, IPv6 zone handling). Equal forms return the stored link with `existed: true` and no POST. A different destination is exit 5 with `existing_target_url`, `requested_target_url`, `existing_id`, and `existing_short_url`. Self-loop and alias-host checks stay on the server.

### Output, errors, and retries

Success is one JSON object on stdout when the format is JSON. The default format is a table on a terminal and JSON otherwise. `--output` also accepts `plain` and `quiet`. Quiet prints only the short URL. Failures write nothing to stdout. JSON and quiet errors are one object on stderr; table and plain errors look like `error[code]: message`.

Link fields keep the server names `targetURL`, `shortURL`, `createdAt`, `clickCount`, and `expiresAt`. The CLI prints `shortURL` from the response. It does not build a short URL from `--url`, because `WILLINKS_SHORTENER_HOST` can differ from the API origin.

| Exit | `code` | When |
| --- | --- | --- |
| 0 |  | Success, including a delete cancelled at the prompt. A broken pipe is also 0. |
| 1 | `io` | Local IO other than a broken pipe. |
| 2 | `usage` | Bad arguments, or `--dry-run` on a command that does not support it. |
| 2 | `confirmation_required` | `delete` would prompt. Pass `--yes`. |
| 3 | `validation` | Local validation, or HTTP 400. |
| 4 | `not_found` | Unknown link, or HTTP 404. |
| 5 | `conflict` | Duplicate slug (HTTP 409), or `--idempotent` saw a different destination. |
| 6 | `unauthorized` | No token, or HTTP 401. |
| 7 | `network` | DNS, connect, or timeout. |
| 8 | `server` | Other HTTP statuses, or a body that was not the JSON the CLI expected. |
| 9 | `unavailable` | Keychain, clipboard, or opener. |

`--dry-run` is valid for `create`, `import`, `update`, `delete`, `open`, `copy`, and `resolve`. A dry-run create of a new slug makes no request and returns the POST it would send, plus the deadline PATCH it would follow with. Dry-run update and delete still read the current link. `--retries` (0–8, default 0) retries idempotent GETs and `PATCH` on connection failure, timeout, and HTTP 502, 503, and 504. Backoff starts at 100 ms and caps at 2 s. POST and DELETE are never retried. `--timeout` is 1–300 seconds, default 20, with a connect timeout of at most 10 seconds. Response bodies over 2_000_000 bytes are rejected. Redirects are not followed, so a 3xx is an error and the bearer token stays on the configured origin. The user agent is `winks/<version>`.

### Auth, URL, and files

Token precedence: `--token-stdin` (one raw line, no `Bearer ` prefix), then `WINKS_TOKEN`, then the OS keychain. An empty `WINKS_TOKEN` is an error and does not fall through. The token is never a flag, so it does not appear in the process list. Debug output and HTTP client errors redact it.

The keychain item is service `winks-admin-token`, account `winks`. macOS uses Keychain, Linux uses Secret Service (the release binary links libdbus statically; a daemon still has to be running), and the crate also selects the Windows keyring backend when built for Windows. `WINKS_DISABLE_KEYCHAIN=1` (also `true` or `yes`) skips the keychain. Login stores the token and does not check it with the server. `status --auth` is the check: it sends `HEAD /api/links`, falls back to `GET /api/links` on 404, 405, or 501, and reports `authorized` or exits 6. Logout deletes the local item and does not rotate the server token.

URL precedence: `--url`, `WINKS_URL`, the `url` key in the config file, then `https://willc.pro`. The value is an `http` or `https` origin with no userinfo, path, query, or fragment. Plain `http` is accepted only for localhost, `127.0.0.1`, and `::1`. The config file is `$XDG_CONFIG_HOME/winks/config.toml`, or `~/Library/Application Support/winks/config.toml` on macOS. `WINKS_CONFIG` overrides the path. Writes are atomic and mode `0600` on Unix, and unknown TOML keys are preserved. The only key the CLI sets is `url`.

`open` uses `open` on macOS, `cmd /C start` on Windows, and `xdg-open` elsewhere. `copy` uses `pbcopy`, `clip`, or `wl-copy` then `xclip`, and emits OSC 52 on a terminal (tmux-wrapped when `TMUX` is set).

### Install

The v0.1.0 release attaches archives and `SHA256SUMS` for `aarch64-apple-darwin`, `x86_64-apple-darwin`, `aarch64-unknown-linux-gnu`, and `x86_64-unknown-linux-gnu`. Those four artifacts were built locally; the release notes say later tags are built by `.github/workflows/release.yml`. `install.sh` detects OS and CPU, verifies `SHA256SUMS`, installs the binary to `~/.local/bin` (or `WINKS_INSTALL_DIR`) without `sudo`, and then writes bash, zsh, and fish completions under `$HOME`, printing the powershell and elvish one-liners. `winks upgrade` re-downloads a release, checks it against `SHA256SUMS`, and replaces the binary in place, refusing any path outside the install directory. `scripts/render-formula.sh` renders a Homebrew formula that installs the binary and shell completions. The release workflow pushes that formula to `WillCraig/homebrew-winks` when `HOMEBREW_TAP_TOKEN` is set, and skips the tap with a warning when it is not. `cargo install --locked --git` remains the source path. Rust 1.85 or newer. There is no `rust-toolchain.toml`. `unsafe_code` is forbidden.

CI on this repo runs `fmt`, `clippy -D warnings`, and `cargo test --all-targets` on GitHub-hosted `macos-15` (pinned arm64) and `ubuntu-latest` runners (the self-hosted Mac runner retired in #48; the Ubuntu job is gated on the repository being public, which it now is). Both install the Rust toolchain explicitly via `dtolnay/rust-toolchain@stable`. Tests talk to a local wiremock server with `WINKS_DISABLE_KEYCHAIN=1` and fail if the canary token appears on stdout or stderr. 114 tests pass: 60 unit, 42 CLI integration, 7 install-script, 5 upgrade.

The repository is public, as is `WillCraig/homebrew-winks`, and hosted CI is done. [Issue #6](https://github.com/WillCraig/winks-cli/issues/6) is the open post-public checklist: hosted CI, private vulnerability reporting, fork-PR approval for all external contributors, and the public tap are done, and `brew install WillCraig/winks/winks` has been smoke-checked (the formula still serves v0.1.0). What remains is the `HOMEBREW_TAP_TOKEN` secret — until it is set the release workflow warn-skips the tap bump, and failing loudly instead is deferred until the secret is confirmed set — and the next non-prerelease Release dispatch as the first end-to-end proof.

### Sharp edges that are already specified

These are current behavior, called out so Next does not pretend they are unset.

- Two validators disagree. `validate_target_url` (`src/validate.rs:83`) only checks scheme, `//`, and a non-empty host, so it accepts `https://exa mple.com/x`, `https://[127.0.0.1]/x`, and `https://example.com:99999/x`; `normalize_target_url` (`src/target_url.rs:14`) rejects all three as `unparseable`. `create` therefore spends a request on a destination the CLI could have refused, and a bare (non-idempotent) create stores whatever the server accepts.
- Lookup by slug, idempotent create, unfiltered list, unfiltered stats, and every idempotent `import` row each download every link (`find_slug`, `src/ops.rs:631`).
- A keychain that exists but cannot be reached (headless Linux with no Secret Service, no `DBUS_SESSION_BUS_ADDRESS`) fails the whole command with exit 9, including `status` and `auth status`, which are documented as working without a token (`src/keychain.rs:46`).
- `config unset url` reports `removed: true` whenever it rewrites the file, so unsetting a key that was never present still claims a removal (`src/ops.rs:448`).
- `read_limited` calls `response.text()` and only then compares the length, so the 2 MB ceiling is applied after the body is already in memory (`src/client.rs:260`).
- `list --output plain` writes seven TSV columns (`id`, `slug`, `targetURL`, …; `src/output.rs:196`); `import` accepts exactly two (`slug`, `targetURL`; `src/import.rs:107`). Only the JSON form round-trips.
- `winks status` and `winks health` can succeed while the token is missing or wrong. `status --auth` is the command that proves it.
- Self-loop and alias-host checks stay on the server. The CLI does not know `WILLINKS_SHORTENER_HOST` or `WILLINKS_ALIAS_HOSTS`.
- Click totals on the server lag real clicks by up to one 250 ms flush. The CLI prints `clickCount` as the server sent it.
- The HTTP client is reqwest with default features off, including `system-proxy`, so `HTTPS_PROXY` is not applied. There is no custom CA flag.
- The reserved-slug list is copied by hand from the server's `reservedSlugs`. A new server name is a CLI list update in the next release.
- There is no Windows archive and no musl archive. Windows keychain, clipboard, and opener code is compiled only when the crate is built for Windows. `install.sh` stops on any OS other than Linux or macOS.
- There is no `rust-toolchain.toml`; CI installs stable Rust with `dtolnay/rust-toolchain@stable` on the hosted runners, so it tracks stable rather than a pinned version. The lockfile resolves crates that need Rust 1.85 or newer, so an older toolchain fails at `cargo metadata`, not at a readable MSRV error.

## Next

Work in this section uses the existing API. New JSON fields are additive, so `schema_version` stays `1`. Each command change updates `skills/winks/SKILL.md` in the same release as the binary, because `winks skill` is versioned with the package.

### 1. Cut the next tag

The only release is `v0.1.0` from 2026-10-16. Everything since — `resolve`, `import`, `--expires`, click thresholds, `status --auth`, PATCH retries, terminal QR, OSC 52, `install.sh` completions, and `winks upgrade` itself — is on `main` and in no artifact.

Why: `brew install`, `install.sh`, and `winks upgrade` all serve the October binary, so the binary and the bundled skill document describe different command sets. A tag is the only thing that closes that gap.

Behavior changed for agents (`--idempotent` now normalizes, the reserved list grew), so this is at least a patch bump. The release workflow is the path; the tap push still depends on `HOMEBREW_TAP_TOKEN` and on item 7 below.

### 2. Make local `targetURL` validation agree with the server

Have `validate_target_url` delegate to `normalize_target_url` instead of re-implementing a weaker prefix check. Both already live in this crate; `target_url.rs` is the authority, and its tests already carry the server's rejection vectors (`https://exa mple.com/x`, `https://[127.0.0.1]/x`, `:65536`).

Why: agents branch on the local reason strings, and today `create` says nothing locally, spends a round trip, and returns a server message the skill does not describe.

### 3. Degrade to "no token" when the keychain is unreachable

`keyring::Error::PlatformFailure` should mean "no token here" for reads: return `token_source: none` with the keychain marked unavailable, instead of failing the command. Writes and deletes keep exit 9.

Why: headless Linux servers are a documented install target, and `winks status` currently cannot run on one at all, even though it is the command the docs recommend before anything else.

### 4. Read the link list once per `import`

Thread the list (or a slug index) through `import_file` instead of letting every idempotent row call `find_slug`, which issues its own `GET /api/links`.

Why: a 50-row file makes 50 full downloads today; measured at three downloads for three rows. Import is the command people point at a backup of an existing collection, so the row count is the whole point.

### 5. Report `removed` truthfully in `config unset`

Compare the key before and after the write instead of returning "the file changed", which is true whenever any other key survives.

Why: `config unset` prints a boolean that scripts read, and today it is wrong in the common case of a config file with comments or extra keys.

### 6. Cover `open` in the integration suite

`open` is the only command that changes server state and has no test: add one that puts a fake `xdg-open`/`open` on `PATH` and asserts the URL argument, plus a dry-run case that runs no opener.

Why: it is the one command where a bug silently hands the wrong URL to a browser and counts a click on it.

### 7. Fix the Homebrew tap job before the next tag

The job clones the tap, copies `winks.rb` into the fresh checkout, stages it with `git add Formula/winks.rb`, gates on `git diff --cached --quiet`, and commits with `git commit -m`. Staging before the gate is what lets a first push — where `Formula/winks.rb` is untracked in the fresh clone, invisible to `git diff --quiet` and never staged by `git commit -am` — be committed instead of reported as "Formula already up to date". `WillCraig/homebrew-winks` exists and is public, seeded manually with a tracked `Formula/winks.rb`, so routine bumps modified a tracked file and worked; the staging bug bit only when the formula was new, deleted, or renamed in the tap. The remaining blocker is operational, tracked in [#6](https://github.com/WillCraig/winks-cli/issues/6): `HOMEBREW_TAP_TOKEN` must be set, or the job warns and skips the tap update.

Why: the next tag is item 1, and the tap step failed silently under `set -euo pipefail` — one broken release is enough to leave `brew` on the old formula.

### 8. Bound the response body before buffering it

Stream the body with a capped reader (or check `Content-Length` and then read at most `MAX_BODY_BYTES + 1`) instead of calling `response.text()` and measuring afterwards.

Why: the documented 2 MB ceiling does not protect memory today, and `winks list` is the call that reads the largest body this server produces.

### 9. Let `list --output plain` feed `import`

Either give `import` a `--header`/column-mapping reader or accept the seven-column list TSV by name, so the plain export is an export.

Why: the skill already calls list JSON "the file import reads back"; the plain form is the one people can open in a spreadsheet.

Tracked elsewhere, not repeated here: named profiles ([#17](https://github.com/WillCraig/winks-cli/issues/17)), fetch-by-slug ([#30](https://github.com/WillCraig/winks-cli/issues/30)), and in-place slug rename ([#31](https://github.com/WillCraig/winks-cli/issues/31)).

## Later

These are worth doing after Next. Each one names its dependency. None of them exist on the server today.

### Get one slug without downloading every link

`find_slug` is `GET /api/links` and a linear scan. Idempotent create, `get SLUG`, `update` by slug, `delete` by slug, `qr` by slug when a token is present, `open`, and `copy` all pay that cost. A personal collection can live with it. The break is the download, not the in-memory sort. Tracked as [#30](https://github.com/WillCraig/winks-cli/issues/30).

The server change to ask for, when the download becomes painful, is fetch-by-slug. The CLI would use it inside `find_slug` and would keep filtering and sorting the full list in the client. The server feature list calls server-side search, filter, and pagination a v1 non-goal, so this waits for a real list size.

### Rename a slug without resetting its clicks

`PATCH` can change `targetURL`, `paused`, and `expiresAt`. It preserves id, slug, `createdAt`, and `clickCount`. A rename today is delete plus create: the slug becomes free, the count goes back to 0, and the id changes. Slug editing is a stated v1 non-goal. Tracked as [#31](https://github.com/WillCraig/winks-cli/issues/31).

When the server can change a slug in place and keep the count, the CLI command is `winks update LINK --slug NEW`. It uses the same local reserved-slug check as create. The CLI side now sends `slug` in the PATCH and fails (exit 8) if the returned link still has the old slug, so an older server cannot silently swallow a rename. The rename only takes effect once winks-LTS accepts `slug` in PATCH, which its `FEATURES.md` still lists as a v1 non-goal; until then `update` by destination or deadline is unchanged.

### Watch a total after you share a link

Counts are one integer per link. The server stores no uniques, referrers, or visitor metadata, and the CLI should keep printing that integer. A later `winks stats LINK --watch SECONDS` can poll and print the delta since the command started, with an interval longer than the server's 250 ms flush, so the number on screen can catch up. That is a terminal view of `clickCount`, not an analytics product.

### Windows and musl archives

The crate already selects a Windows keychain backend, and `open` / `copy` already branch for Windows. The release matrix and `install.sh` do not. A later tag can attach a Windows zip built on a Windows runner.

A musl archive is for Alpine and other non-glibc hosts, where today's `unknown-linux-gnu` binary and `install.sh` stop. The Linux keychain backend needs a Secret Service daemon even though libdbus is vendored. A static musl build should keep `WINKS_TOKEN` and `--token-stdin` working if it has to ship without Secret Service. Decide that before adding the target, so the archive's keychain story is explicit in the release notes.

### Private CA and an explicit proxy

willc.pro is public HTTPS, and local development is loopback HTTP, so this has not been required. A self-hosted origin with a private CA, or a network that requires a proxy, fails today: rustls has no `--cacert`, and system proxy support is compiled out.

Add a config `cacert` path and a config `proxy` URL, overridable by flags, applied to the one configured origin. Keep redirects disabled. Send the admin token only to that origin, which means a proxy on another host is out of the design. `winks status` should show the configured proxy. Enabling reqwest's system-proxy feature would pick up `HTTPS_PROXY` with no field in `status` to show it.

### Check the client against a shared API spec

winks-LTS#3 is the planned OpenAPI (or equivalent) document for every client. When it exists, CI should diff the CLI's routes, JSON names, and the reserved-slug list against it. Until it exists, `src/client.rs`, `src/target_url.rs`, and the server API table remain the reference. `schema_version` moves from 1 only when a JSON field is removed or renamed. Adding a field or a command does not.

### Complete link arguments with real slugs

`winks completions` emits clap's static script. Completing `winks delete <tab>` with live slugs means invoking `winks list` from the shell, which needs a token and currently downloads every link. Do this after fetch-by-slug, and keep the static script as the fallback when the token is missing.

## Out of scope

Winks stays one shared admin token. The CLI, scripts, and the iOS app send it as a bearer token. The dashboard signs in with a separate password and a cookie. Multiple users, roles, and extra tokens are a different product.

Click data stays the total on each link. Visitor metadata, unique counts, and referrers contradict the server's storage rules.

PNG QR codes, QR colors, per-link custom domains, destination malware checks, and a bulk endpoint are server v1 non-goals. Terminal QR and `winks import` cover the CLI-side needs without those server features.

The iOS app calls the server directly, as the README already describes.

## Keeping the contract

- The token stays out of flags, stdout, stderr, and debug text.
- `--url` stays an origin. The bearer token is sent only there. Redirects stay off.
- `shortURL` in output stays the server's value.
- Create and delete stay out of automatic retries.
- Local destination validation follows the server's normalizer, not a second copy of the rules.
- New commands are documented in `skills/winks/SKILL.md` at the same version as the binary.
- `schema_version` stays `1` until a breaking JSON change.
