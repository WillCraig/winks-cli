---
name: winks
description: >-
  Manage Winks short links with the winks CLI. Use when creating, listing,
  updating, deleting, or inspecting short URLs, click counts, and QR codes on
  willc.pro or another Winks server, including auth, duplicate slugs, reserved
  slugs, JSON output, and exit codes.
metadata:
  version: "{{VERSION}}"
---

# Winks CLI

CLI version: {{VERSION}}

This skill matches the `winks` binary that prints it. Run `winks --version` and `winks skill` to confirm. Prefer this CLI over hand-written HTTP calls.

The admin token is a secret. Never pass it as an argument, never print it, never log it, and never commit it.

## Setup

URL precedence, highest first:

1. `--url`
2. `WINKS_URL`
3. The `url` key in the config file
4. `https://willc.pro`

Token precedence, highest first:

1. `--token-stdin` (one raw token line; no `Bearer ` prefix)
2. `WINKS_TOKEN`
3. OS keychain item service `winks-admin-token`, account `winks`

`WINKS_TOKEN` set to an empty string is an error. It does not fall through to the keychain.

```sh
winks auth login                  # prompt, or read stdin when not a terminal
printf '%s\n' "$WINKS_TOKEN" | winks auth login --token-stdin
winks auth status --json          # token_present and token_source; never the token
winks auth logout
winks config set url https://willc.pro
winks config show --json
```

Config file: `$XDG_CONFIG_HOME/winks/config.toml`, or `~/Library/Application Support/winks/config.toml` on macOS. Override the path with `WINKS_CONFIG`. Set `WINKS_DISABLE_KEYCHAIN=1` in CI so the process does not touch the OS keychain.

`winks status --json` checks the resolved URL, whether a token is configured, and `GET /health`. `/health` is process liveness only. It does not mean the database is ready, and it does not send the token.

`winks status --auth` keeps those fields and proves the token. It sends `HEAD /api/links` with the bearer token, and the same retries as other safe reads. If HEAD answers 404, 405, or 501, it falls back to `GET /api/links` and accepts the body. Success sets `authorized` to true. A rejected token is exit 6 with HTTP 401. HEAD has no body, so `reason` may be absent; branch on `status`. A missing token is exit 6 with no HTTP status. Health is checked first, so a dead server exits before the token is presented. There is no whoami endpoint. `auth login` still only writes the keychain.

## Global flags

| Flag | Meaning |
| --- | --- |
| `--json` | JSON on stdout. Errors are one JSON object on stderr. |
| `--output json\|table\|plain\|quiet` | Explicit format. Default is `table` on a terminal and `json` otherwise. |
| `-q`, `--quiet` | Print only the short URL. Conflicts with `--json`. |
| `--non-interactive` | Never prompt. |
| `-y`, `--yes` | Skip the delete confirmation. |
| `--dry-run` | Do not mutate. Valid for `create`, `import`, `update`, `delete`, `open`, `copy`, and `resolve`. Reads may still run. `import --dry-run` prints each create request and does not POST. `resolve --dry-run` returns the link and does not HEAD the short URL. |
| `--retries N` | Retry idempotent GETs, `update` (PATCH), the HEAD from `status --auth`, and the public HEAD from `resolve`, on connection failures, timeouts, and HTTP 502, 503, and 504. `N` is 0 through 8. Default 0. POST and DELETE are not retried. |
| `--timeout SECS` | HTTP timeout, 1 through 300. Default 20. |
| `--url URL` | Server origin, without a path, query, user, or password. |
| `--token-stdin` | Read the token from stdin. |

`winks skill` and `winks completions` always print their document and ignore `--output`.

The client does not follow redirects. A 301 or 302 is an error. Point `WINKS_URL` at the final `https` origin so the bearer token is not sent to another host.

## Commands

```sh
winks create TARGET [--slug SLUG] [--idempotent] [--expires TIMESTAMP]
winks import FILE                 # list JSON, list plain TSV, or slug/targetURL TSV
winks list [--slug SUBSTR] [--target SUBSTR] [--min-clicks N] [--max-clicks N] [--sort created|clicks|slug|target] [--order asc|desc] [--limit N]
winks get LINK
winks update LINK [TARGET] [--slug NEW] [--expires TIMESTAMP | --clear-expires]   # alias: edit
winks delete LINK                 # requires --yes when it cannot prompt
winks stats [LINK] [--min-clicks N] [--max-clicks N] [--sort created|clicks|slug|target] [--order asc|desc] [--limit N]
winks qr LINK [-o FILE] [--terminal]
winks open LINK                   # browser; counts a click
winks resolve LINK                # HEAD the public short URL; does not count a click
winks copy LINK
winks health
winks status [--auth]             # --auth proves the token; plain status does not send it
winks upgrade                     # replace an install.sh binary; not brew or cargo
```

`LINK` is a hyphenated UUID or a slug. UUIDs are 36 characters, `8-4-4-4-12` hex. Anything else must be a valid slug. Slugs are case-sensitive. `get`, `update`, `delete`, `stats`, `open`, and `copy` need the admin token. `qr SLUG` is public; a token is used only to attach the link record. `qr UUID` needs the token. `qr LINK --terminal` also needs the token, because it encodes `link.shortURL` and does not invent that URL from the API origin.

`list` filters and sorts on the client. The server returns every link, newest first, and has no query API.

- `--slug` is a case-sensitive substring.
- `--target` is a case-insensitive substring of `targetURL`.
- `--min-clicks` and `--max-clicks` keep links whose `clickCount` is inside the inclusive range.
- Default order is descending for `created` and `clicks`, ascending for `slug` and `target`.
- `total` is the match count after every filter, including the click thresholds, and before `--limit`. `returned` is the number printed.
- `--min-clicks` greater than `--max-clicks` is exit 3 and makes no request.

`stats` without a link downloads every link, then applies `--min-clicks`, `--max-clicks`, `--sort`, `--order`, and `--limit` in the client. `total_clicks` is the sum of `clickCount` after the click thresholds and before `--limit`. `matched` is that count. `returned` is the number printed. Omit `--sort` to keep the server's order (newest first). `--order` without `--sort` sorts by `created`. `stats LINK` is one link and ignores those flags. The same inverted click range is exit 3 and makes no request.

`open` follows the short URL in a browser and counts a click. `get`, `stats`, `qr`, `copy`, and `resolve` do not.

`winks upgrade` replaces a binary that `install.sh` put in `WINKS_INSTALL_DIR` or `~/.local/bin`. It downloads the latest GitHub Release, or the tag in `WINKS_VERSION`, checks `SHA256SUMS`, and replaces that executable. `WINKS_RELEASE_BASE` overrides the GitHub repository root used for the download. The command does not read or change the keychain or the config file. If this binary is not in the install directory, it exits 2 and tells you to use `brew upgrade winks` or `cargo install --locked --git https://github.com/WillCraig/winks-cli`. Success fields are `version`, `path`, and `target`. A bad checksum or an archive without a `winks` binary is exit 8 and leaves the installed binary in place.

`winks resolve LINK` loads the link the same way `open` does, then sends `HEAD` to `link.shortURL` with no bearer token and without following redirects. It prints the HTTP status and the `Location` header. Use the public short URL from the link record; do not build one from the API origin. `--dry-run` returns the link and performs no HEAD. A missing `Location`, or a status other than 302, is exit 8 with `status`, `location`, and `link` in `details`. `open` is still the command that counts a click.

## JSON contract

`schema_version` is `1`. Success is one JSON object on stdout. Failure writes nothing to stdout and one JSON object to stderr. Do not scrape human text.

Success:

```json
{"ok":true,"schema_version":1,"command":"get","link":{}}
```

Error:

```json
{"ok":false,"schema_version":1,"code":"not_found","message":"Not Found","exit_code":4,"status":404,"reason":"Not Found"}
```

`status` and `reason` appear when the server sent them. `reason` is the server's `reason` string. `details` is an object for extra fields such as a slug conflict.

Link objects use the server's names:

```json
{
  "id": "550E8400-E29B-41D4-A716-446655440000",
  "slug": "docs",
  "targetURL": "https://example.com/docs",
  "shortURL": "https://willc.pro/docs",
  "createdAt": "2026-01-01T00:00:00Z",
  "clickCount": 0,
  "expiresAt": null
}
```

Use `link.shortURL` from the response. Do not build it from `WINKS_URL`; the public host can differ from the API origin.

| Command | Success fields |
| --- | --- |
| `create` | `dry_run`, `existed`, optional `link`, optional `request`, optional `deadline` |
| `import` | `dry_run`, `created`, `existed`, `conflicts`, `rows`. Exit 5 when `conflicts` is not zero. The summary stays on stdout and `ok` is false. |
| `get` | `link` |
| `list` | `total`, `returned`, `links` |
| `update` | `dry_run`, `link`, optional `request`. On a dry run, `link` is the current row and `request` is the PATCH. |
| `delete` | `dry_run`, `deleted`, `cancelled`, `link` |
| `stats` | `total_clicks`, `matched`, `returned`, `links` |
| `qr` | Server SVG: `slug`, `bytes`, optional `link`, and either `path` or `svg`. `--terminal`: `rendering` is `terminal`, `qr` is the Unicode text, optional `link`. No `svg`. |
| `open` | `dry_run`, `opened`, `link` |
| `resolve` | `dry_run`, `link`, and on a real HEAD, `status` and `location` |
| `copy` | `dry_run`, `copied`, `osc52`, `link` |
| `health` | `url`, `healthy`, `status` |
| `status` | `url`, `url_source`, `token_present`, `token_source`, `keychain_disabled`, `keychain_unavailable`, `healthy`, `status`. `authorized` is present only for `status --auth`. |
| `auth.status` | `url`, `url_source`, `token_present`, `token_source`, `keychain_disabled`, `keychain_unavailable` |
| `auth.login` | `stored`, `token_source` |
| `auth.logout` | `removed` |
| `config.show` | `url`, `url_source`, `config_path`, optional `file_url`, token fields |
| `config.set` | `config_path`, `url` |
| `config.unset` | `config_path`, `removed` |
| `config.path` | `config_path` |
| `upgrade` | `version`, `path`, `target` |

`token_source` is `stdin`, `env`, `keychain`, or `none`. `url_source` is `flag`, `env`, `config`, or `default`.

Quiet mode prints the short URL and nothing else. It prints nothing when there is no short URL (dry-run create of a new slug, health, a cancelled delete). A delete prints the short URL only when `deleted` is true. Prefer `--json` when the exit details matter.

`winks qr SLUG` on a terminal writes raw SVG to stdout. In JSON mode, or when stdout is not a terminal, the SVG is the `svg` string unless `-o FILE` is set. `-o` writes the file and omits `svg`.

`winks qr LINK --terminal` prints a Unicode QR of `link.shortURL` for a phone pointed at the terminal. The code uses medium error correction and a four-module quiet zone. It does not download the server SVG. JSON sets `rendering` to `terminal` and puts the Unicode in `qr`. `--terminal` cannot be combined with `-o`.

`winks copy` still tries the desktop clipboard (`pbcopy`, `clip`, or `wl-copy` then `xclip`). When stdout is a terminal it also writes an OSC 52 sequence (`ESC ] 52 ; c ; <base64> BEL`). Inside tmux (`TMUX` is set) the sequence is wrapped so tmux will pass it through. The sequence is written before human-readable output, and to stderr in JSON mode so stdout stays one JSON object. `copied` is true when the desktop tool succeeded. `osc52` is true when the sequence was written. If the desktop tool is missing and stdout is not a terminal, the command exits 9 and the message points at `link.shortURL`. A terminal that ignores OSC 52 still exits 0 when the desktop copy succeeded. A missing desktop tool on a terminal still exits 0, with `copied` false and `osc52` true.

## Exit codes

Branch on `code` when you can. The process status is the fallback.

| Exit | `code` | Meaning |
| --- | --- | --- |
| 0 |  | Success, including a delete the user cancelled at a prompt. |
| 1 | `io` | Local file or unexpected IO failure. |
| 2 | `usage` | Bad arguments, or `--dry-run` on a command that does not mutate. |
| 2 | `confirmation_required` | `delete` would prompt, but stdin is not a terminal, `--non-interactive` is set, or `--token-stdin` already consumed stdin. Pass `--yes`. |
| 3 | `validation` | Local validation or HTTP 400. |
| 4 | `not_found` | No such link, or HTTP 404. |
| 5 | `conflict` | Duplicate slug (HTTP 409), or `--idempotent` found a different destination. |
| 6 | `unauthorized` | No token, or HTTP 401. |
| 7 | `network` | DNS, connection, or timeout. |
| 8 | `server` | HTTP 5xx, an unexpected status, or a body that was not valid JSON. |
| 9 | `unavailable` | Keychain, clipboard, or opener is unavailable. |

## Slugs and destinations

Custom slugs are 1–32 ASCII letters or digits, case-sensitive. These names are reserved, case-insensitively, and checked before the character rules: `admin`, `login`, `logout`, `static`, `health`, `favicon.ico`, `robots.txt`, `api`, `qr`, `sitemap.xml`, `favicon.svg`, `apple-touch-icon.png`, `site.webmanifest`, `og.png`, `winks`, `assets`, `index.html`, `og-image.png`, `icon-32.png`, `icon-192.png`, `icon-512.png`.

Local slug failures use the server's reason strings: `Invalid slug: reserved`, `Invalid slug: invalidLength`, `Invalid slug: invalidCharacters`.

Destinations must be absolute `http` or `https` URLs, at most 2048 bytes, with no control characters. The server stores the normalized `targetURL`. It rejects the shortener host and its alias hosts (`Invalid targetURL: selfLoop`), and rejects other bad URLs with `Invalid targetURL: unparseable`, `invalidScheme`, `controlCharacters`, or `tooLong`. `--idempotent` compares destinations with that normalization. Self-loop checks stay on the server.

Omit `--slug` to let the server generate 7 characters. That create is not idempotent.

## Duplicate slugs

A second create with the same slug returns exit 5. `details.slug` is set. The server reason looks like `Slug 'docs' is already in use.`

```sh
winks --json create https://example.com/docs --slug docs --idempotent
```

- Same slug and the same destination after server normalization: exit 0, `existed: true`, and the stored `link`. No POST. Normalization follows the server: percent-encoding, and IDNA for a non-ASCII host. Scheme case and ASCII host spelling stay as stored, so `HTTPS://Example.COM/a` and `https://example.com/a` are different.
- Same slug and a different destination: exit 5, `code` `conflict`, no HTTP status. Read `details.existing_target_url`, `details.requested_target_url`, `details.existing_id`, and `details.existing_short_url`. The existing row stays. Pick a new slug or run `winks update EXISTING_ID NEW_URL`.
- A destination on the shortener host is not a local error. The server still answers `Invalid targetURL: selfLoop`.

`--idempotent` without `--slug` is exit 2. Do not retry a bare create; it will conflict again.

## Renaming a slug

```sh
winks update LINK --slug NEW
winks update LINK --slug NEW NEW_TARGET
```

`winks update LINK --slug NEW` sends `slug` in `PATCH /api/links/<id>`, alone or together with a new destination and `--expires`/`--clear-expires`. The link keeps its id, `createdAt`, and `clickCount`; this is not a delete plus create. Use the returned `link.shortURL` afterwards, not the old slug.

- The new slug uses the same local check as `create --slug`: reserved names (checked first), then length, then characters, with the same reason strings. A bad slug is exit 3 and makes no request at all, including no lookup of `LINK`.
- A slug already in use is exit 5, `code` `conflict`, with `details.slug` set to the requested slug.
- `--dry-run` loads the current link and puts the PATCH (including `slug`) in `request` without sending it. The printed `link` is still the old slug.
- The server must accept `slug` in PATCH. An older server ignores the field: a rename alone fails there, and a rename combined with a destination returns the old slug — the CLI then exits 8 with `code` `server` and a "did not rename the slug" message, with `details.requested_slug`, `details.slug`, and `details.link`. Do not report a rename as done in that case.
- One of a destination, `--slug`, `--expires`, or `--clear-expires` is required; none of them is exit 2, `usage`.

## Deadlines

`expiresAt` is the server's deadline. A null value means the link does not expire. When the timestamp is no longer in the future, `GET /:slug` is a 404 and does not count a click. The slug and `clickCount` stay. Clearing `expiresAt` makes the link resolve again.

`POST /api/links` accepts `targetURL` and an optional `slug` only. It ignores `expiresAt`. The CLI does not put the field in the POST body, and it does not delete the link to fake expiry.

```sh
winks create https://example.com/talk --slug talk --expires 2026-12-31T23:59:59Z
winks update talk --expires 2026-12-31T23:59:59Z
winks update talk https://example.com/other --expires 2026-12-31T23:59:59Z
winks update talk --clear-expires
```

- `--expires` is RFC3339 with whole seconds and either `Z` or a numeric offset (`2026-06-01T12:00:00-07:00`). Fractional seconds, a lowercase `t` or `z`, and a missing offset are exit 3, `Invalid expiresAt.`, with no request.
- A past timestamp is valid. The server stops the redirect immediately and keeps the row.
- `create --expires` POSTs the link, then PATCHes `{ "expiresAt": "<timestamp>" }` to `/api/links/<id>`. The printed `link` is the PATCH response, so `link.expiresAt` is the server's value. `--retries` applies to that PATCH only. POST is still not retried.
- If the PATCH fails, the command exits with that error. `details.link` is the created row and `details.expiresAt` is the timestamp that was not saved. The link was not deleted. Retry with `winks update SLUG --expires TIMESTAMP`.
- `--idempotent` with `--expires` still skips POST when the destination matches, then PATCHes the deadline onto that row. A different destination is still exit 5 and does not change `expiresAt`.
- `update LINK --expires` sends only `expiresAt`. Add a destination to send `targetURL` and `expiresAt` together. `--clear-expires` sends `expiresAt: null` and can be combined with a new destination. One of a destination, `--slug`, `--expires`, or `--clear-expires` is required.
- Dry-run create of a new slug makes no request. `request` is the POST (no `expiresAt`). `deadline` is the PATCH, and its path is `/api/links/{id}` until the create response supplies the id. Dry-run of an existing idempotent slug puts the real id in `deadline.path`. Dry-run update puts the PATCH in `request` and leaves `link` as the current row.
- `list`, `get`, and the other link commands print `expiresAt`. Plain list adds it as the last TSV column. An older server that omits the field is printed as null. Import does not set a deadline.

## Auth failures

Exit 6 with no `status` means the CLI has no token. Run `winks auth status --json`. If `token_present` is false, log in or set `WINKS_TOKEN`. `winks status --auth` is the check that presents the token without downloading every link. A missing token there is also exit 6 with no HTTP status.

Exit 6 with `status` 401 means the token was sent and rejected. Do not retry it. Replace it with `winks auth login` or a new `WINKS_TOKEN`. Do not print the old value. `winks status --auth` reports that 401 in `status` and sets `details.authorized` to false.

## Retries

Safe to retry: `health`, `status` (including `status --auth`), `list`, `get`, `stats`, `qr`, `resolve`, and `update` (PATCH) with the same destination, the same `expiresAt`, or the same `slug`. Pass `--retries 2` or rerun. PATCH is idempotent, so `--retries` applies to connect failures, timeouts, and HTTP 502, 503, and 504. POST and DELETE are not retried. Retry `delete --yes` only by running it again when you are not sure the first attempt arrived; a second successful delete of a gone link is exit 4.

Do not retry `create` unless you send `--idempotent` and a slug. A retried create without a slug can insert a second link. A network error on create can mean the link was stored; look it up with `winks get SLUG` before creating again.

Retry exit 7. Retry exit 8 when `status` is 502, 503, or 504, including on `update`. Do not retry 400, 401, 404, 409, or 500. Production HTTP 500 hides the reason as `Something went wrong.` Back off and retry reads and `update`. For a custom slug, retry create with `--idempotent`.

## Delete and dry run

Non-interactive delete without `--yes` exits 2, `confirmation_required`, and does not call the server.

```sh
winks --json --yes delete docs
winks --json --dry-run delete docs
```

Dry-run create without `--idempotent` makes no request. Dry-run update and delete load the current link, then skip the mutation. On a dry-run update, `link` is still the old destination.

## Import

`winks list --json` is the file `winks import` reads back. `winks list --output plain` also reads back: import skips its leading `total=`/`returned=` summary lines and picks `slug` and `targetURL` out of its seven-column TSV header (`id`, `slug`, `targetURL`, `shortURL`, `createdAt`, `clickCount`, `expiresAt`) by column name, ignoring the other columns. A TSV header naming both `slug` and `targetURL` in any position works the same way, and data rows must then have as many tab-separated columns as the header. With no header, a two-column `slug`/`targetURL` TSV is still accepted positionally, as before. An empty slug lets the server generate one.

Each row uses the create path. A row with a slug is idempotent, so it uses the same destination comparison as `winks create --idempotent`. `--dry-run` prints the POST a new row would send and performs no POST. An existing idempotent row is still resolved before any POST, by slug when the server supports fetch-by-slug and from the list otherwise.

The summary is one JSON object on stdout: `created`, `existed`, `conflicts`, and `rows`. A created or existing row has `link`. A row that already existed also has `existed: true`. A dry-run create has `request` instead of `link` and does not increment `created`. A conflict has `details` and no `link`. Read `details.existing_target_url`, `details.requested_target_url`, `details.existing_id`, and `details.existing_short_url`.

A conflict does not stop the file. When any row conflicted, the process exits 5, `ok` is false, and stderr is empty. Import does not delete. Any other error stops the file. Rows already created in that run stay, and the error includes `details.index`.

## Tests and cleanup

Use an obvious slug such as `zzsmoke` plus a short suffix. Delete every link you create, including after a failed update:

```sh
winks --json --yes delete "$SLUG" || true
winks --json get "$SLUG"   # expect exit 4
```
