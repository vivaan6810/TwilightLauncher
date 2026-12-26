import assert from "node:assert/strict";
import { runInNewContext } from "node:vm";
import { build } from "esbuild";

const { outputFiles } = await build({
  entryPoints: ["src/lib/bridge.ts"], bundle: true, write: false, format: "iife", globalName: "bridge",
});
const stateKey = "twilight_launcher_web_state_v1";
const vfsKey = "twilight_launcher_web_vfs_v1";
const store = new Map();
const sandbox = {
  crypto, setTimeout, clearTimeout, navigator: {},
  localStorage: {
    getItem: key => store.get(key) ?? null,
    setItem(key, value) {
      if (key === stateKey && JSON.parse(value).settings.background_image) throw new Error("quota");
      store.set(key, value);
    },
    removeItem: key => store.delete(key),
  },
};
const api = runInNewContext(outputFiles[0].text + "\nbridge.LauncherBridge", sandbox);
const { accounts: [{ id }] } = await api.createOfflineAccount("Tester", null);
const original = store.get(stateKey);
for (const action of [
  () => api.importAndEquipWardrobePng("removed", "Test", "png", "skin", "slim"),
  () => api.equipExistingWardrobeItem(id, "abcd", "skin", "classic"),
  () => api.selectOfficialCape("removed", null),
]) {
  await assert.rejects(action);
  assert.equal(store.get(stateKey), original);
}
const { wardrobe: [skin] } = await api.importAndEquipWardrobePng(id, "Test", "png", "skin", "slim");
await assert.rejects(() => api.equipExistingWardrobeItem(id, skin.sha256, "cape", "classic"));
await api.importAndEquipWardrobePng(id, "Cape", "cape", "cape", "classic");
const selected = await api.selectOfficialCape(id, "official");
assert.equal(selected.accounts[0].custom_cape_sha256, null);
assert.equal(selected.accounts[0].skin_variant, "slim");
const second = await api.createOfflineAccount("Second", null);
assert.equal(second.accounts.find(a => a.active).skin_sha256, null);
assert.equal(second.accounts.find(a => a.id === id).skin_sha256, skin.sha256);
const saved = store.get(stateKey);
await assert.rejects(() => api.updateSettings({ ...selected.settings, theme: "oled", background_image: "large" }, selected.settings));
assert.equal(store.get(stateKey), saved);

await api.createDir("one", "config");
await api.writeConfigText("one", "config/a.txt", "keep");
await api.renameOrMove("one", "config/a.txt", "config/a.txt");
await assert.rejects(() => api.renameOrMove("one", "config", "config/sub"));
await api.renameOrMove("one", "config", "renamed");
assert.equal(await api.readConfigText("one", "renamed/a.txt"), "keep");
assert.equal((await api.listDir("one", "config")).length, 0);
for (const key of [vfsKey, stateKey]) {
  store.set(key, "{broken");
  await assert.rejects(() => key === stateKey ? api.getState() : api.readConfigText("one", "options.txt"));
  assert.equal(store.get(key), "{broken");
}

const versions = ["1.0-beta.9007199254740992", "1.0-beta.9007199254740993", "1.0", "1.0-rc.2"];
sandbox.fetch = async () => Response.json(versions.map(version => ({ loader: { version } })));
const quilt = await api.fetchLoaderVersions("quilt", "1.21");
assert.deepEqual(Array.from(quilt, v => v.version), [versions[2], versions[3], versions[1], versions[0]]);
sandbox.fetch = async url => url.includes("promotions")
  ? Response.json({ promos: { "1.21-recommended": "2", "1.21-latest": "3" } })
  : Response.error();
const forge = await api.fetchLoaderVersions("forge", "1.21");
assert.deepEqual(Array.from(forge, v => [v.version, v.stable]), [["2", true], ["3", false]]);
console.log("PASS preview wardrobe, storage, file moves and loader versions");
