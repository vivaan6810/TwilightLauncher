// Run with node tests/editor_geometry.mjs. No browser or account required.
import assert from "node:assert/strict";
import { build } from "esbuild";

const { outputFiles } = await build({
  entryPoints: ["src/lib/skinParts.ts"], write: false, bundle: true, format: "esm"
});
const parts = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].contents).toString("base64"));

// Assign every pixel a distinct value. This exposes crossed seams even when
// the two sides of a real skin happen to be painted the same colour.
let cases = 0;
function check(width, height, faces) {
  const original = Uint32Array.from({length: width * height}, (_, i) => i + 1);
  const pixels = original.slice();
  const ctx = {
    getImageData(x, y, w, h) {
      const data = new Uint32Array(w*h);
      for (let row=0; row<h; row++) {
        const offset = (row+y)*width+x;
        data.set(pixels.subarray(offset,offset+w),row*w);
      }
      return { data: new Uint8ClampedArray(data.buffer), width:w, height:h };
    },
    putImageData(image,x,y) {
      const data = new Uint32Array(image.data.buffer);
      for (let row=0; row<image.height; row++) {
        pixels.set(data.subarray(row*image.width,(row+1)*image.width),(row+y)*width+x);
      }
    }
  };
  parts.reflectFaces(ctx,faces);
  const covered = new Set();
  for (const [face,rect] of Object.entries(faces)) {
    const src = faces[({px:"nx",nx:"px"})[face] ?? face];
    assert(rect.x>=0 && rect.x+rect.w<=width && rect.y>=0 && rect.y+rect.h<=height);
    for (let y=0; y<rect.h; y++) for (let x=0; x<rect.w; x++) {
      const index=(rect.y+y)*width+rect.x+x;
      assert(!covered.has(index), "faces overlap");
      covered.add(index);
      assert.equal(pixels[index],original[(src.y+y)*width+src.x+src.w-x-1]);
    }
  }
  for (let i=0; i<pixels.length; i++) if (!covered.has(i)) assert.equal(pixels[i],original[i]);
  parts.reflectFaces(ctx,faces);
  assert.deepEqual(pixels,original);
  cases++;
}
for (const width of [64,128,256]) {
  for (const model of ["slim","classic"]) for (const layer of ["base","overlay"]) {
    for (const part of parts.PART_ORDER) check(width,width,parts.faceRects(part,layer,width,model));
  }
}
for (const width of [64,128,256,512]) {
  for (const wing of [true,false]) check(width,width/2,parts.capeFaces(wing,width));
}
console.log("PASS",cases,"mirror layouts");

const palette = Array.from({length:256}, (_,i) => parts.rgbToHex(i, 255-i, i));
assert.deepEqual(parts.parsePaletteFile(parts.paletteToHexFile(palette)), palette);
assert.deepEqual(parts.parsePaletteFile(parts.paletteToGplFile("All colours", palette)), palette);
assert.deepEqual(parts.parsePaletteFile("GIMP Palette\n1 2 3 abcdef\n300 0 0\ncorrupt-deadbeef"), ["#010203"]);
assert.deepEqual(parts.parsePaletteFile("FF123456\n; ignored\n#112233"), ["#123456", "#112233"]);
console.log("PASS 4 palette checks");

// Run the move and paste code against a tiny in-memory canvas. Exhaustively
// cover all offsets in this range, including overlaps and clipped edges.
const selectionBuild = await build({
  entryPoints: ["src/lib/pixelSelection.ts"], write: false, bundle: true, format: "esm"
});
const {liftPixels, placePixels} = await import("data:text/javascript;base64," +
  Buffer.from(selectionBuild.outputFiles[0].contents).toString("base64"));
const width = 9, height = 7;
const points = [[2,1],[3,1],[5,2],[3,4]];
const source = Uint8ClampedArray.from({length:width*height*4}, (_,i) => i+1);
const selection = new Uint8Array(width*height);
for (const [x,y] of points) selection[y*width+x] = 1;
selection[2*width+2] = 1;
source[(2*width+2)*4+3] = 0;
let transfers = 0;
for (const moving of [true,false]) for (const locked of [true,false]) {
  for (let dx=-4; dx<=5; dx++) for (let dy=-3; dy<=4; dy++) {
    let actual = source.slice();
    const ctx = {
      canvas:{width,height},
      getImageData:()=>({width,height,data:actual.slice()}),
      putImageData:image=>{actual=image.data;}
    };
    const allowed = i=>!locked || i!==3*width+4;
    const patch = liftPixels(ctx,selection,allowed);
    const valid = points.every(([x,y])=>x+dx>=0 && x+dx<width && y+dy>=0 && y+dy<height &&
      allowed((y+dy)*width+x+dx));
    const mask = placePixels(ctx,patch,dx,dy,allowed,moving);
    assert.equal(!!mask,valid);
    const expected = source.slice();
    if (valid) {
      if (moving) for (const [x,y] of points) {
        const offset=(y*width+x)*4;
        expected.fill(0,offset,offset+4);
      }
      for (const [x,y] of points) {
        const offset=(y*width+x)*4;
        const index=(y+dy)*width+x+dx;
        expected.set(source.subarray(offset,offset+4),index*4);
        assert.equal(mask[index],1);
      }
      assert.equal(mask.reduce((sum,v)=>sum+v,0),points.length);
    }
    assert.deepEqual(actual,expected);
    transfers++;
  }
}
console.log("PASS", transfers, "move and paste cases");
