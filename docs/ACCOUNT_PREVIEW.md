# Offline account linking and cloud wardrobe preview

Based on d238650 (merged #104). No real credentials, remote API requests for linking or uploads, or Minecraft identity changes. The mock owns the session and two slots in memory. A page reload resets them. Local wardrobe data stays in the browser's test profile. Use disposable PNGs only.

## Run locally

With dependencies installed by npm ci, run npm run dev:cloud. Open http://127.0.0.1:1421 in a browser. Use Offline with a disposable username. Choose the active account, Secure your account, then Continue in browser. Approve or deny in the second tab. No password is required in this simulation.

Open Wardrobe, add a local skin or cape and use the cloud icon beside the section heading. Check the name before replacing a slot. Restore and equip adds the item if missing and leaves other local items alone. Unlink this device ends the simulated session without deleting the stored slots.

Run python tests/cloud_preview.py with Playwright and CHROME_BIN configured and port 1421 free. The script starts and stops its own preview. Normal dev, Tauri and release builds use the default false flag. Do not enable the preview flag in a real desktop build.

## Handoff for the API implementer

The following are proposed launcher IPC operations. They are not a finalized HTTP schema. The native implementation is pending the website contract.

| Operation | Inputs | Expected result |
| --- | --- | --- |
| linked_account | accountId | null or username and slot summaries |
| link_account | accountId, requestId | linked summary after explicit browser approval |
| cancel_account_link | accountId, requestId | cancel pending request and ignore late responses |
| unlink_account | accountId | revoke the current device session |
| save_cloud_item | accountId, kind, sha256, expectedRevision | updated summary |
| restore_cloud_item | accountId, kind, expectedRevision | updated launcher snapshot |

Each summary contains a username and optional skin and cape entries with a display name and opaque revision. A null expected revision means create only. Compare revisions atomically on the service. A stale write must fail without overwriting the current file. Store at most one of each kind per linked identity. Preserve the skin model.

Before native integration, supply the HTTPS issuer and verification URL, authorization flow and polling/backoff rules, cancellation semantics, identity and token schemas, refresh and revocation endpoints, and upload/download size, format, revision and error contracts. Include examples for denial, expiration, 401, 409, 429 and service outages. No credentials are needed for this handoff.

The native side must validate the active local account before and after asynchronous work, bind authorization to an immutable remote identity and the requested username, and use the system browser and existing OS secret storage. Never send the local account ID as proof of identity. Keep tokens and passwords out of React, serialized launcher state, URLs, logs and test fixtures. Validate PNG bytes, dimensions and digests before restoring. Distinguish confirmation from transmission and handle uncertain writes by re-reading the current revision. Keep existing offline play and Microsoft authentication independent.

The mock is for interaction tests only. It does not establish real ownership, validate arbitrary image content, protect a server, persist sessions or implement in-game rendering. Shared in-game appearance needs separate authenticated identity resolution and client integration.
