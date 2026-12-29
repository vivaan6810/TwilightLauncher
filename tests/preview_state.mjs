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
    calls.push([cmd, JSON.parse(JSON.stringify(args))]);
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
assert.deepEqual(calls, [
  ["rename_wardrobe_skin", { sha256: "hash", name: "Test" }],
  ["select_official_cape_cmd", { accountId: "next", capeId: null }],
  ["explorer_rename_or_move", { profileId: "one", fromRel: "config", toRel: "renamed" }],
  ["fetch_loader_versions", { loader: "forge", mcVersion: "1.21" }],
  ["update_launcher_settings", { settings: {theme:"light"}, previous: {theme:"oled"} }],
]);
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
