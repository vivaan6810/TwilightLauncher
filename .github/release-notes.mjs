import { readFileSync } from "node:fs";

const read = path => JSON.parse(readFileSync(new URL(path, import.meta.url), "utf8"));
// A Windows checkout can hand the file back with CRLF, so normalize before matching.
const text = path => readFileSync(new URL(path, import.meta.url), "utf8").replace(/\r\n?/g, "\n");
const history = read("../src/release-history.json");
const { version } = read("../src-tauri/tauri.conf.json");
const manifest = read("../package.json");
// The crate version is what the updater used to compare releases against, so a
// forgotten bump made a launcher offer its own release as an update for ever.
const workspace = /^\[workspace\.package\][^[]*?^version\s*=\s*"([^"]+)"/m.exec(text("../Cargo.toml"))?.[1]
  ?? /^version\s*=\s*"([^"]+)"/m.exec(text("../Cargo.toml"))?.[1];
const lock = /name = "twilight-launcher"\s+version = "([^"]+)"/.exec(text("../Cargo.lock"))?.[1];
const npmLock = read("../package-lock.json");
if (npmLock.version !== version || npmLock.packages[""].version !== version) {
  throw new Error("Update both root versions in package-lock.json.");
}
for (const name of ["twilight-core", "twilight-launcher", "twilight-updater"]) {
  if (!text("../Cargo.lock").includes('name = "' + name + '"\nversion = "' + version + '"')) throw new Error("Check Cargo.lock for " + name);
}
const categories = [["added", "Added"], ["changed", "Changed"], ["removed", "Removed"]];

if (manifest.version !== version || workspace !== version || lock !== version) {
  throw new Error(
    `Every version must agree: package.json ${manifest.version}, tauri.conf.json ${version}, `
    + `Cargo.toml ${workspace}, Cargo.lock ${lock}.`,
  );
}
const [, , patch] = version.split(".").map(Number);
if (patch > 9) {
  // Patches stay single digit: the tenth change after a minor bump is a minor bump.
  throw new Error(`v${version} has a two-digit patch. Bump the minor instead, e.g. 1.9.0.`);
}
if (Object.keys(history)[0] !== version) {
  throw new Error(`Add v${version} first in src/release-history.json before publishing.`);
}
for (const [release, entry] of Object.entries(history)) {
  if (!/^\d+\.\d+\.\d+$/.test(release)
    || !categories.every(([key]) => Array.isArray(entry?.[key])
      && entry[key].every(note => typeof note === "string" && note.trim() && !/[\r\n]/.test(note)))
    || !categories.some(([key]) => entry[key].length)) {
    throw new Error(`Invalid changelog entry for ${release}.`);
  }
}

const entry = history[version];
console.log("TwilightLauncher is published by TwilightLaunchr. It is not an official Minecraft product and is not approved by or associated with Mojang or Microsoft.\n");
console.log(categories.map(([key, label]) => {
  const notes = entry[key].map(note => `- ${note}`).join("\n");
  return `## ${label}\n\n${notes || `No ${label.toLowerCase() === "removed" ? "removals" : label.toLowerCase() === "added" ? "additions" : "changes"} recorded.`}`;
}).join("\n\n"));
