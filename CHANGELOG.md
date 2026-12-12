# Changelog

User-facing release notes are generated from `src/release-history.json`. This file adds the engineering detail for each release.

## 1.1.8 (unreleased)

### Added
- Wardrobe shows "Applying to Minecraft…" while a skin or cape change is in progress.

### Changed
- Linked (Horizon) accounts reuse their Java session in memory instead of asking Horizon for a forced renewal on every wardrobe open, change, and Java launch. Measured on a live linked account: the Horizon session call took 6.5 s cold and 6.0 s warm; a Minecraft profile request with the reused token took 0.3–0.7 s.
- A Mojang 401 on a reused session fetches one fresh Horizon session and retries once.
- Wardrobe errors distinguish a required Horizon sign-in, missing Java ownership, a temporary Horizon renewal failure, a Horizon helper failure, and Minecraft HTTP failures (401, 429, 400, timeout, offline).
- Official cape states are updated locally after equipping or hiding a cape, so the equipped marker stays correct until the next refresh.

### Fixed
- A temporary Horizon renewal failure after a skin or cape change was reported as "Sign in again in Twilight Accounts", which made the linked session look invalid.
- Review fixes (Sourcery, CodeRabbit): Horizon helper stderr is never shown in errors; unknown Horizon sign-in states are no longer reported as "retry"; a 401 renews only a reused token and always evicts the rejected one (never a newer session); 403 has its own message; every session stage is timed, including reuse and "not reusable"; a rejected session-file entry is removed without touching its target; the cape selection is saved before it is shown; "Applying to Minecraft…" is tracked per account.

## 1.1.7

### Added
- Profile icons: choose a built-in icon or upload an image when creating a profile, and change it in Profile Settings → Profile icon.
- Backgrounds: Dark, Light, OLED (pure black), and Custom with image upload and blur. A thin top line follows the accent color.

### Changed
- Clicking a recent profile card on Home opens that profile's Content tab; Play still launches directly.
- Official cape thumbnails crop the texture to the cape's back panel and outline the equipped cape.
