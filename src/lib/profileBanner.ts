import type { Profile } from "../types/launcher";

const versions = new Set("1.6 1.8 1.9 1.11 1.12 1.13 1.14 1.15 1.16 1.17 1.19 1.21 1.21.4 1.21.5 1.21.6 1.21.9 1.21.11 26.1 26.2 26.3 26.4".split(" "));
const shared = new Map([
  ["1.18", "1.17"], ["1.21.7", "1.21.6"], ["1.21.8", "1.21.6"], ["1.21.10", "1.21.9"],
]);

export function profileBanner(profile: Profile) {
  // Interpolated into a CSS url("…") by callers: only a whole-string base64
  // canvas data URL qualifies, so stored text can never break out of the
  // quoted url(...) or smuggle in another destination.
  if (profile.banner_screenshot && /^data:image\/(?:png|jpe?g|webp|gif);base64,[A-Za-z0-9+/]+={0,2}$/.test(profile.banner_screenshot)) return profile.banner_screenshot;
  const match = /^(\d+\.\d+)(\.\d+)?(?:-(?:pre|rc|snapshot)-?\d+)?$/i.exec(profile.mc_version);
  for (const key of match ? [match[1] + (match[2] ?? ""), match[1]] : []) {
    const art = shared.get(key) ?? key;
    if (versions.has(art)) return `/profile-banners/${art}.webp`;
  }
  return "/profile-banners/default.webp";
}
