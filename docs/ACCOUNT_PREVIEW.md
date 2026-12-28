# Offline account linking and cloud wardrobe

Two modes share one IPC surface:

- **Browser simulation** (`npm run dev:cloud`, port 1421): disposable in-memory
  fixtures (`tests/fixtures/desktop.js`, `tests/fixtures/cloud.js`). No real
  credentials, network requests or identity changes. A reload resets the mock
  session and slots; local wardrobe data stays in the browser test profile.
- **Native client** (the packaged launcher): when a cloud API endpoint is
  configured (Settings → *Cloud account API endpoint*), the same commands run
  in Rust against that deployment. While the setting is empty (the default,
  including older installs), the cloud UI is hidden and offline play, Microsoft
  sign-in and the local wardrobe are completely unaffected.

## Browser simulation

Run with dependencies installed by `npm ci`: `npm run dev:cloud`, then open
http://127.0.0.1:1421. Use **Offline** with a disposable username, choose the
active account, **Secure your account**, then **Continue in browser**. Approve
or deny in the second tab; no password is needed. In Wardrobe, use the cloud
icon beside a section heading to save/restore one skin and one cape slot.
Unlinking ends the simulated session without deleting the stored slots.
`python tests/cloud_preview.py` runs this flow with Playwright (port 1421 must
be free); normal dev, Tauri and release builds default the preview flag to
false and exclude the fixture/simulation copy from the production bundle.

## Native client

Implemented in `src-tauri/src/cloud.rs` against the backend contract
(envelope `{ ok, data }` / `{ ok:false, error:{ code, message } }` under
`<base>/api/v1`).

- **Endpoint:** `cloud_api_base_url` in launcher settings, nullable. HTTPS is
  required; `http://localhost` is allowed for development. A trailing slash is
  tolerated. No production endpoint ships until a deployment exists, so the
  feature stays off by default.
- **Linking:** device + PKCE (S256) flow. The launcher creates an authorization
  request, opens `authorize_url` in the system browser, then polls
  `POST /authorization/status` at the server-provided interval (honouring
  `Retry-After` on 429) until approval, denial or expiry. Cancellation from the
  dialog calls `POST /authorization/cancel` and late responses are ignored.
  Exchange happens exactly once, preferring a one-time code delivered to a
  pending attempt over the device code. The approved username must match the
  selected local offline account, and only that account (active, offline, no
  external identity provider) is ever eligible; eligibility is re-checked
  around every async boundary. Passwords stay on the website. Browser
  registration may require a Turnstile captcha; it applies only to
  `POST /auth/register` — never to login, refresh or `/authorization/*` —
  so the launcher handles no captcha itself.
- **Credentials:** access tokens (short-lived) live in memory only. Rotating
  refresh tokens live in the OS keychain next to the Microsoft tokens
  (`src-tauri/src/secrets.rs`), keyed per local account and bound to the
  configured API endpoint, so switching endpoints requires a fresh sign-in
  there. A 401 triggers one
  refresh-and-retry. Fresh tokens are only cached after the server confirms
  the account username; an unverifiable response leaves them uncached for
  the next attempt. A rejected spent refresh token clears the session locally
  and returns to the signed-out state. Tokens never enter React, launcher
  state JSON, URLs, logs or diagnostics. `unlink_account` logs out
  (`POST /auth/logout`), cancels any pending link, and wipes the keychain
  entry; local files and remote slots are kept.
- **Slots:** at most one skin and one cape per linked account, server-side
  revision-checked (`expected_revision`; `null` means create-only). A 409
  re-reads sync state and asks before any overwrite. Images are validated
  locally first (real PNG header, allowed vanilla dimensions, ≤ 1 MiB via the
  native wardrobe importer). Restore validates size, dimensions and the
  SHA-256 digest before importing through the normal wardrobe path, reuses an
  identical local copy when present, and never touches the other slot or other
  accounts' items. `set_cloud_public` toggles the per-slot
  *Show equipped to other launcher players* visibility (default private);
  `delete_cloud_item` removes a cloud slot natively (no dialog button yet).
- **Degradation:** 503/offline/missing endpoint only disables cloud actions
  with an explanation ("Cloud unavailable — you're still playing offline");
  launching offline or with Microsoft, and the whole local wardrobe, keep
  working. Errors branch on the server `error.code`, never on message text.
- **Other players / servers:** `resolve_public_cosmetics` and
  `download_public_cosmetic` implement batch resolution with a size-capped
  in-memory ETag/SHA-256 cache for launcher-local use, and
  `list_cloud_servers` / `get_cloud_server` / `create_connect_ticket`
  implement the server-list and join-ticket calls. The minimal Servers
  screen (shown only when an endpoint is configured) lists approved
  servers with maintenance badges; Join launches the selected profile with
  the ticket's account bound explicitly, and the native launch fetches a
  fresh ticket via `prepare_cloud_join` and keeps refreshing it while
  downloads run, writing it atomically (0600) to
  `<gameDir>/twilight-connect/ticket.json` for the client mod to present
  at login — so the process always starts with a seconds-old ticket and
  only one join (one ticket file) is ever in flight. In-game application
  still needs the server plugin side.
- **Deep links:** the `twilight://` scheme is registered with the OS at
  startup (Windows registry protocol key, Linux desktop entry +
  `xdg-mime`; macOS relies on polling). A second launch forwards its
  arguments to the running instance over loopback TCP (greeting-checked)
  instead of starting another app, and any `twilight://auth-complete?code=…`
  is stored for the pending attempt and preferred at exchange. The launcher
  sends `"callback": "twilight://auth-complete"` when creating the approval
  request; polling remains the fallback when the scheme is unavailable.

## IPC operations

| Operation | Inputs | Result |
| --- | --- | --- |
| `linked_account` | accountId | null or username + slot summaries (name, revision, visibility) |
| `link_account` | accountId, requestId | linked summary after explicit browser approval |
| `cancel_account_link` | accountId, requestId | cancels that pending request only |
| `unlink_account` | accountId | revokes this device's session; local files and slots kept |
| `save_cloud_item` | accountId, kind, sha256, expectedRevision | updated summary |
| `restore_cloud_item` | accountId, kind, expectedRevision | updated launcher snapshot |
| `set_cloud_public` | accountId, kind, expectedRevision, isPublicEquipped | updated summary |
| `delete_cloud_item` | accountId, kind, expectedRevision | whether the slot was deleted |
| `resolve_public_cosmetics` | usernames (≤ 50) | per-username public skin/cape metadata |
| `download_public_cosmetic` | username, kind | PNG data URL, or null when nothing is public |
| `list_cloud_servers` / `get_cloud_server` | accountId / + serverId | approved server entries |
| `create_connect_ticket` | accountId, serverId | single-use join ticket for the server plugin |
| `prepare_cloud_join` | accountId, serverId, profileId | fetches a fresh ticket and writes the handoff file into the profile game dir (ticket never reaches the frontend) |

Summaries carry a username and optional per-kind `{ name, revision,
is_public_equipped }`. A null expected revision means create-only; revisions
are compared atomically on the server and stale writes fail without
overwriting. The browser simulation implements the first seven rows in memory
for interaction tests; the rest are native-only today.

The previous notes about a pending website contract are resolved: the API
contract above is the implemented one. The mock still does not establish real
ownership, protect a server, persist sessions, or render appearances in-game.
