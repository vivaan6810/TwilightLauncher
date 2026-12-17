import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import ts from "typescript";

// Use the same TypeScript dependency as the app, including on Node 20 in CI.
const source = readFileSync(new URL("../src/lib/mapTiles.ts", import.meta.url), "utf8");
const js = ts.transpile(source, { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.ESNext });
const { latestOnly, tileKeyAt, plan, worldFromScreen, screenFromWorld, zoomAt, scales, bitmapSide } = await import(
  "data:text/javascript;base64," + Buffer.from(js).toString("base64")
);

assert.equal(tileKeyAt(-513, 512), "-2,1");
assert.equal(tileKeyAt(-1, -512), "-1,-1");
assert.equal(tileKeyAt(511, 0), "0,0");
for (const scale of scales) {
  const camera = { x: -513, z: 512, scale };
  const pointer = { x: 12.5, z: -314.75 };
  const world = worldFromScreen(camera, pointer);
  assert.deepEqual(screenFromWorld(camera, world), pointer);
  for (const next of scales) {
    assert.deepEqual(worldFromScreen(zoomAt(camera, pointer, next), pointer), world);
  }
  const tiles = plan(camera, 3840, 2160);
  const count = tiles.filter((t) => t.visible).length;
  assert.equal(tiles[0].key, "-2,1");
  assert.ok(tiles.slice(0, count).every((t) => t.visible));
  assert.equal(new Set(tiles.map((t) => t.key)).size, tiles.length);
  assert.ok(count * bitmapSide(count) ** 2 * 4 <= 64 * 1024 ** 2);
}

const lookup = latestOnly();
const issued = [];
let release;
const first = lookup(async () => {
  issued.push(1);
  await new Promise(resolve => { release = resolve; });
});
await lookup(async () => { issued.push(2); });
await lookup(async () => { issued.push(3); });
assert.deepEqual(issued, [1]);
release();
await first;
assert.deepEqual(issued, [1, 3]);
