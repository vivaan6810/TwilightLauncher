// Test the production bridge without a browser storage fallback.
import assert from "node:assert/strict";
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

const fixture = { window: {}, localStorage: { getItem: () => null } };
const { readFileSync } = await import("node:fs");
runInNewContext(readFileSync("tests/fixtures/desktop.js", "utf8"), fixture);
await assert.rejects(fixture.window.__TAURI_INTERNALS__.invoke("misspelled_write"),
  /Unsupported desktop command: misspelled_write/);
