// Test the production bridge without a browser storage fallback.
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { runInNewContext } from "node:vm";
import { build } from "esbuild";

const { outputFiles } = await build({
  entryPoints: ["src/lib/bridge.ts"], bundle: true, write: false, format: "iife", globalName: "bridge",
});
const calls = [];
let release;
const pending = new Promise(resolve => { release = resolve; });
const window = { __TAURI_INTERNALS__: {
  async invoke(cmd, args) {
    calls.push([cmd, args === undefined ? undefined : JSON.parse(JSON.stringify(args))]);
    if (cmd === "set_active_account" && args.accountId === "removed") {
      await pending;
      throw { code: "account_removed", message: "Missing account" };
    }
    return args;
  },
} };
const { LauncherBridge: api, LauncherError } = runInNewContext(outputFiles[0].text + "\nbridge", { window });

const first = api.setActiveAccount("removed");
const second = api.setActiveAccount("next");
await Promise.resolve();
assert.deepEqual(calls, [["set_active_account", { accountId: "removed" }]]);
release();
await assert.rejects(first, err =>
  err instanceof LauncherError && err.code === "account_removed" && String(err) === "Missing account");
assert.equal((await second).accountId, "next");
assert.equal(calls.length, 2);

calls.length = 0;
await assert.rejects(api.renameWardrobeSkin("hash", "   "));
await assert.rejects(api.renameWardrobeSkin("hash", "a\nb"));
await assert.rejects(api.renameWardrobeSkin("hash", "a".repeat(65)));
await api.fetchLoaderVersions("none", "1.21");
assert.equal(calls.length, 0);
await api.renameWardrobeSkin("hash", "  Test  ");
await api.selectOfficialCape("next", null);
await api.renameOrMove("one", "config", "renamed");
await api.fetchLoaderVersions("forge", "1.21");
await api.updateSettings({theme:"light"}, {theme:"oled"});
// Announcement bridge calls keep their exact IPC shape.
const sampleAnnouncement = { id: "ann-1", title: "T", body: "B", level: "info",
  created_at: "2026-12-28T10:00:00Z", updated_at: "2026-12-28T11:00:00Z", expires_at: null, url: null };
await api.latestAnnouncement();
await api.markAnnouncementSeen(sampleAnnouncement);
assert.deepEqual(calls, [
  ["rename_wardrobe_skin", { sha256: "hash", name: "Test" }],
  ["select_official_cape_cmd", { accountId: "next", capeId: null }],
  ["explorer_rename_or_move", { profileId: "one", fromRel: "config", toRel: "renamed" }],
  ["fetch_loader_versions", { loader: "forge", mcVersion: "1.21" }],
  ["update_launcher_settings", { settings: {theme:"light"}, previous: {theme:"oled"} }],
  ["latest_announcement", {}],
  ["mark_announcement_seen", { announcement: sampleAnnouncement }],
]);
assert.equal(calls.length, 7);
delete window.__TAURI_INTERNALS__;
await assert.rejects(api.getState());
console.log("PASS desktop account queue, error mapping, wardrobe validation and IPC arguments");

const storage = new Map();
const fixture = {
  window: {}, crypto: { randomUUID },
  localStorage: { getItem: key => storage.get(key) ?? null, setItem: (key, value) => storage.set(key, value) },
  navigator: { locks: { request: (_, fn) => Promise.resolve().then(fn) } },
};
const { readFileSync } = await import("node:fs");
runInNewContext(readFileSync("tests/fixtures/desktop.js", "utf8"), fixture);
const { invoke } = fixture.window.__TAURI_INTERNALS__;
await assert.rejects(invoke("misspelled_write"), /Unsupported desktop command: misspelled_write/);
const create = username => invoke("create_offline_account_cmd", { username });
const { id: one } = (await create("First")).accounts[0];
const { accounts } = await create("Second");
const two = accounts[1].id;
assert.equal(accounts[0].active, false);
assert.equal(accounts[1].active, true);
await assert.rejects(create(" first "), /already exists/);
await assert.rejects(create("ab"), /3–16/);
await assert.rejects(invoke("set_active_account", { accountId: "gone" }), /removed/);
assert.equal((await invoke("get_launcher_state")).accounts[1].active, true);

const skin = { accountId: two, kind: "skin", variant: "slim" };
const add = base64Png => invoke("import_and_equip_wardrobe_png", { ...skin, base64Png });
const switching = invoke("set_active_account", { accountId: one });
const red = await add("red");
// A switch waiting for the lock must not overwrite a newer wardrobe write.
assert.equal((await switching).wardrobe.length, 1);
const sha256 = red.wardrobe[0].sha256;
await invoke("rename_wardrobe_skin", { sha256, name: "Skin 5" });
await add("blue");
const repeated = await add("red");
assert.equal(repeated.wardrobe.length, 2);
assert.equal(repeated.wardrobe[0].name, "Skin 6");
assert.equal(repeated.wardrobe[1].name, "Skin 5");
assert.equal(repeated.accounts[1].skin_sha256, sha256);
const equip = args => invoke("equip_existing_wardrobe_item", { ...skin, sha256, ...args });
await assert.rejects(equip({ kind: "cape" }), /removed/);
await assert.rejects(equip({ accountId: "gone" }), /removed/);
const shared = await equip({ accountId: one, variant: "classic" });
assert.equal(shared.accounts[0].skin_variant, "classic");
assert.equal(shared.accounts[1].skin_variant, "slim");
const removed = await invoke("remove_wardrobe_item", { kind: "skin", sha256 });
assert.ok(removed.accounts.every(a => a.skin_sha256 === null));
await assert.rejects(equip({}), /removed/);
const remaining = await invoke("remove_account", { accountId: one });
assert.equal(remaining.accounts.length, 1);
assert.equal(remaining.accounts[0].active, true);
assert.equal((await invoke("remove_account", { accountId: two })).accounts.length, 0);
console.log("PASS account activation, concurrent switch, wardrobe deduplication and shared selections");

// Announcement helpers: the pure rules shared with the backend (delay
// schedule with backoff cap, versioned seen key, expiry, HTTPS-only links).
const { outputFiles: announcementFiles } = await build({
  entryPoints: ["src/lib/announcements.ts"], bundle: true, write: false, format: "iife", globalName: "announcements",
});
const ann = runInNewContext(announcementFiles[0].text + "\nannouncements", { URL });
const noJitter = () => 0;
assert.equal(ann.announcementDelay(0, noJitter), 300_000);
assert.equal(ann.announcementDelay(1, noJitter), 60_000);
assert.equal(ann.announcementDelay(2, noJitter), 120_000);
assert.equal(ann.announcementDelay(3, noJitter), 300_000);
assert.equal(ann.announcementDelay(9, noJitter), 300_000);
assert.equal(ann.announcementDelay(1, () => 0.5), 75_000);
const base = { id: " ann-1 ", title: "Hello", body: "B", level: "info",
  created_at: "2026-12-28T10:00:00Z", updated_at: "2026-12-28T11:00:00Z", expires_at: null, url: null };
assert.equal(ann.announcementKey(base), "ann-1\u001f2026-12-28T11:00:00Z");
assert.equal(ann.announcementKey({ ...base, updated_at: "  " }), "ann-1\u001f2026-12-28T10:00:00Z");
const now = Date.parse("2026-12-28T12:00:00Z");
assert.equal(ann.displayableAnnouncement(base, [], now), base);
assert.equal(ann.displayableAnnouncement(base, [ann.announcementKey(base)], now), null);
assert.equal(ann.displayableAnnouncement({ ...base, expires_at: "2026-12-28T11:59:59Z" }, [], now), null);
assert.equal(ann.displayableAnnouncement({ ...base, expires_at: "not-a-date" }, [], now), null);
assert.equal(ann.displayableAnnouncement({ ...base, expires_at: "2026-12-28T12:00:01Z" }, [], now).id, base.id);
assert.equal(ann.displayableAnnouncement({ ...base, title: " " }, [], now), null);
assert.equal(ann.displayableAnnouncement(null, [], now), null);
assert.equal(ann.announcementUrl({ ...base, url: "https://example.com/news" }), "https://example.com/news");
assert.equal(ann.announcementUrl({ ...base, url: "http://example.com/news" }), null);
assert.equal(ann.announcementUrl({ ...base, url: "https://user:pw@example.com/news" }), null);
assert.equal(ann.announcementUrl({ ...base, url: ":::" }), null);
assert.equal(ann.announcementUrl({ ...base, url: null }), null);
console.log("PASS announcement delay, seen key, expiry and link rules");

// The preview fixture mirrors the native filter: opt-out, seen and expiry
// all resolve to "no announcement", and marking seen persists the key.
storage.set("twilight_launcher_web_state_v1", JSON.stringify({
  profiles: [], accounts: [], wardrobe: [],
  settings: { theme: "dark", seen_announcements: [] },
}));
const notice = { id: "notice-1", title: "Hi", body: "B", level: "info",
  created_at: "2026-12-28T10:00:00Z", updated_at: "2026-12-28T11:00:00Z", expires_at: null, url: null };
storage.set("twilight_test_announcement", JSON.stringify(notice));
assert.equal((await invoke("latest_announcement")).id, notice.id);
const seenSettings = await invoke("mark_announcement_seen", { announcement: notice });
assert.equal(JSON.stringify(seenSettings.seen_announcements), JSON.stringify(["notice-1\u001f2026-12-28T11:00:00Z"]));
assert.equal(await invoke("latest_announcement"), null);
storage.set("twilight_launcher_web_state_v1", JSON.stringify({
  profiles: [], accounts: [], wardrobe: [],
  settings: { theme: "dark", seen_announcements: [], announcements_enabled: false },
}));
assert.equal(await invoke("latest_announcement"), null, "opt-out suppresses in the fixture too");
storage.set("twilight_launcher_web_state_v1", JSON.stringify({
  profiles: [], accounts: [], wardrobe: [],
  settings: { theme: "dark", seen_announcements: [] },
}));
storage.set("twilight_test_announcement", JSON.stringify({ ...notice, id: "notice-2", expires_at: "2020-01-01T00:00:00Z" }));
assert.equal(await invoke("latest_announcement"), null, "expired announcements are not served");
storage.set("twilight_test_announcement", '"network-failure"');
await assert.rejects(invoke("latest_announcement"), err => err.message === "Network unreachable");
console.log("PASS preview announcement fixture filters opt-out, seen, expiry and failures");
