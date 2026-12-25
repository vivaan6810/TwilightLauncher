import React, { useEffect, useRef, useState } from "react";
import {
  AmbientLight, BoxGeometry, BufferAttribute, CanvasTexture, Color, DirectionalLight,
  DoubleSide, EdgesGeometry, FrontSide, Group, LineBasicMaterial, LineSegments,
  Mesh, MeshBasicMaterial, MeshLambertMaterial, NearestFilter, PerspectiveCamera,
  Raycaster, RepeatWrapping, SRGBColorSpace, Scene, Texture, TextureLoader,
  Vector2, WebGLRenderer,
} from "three";

/**
 * A cape and its elytra on their own, with no player underneath.
 *
 * Both live on the same 64×32 sheet, so the editor paints one texture and this
 * viewer shows whichever half is being worked on: the cape's 10×16×1 box, or the
 * elytra's 10×20×2 wing (drawn twice, the second time mirrored, exactly as the
 * game does it). The UVs here are the game's own box unwrap, which also means a
 * raycast hit reports the texture pixel under the pointer for free.
 */

type Rect = [x: number, y: number, w: number, h: number];
type Face = "px" | "nx" | "py" | "ny" | "pz" | "nz";

/**
 * Vanilla box unwrap: for a box of size (w, h, d) at texOffs (u, v) the faces are
 * laid out west/north/east/south across, with up and down on the row above.
 * The cape's own box is texOffs (0,0) size 10×16×1, the elytra wing texOffs
 * (22,0) size 10×20×2.
 */
function boxRects(u: number, v: number, w: number, h: number, d: number): Record<Face, Rect> {
  return {
    nx: [u, v + d, d, h],
    nz: [u + d, v + d, w, h],
    px: [u + d + w, v + d, d, h],
    pz: [u + d + w + d, v + d, w, h],
    py: [u + d, v, w, d],
    ny: [u + d + w, v, w, d],
  };
}

const FACE_ORDER: Face[] = ["px", "nx", "py", "ny", "pz", "nz"];

/** BoxGeometry lays its faces out in that order, four vertices each. */
function applyBoxUv(geometry: BoxGeometry, rects: Record<Face, Rect>, size: { w: number; h: number }) {
  const position = geometry.getAttribute("position") as BufferAttribute;
  const uv = geometry.getAttribute("uv") as BufferAttribute;
  FACE_ORDER.forEach((face, index) => {
    const [x0, y0, w, h] = rects[face];
    const corners = [0, 1, 2, 3].map((offset) => index * 4 + offset);
    const axes: [number, number][] = face === "px" || face === "nx"
      ? [[2, 1], [2, 1], [2, 1], [2, 1]]
      : face === "py" || face === "ny"
        ? [[0, 2], [0, 2], [0, 2], [0, 2]]
        : [[0, 1], [0, 1], [0, 1], [0, 1]];
    const along = corners.map((corner) => ({
      u: position.getComponent(corner, axes[0][0]),
      v: position.getComponent(corner, axes[0][1]),
    }));
    const us = along.map((entry) => entry.u);
    const vs = along.map((entry) => entry.v);
    const minU = Math.min(...us), maxU = Math.max(...us);
    const minV = Math.min(...vs), maxV = Math.max(...vs);
    corners.forEach((corner, i) => {
      const su = maxU === minU ? 0 : (us[i] - minU) / (maxU - minU);
      const sv = maxV === minV ? 0 : (maxV - vs[i]) / (maxV - minV);
      // three.js counts v up from the bottom; the sheet counts rows down from the top.
      uv.setXY(corner, (x0 + su * w) / size.w, 1 - (y0 + sv * h) / size.h);
    });
  });
  uv.needsUpdate = true;
}

/**
 * A cape starts out empty, and an empty texture has nothing to draw: alphaTest
 * throws away every pixel of it, so the workspace looked like a blank screen with
 * nowhere to paint. Two help the eye: this grid, drawn on a copy of the same
 * geometry just behind the cape, so transparent pixels show checkerboard the way
 * an image editor does, and an outline of the shape on top of that.
 */
function checkerTexture(): Texture {
  const canvas = document.createElement("canvas");
  canvas.width = 2;
  canvas.height = 2;
  const ctx = canvas.getContext("2d");
  if (ctx) {
    ctx.fillStyle = "#23262c";
    ctx.fillRect(0, 0, 2, 2);
    ctx.fillStyle = "#2d3138";
    ctx.fillRect(0, 0, 1, 1);
    ctx.fillRect(1, 1, 1, 1);
  }
  const texture = new CanvasTexture(canvas);
  texture.magFilter = NearestFilter;
  texture.minFilter = NearestFilter;
  texture.wrapS = RepeatWrapping;
  texture.wrapT = RepeatWrapping;
  texture.generateMipmaps = false;
  return texture;
}

/** The sheet a cape or wing is cut from, so the backing grid lines up with texels. */
function backPiece(geometry: BoxGeometry, size: { w: number; h: number }, wing = false) {
  const grid = checkerTexture();
  if (wing) grid.colorSpace = SRGBColorSpace;
  grid.repeat.set(size.w / 2, size.h / 2);
  const backing = new Mesh(
    geometry.clone(),
    // Translucent: the grid has to show the shape of an empty sheet without
    // drowning the artwork painted on the faces in front of it.
    new MeshBasicMaterial({ map: grid, side: wing ? FrontSide : DoubleSide, depthWrite: false, transparent: true, opacity: 0.55 }),
  );
  backing.name = "backing";
  // A hair inside the cape, so the artwork always wins where the two overlap.
  backing.scale.setScalar(0.997);
  backing.renderOrder = -1;
  const outline = new LineSegments(
    new EdgesGeometry(geometry),
    new LineBasicMaterial({ color: 0x8a93a3, transparent: true, opacity: wing ? 0.25 : 0.7 }),
  );
  const group = new Group();
  group.add(backing, outline);
  return group;
}

/**
 * In the game an elytra worn with a cape shows the cape's own design on the wings,
 * so an elytra sheet whose wing faces are still empty looks blank here while the
 * player expects their cape. This stamps the cape's 10×16 artwork onto the two wing
 * faces of a *copy* of the sheet, for display only: the geometry keeps the wing
 * UVs, so painting still writes wing pixels, and the moment any exist they win.
 */
function capeOnWings(image: HTMLImageElement | HTMLCanvasElement, w: number, h: number) {
  const scale = w / 64;
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) return null;
  ctx.imageSmoothingEnabled = false;
  ctx.drawImage(image, 0, 0, w, h);
  const isEmpty = (rect: Rect) => {
    const data = ctx.getImageData(rect[0] * scale, rect[1] * scale, rect[2] * scale, rect[3] * scale).data;
    for (let index = 3; index < data.length; index += 4) if (data[index] > 8) return false;
    return true;
  };
  // Both wing faces are checked: the wings share one design, so one painted half
  // is enough to mean "these are the player's own wings".
  if (!isEmpty([24, 2, 10, 20]) || !isEmpty([36, 2, 10, 20])) return null;
  const cape = ctx.getImageData(1 * scale, 1 * scale, 10 * scale, 16 * scale);
  if (!cape.data.some((value, index) => index % 4 === 3 && value > 8)) return null;
  const face = document.createElement("canvas");
  face.width = 10 * scale;
  face.height = 16 * scale;
  face.getContext("2d")?.putImageData(cape, 0, 0);
  for (const x of [24, 36]) {
    ctx.drawImage(face, 0, 0, face.width, face.height, x * scale, 2 * scale, 10 * scale, 20 * scale);
  }
  return canvas;
}

/** Frees a stage's geometry, materials and the texture each material maps. */
const disposeObject = (root: Group | null) => {
  root?.traverse((child) => {
    const mesh = child as Mesh;
    mesh.geometry?.dispose();
    const material = mesh.material as MeshLambertMaterial | MeshLambertMaterial[] | undefined;
    const list = Array.isArray(material) ? material : material ? [material] : [];
    list.forEach((entry) => {
      (entry as MeshLambertMaterial).map?.dispose();
      entry.dispose();
    });
  });
};

export interface CapeViewerProps {
  textureUrl: string | null;
  mode: "cape" | "elytra";
  pose?: "folded" | "gliding";
  textureSize?: { w: number; h: number };
  onPixel?: (
    x: number,
    y: number,
    phase: "down" | "move" | "up",
    surface?: string,
    shift?: boolean,
  ) => void;
  /** A short caption under the model, e.g. why the wings look blank. */
  hint?: string;
}

const CAPE_RECTS = boxRects(0, 0, 10, 16, 1);
const WING_RECTS = boxRects(22, 0, 10, 20, 2);

/**
 * The rects above are written for a 64×32 sheet. An HD cape (128×64, 256×128,
 * 512×256) keeps the same 2:1 layout, so its rects scale by the same factor —
 * without this the wings sampled the top-left quarter of the sheet and drew
 * whatever happened to sit there instead of the elytra artwork.
 */
function scaleRects(rects: Record<Face, Rect>, scale: number): Record<Face, Rect> {
  if (scale === 1) return rects;
  const out = {} as Record<Face, Rect>;
  for (const face of FACE_ORDER) {
    const [x, y, w, h] = rects[face];
    out[face] = [x * scale, y * scale, w * scale, h * scale];
  }
  return out;
}
/** Rest pose and the gliding pose, straight from the game's own elytra model. */
const POSE = { folded: 15, gliding: 20 } as const;

export const CapeViewer3D: React.FC<CapeViewerProps> = ({
  textureUrl, mode, pose = "folded", textureSize, onPixel, hint,
}) => {
  const hostRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const rendererRef = useRef<WebGLRenderer | null>(null);
  const cameraRef = useRef<PerspectiveCamera | null>(null);
  const sceneRef = useRef<Scene | null>(null);
  const stageRef = useRef<Group | null>(null);
  const materialRef = useRef<MeshLambertMaterial | null>(null);
  const yawRef = useRef(0.42);
  const pitchRef = useRef(-0.12);
  const zoomRef = useRef(2.35);
  const dragRef = useRef<{ x: number; y: number; turning: boolean } | null>(null);
  const lastPixel = useRef<{ x: number; y: number; surface: string } | null>(null);
  const frameRef = useRef(0);
  const [unavailable, setUnavailable] = useState(false);

  // --- renderer, camera, lights: built once --------------------------------
  useEffect(() => {
    const host = hostRef.current;
    const canvas = canvasRef.current;
    if (!host || !canvas) return;
    let renderer: WebGLRenderer;
    try {
      renderer = new WebGLRenderer({ canvas, antialias: true, alpha: true });
    } catch {
      setUnavailable(true);
      return;
    }
    renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    rendererRef.current = renderer;

    // The point of this view is the artwork, so the light is almost flat: enough
    // shading to show the fold of a wing, not enough to shift a colour.
    const scene = new Scene();
    scene.add(new AmbientLight(0xffffff, 1.55));
    const key = new DirectionalLight(0xffffff, 0.55);
    key.position.set(1.5, 2, 3);
    scene.add(key);
    const rim = new DirectionalLight(new Color(0xcfd8ea), 0.25);
    rim.position.set(-2, -1, -1.5);
    scene.add(rim);
    sceneRef.current = scene;

    const camera = new PerspectiveCamera(36, 1, 0.01, 100);
    cameraRef.current = camera;

    const resize = () => {
      const { clientWidth, clientHeight } = host;
      if (!clientWidth || !clientHeight) return;
      renderer.setSize(clientWidth, clientHeight, false);
      camera.aspect = clientWidth / clientHeight;
      camera.updateProjectionMatrix();
      draw();
    };
    const observer = new ResizeObserver(resize);
    observer.observe(host);
    resize();
    return () => {
      observer.disconnect();
      if (frameRef.current) cancelAnimationFrame(frameRef.current);
      // Unmounting is the biggest leak of all: nothing else will ever reach this
      // stage again, and the renderer does not free what it was drawing.
      if (stageRef.current) {
        disposeObject(stageRef.current);
        stageRef.current = null;
      }
      renderer.dispose();
      rendererRef.current = null;
    };
    // The viewer is rebuilt only when it is remounted.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const draw = () => {
    const renderer = rendererRef.current;
    const scene = sceneRef.current;
    const camera = cameraRef.current;
    if (!renderer || !scene || !camera) return;
    const stage = stageRef.current;
    if (stage) {
      stage.rotation.y = yawRef.current;
      stage.rotation.x = pitchRef.current;
    }
    // Allow for the spread tips in narrow previews while preserving wheel zoom.
    const fit = stage?.name === "elytra" ? Math.max(1.12, 1.55 / camera.aspect) : 1;
    camera.position.set(0, 0.1, zoomRef.current * fit);
    camera.lookAt(0, 0, 0);
    renderer.render(scene, camera);
  };

  // --- geometry: one cape, or two mirrored wings ---------------------------
  useEffect(() => {
    const scene = sceneRef.current;
    if (!scene) return;
    if (stageRef.current) {
      scene.remove(stageRef.current);
      disposeObject(stageRef.current);
      stageRef.current = null;
    }
    const material = new MeshLambertMaterial({
      transparent: true,
      alphaTest: 0.02,
      // The cape is one sheet, and its lining is the far face, so both sides draw.
      // A wing is a solid box: drawing its inside as well made the two wings (and
      // their own back faces) overlap into a pile of transparent planks.
      side: mode === "cape" ? DoubleSide : FrontSide,
    });
    materialRef.current = material;
    const stage = new Group();
    const sheet = textureSize ?? { w: 64, h: 32 };

    if (mode === "cape") {
      const geometry = new BoxGeometry(10 / 16, 16 / 16, 1 / 16);
      applyBoxUv(geometry, scaleRects(CAPE_RECTS, sheet.w / 64), sheet);
      const mesh = new Mesh(geometry, material);
      mesh.name = "cape";
      mesh.position.y = 0;
      stage.add(backPiece(geometry, sheet), mesh);
    } else {
      stage.name = "elytra";
      const angle = (POSE[pose] * Math.PI) / 180;
      // The artwork, its checkerboard and its outline all live in one group, so a
      // wing that is offset from the shoulder and mirrored keeps its guides on top
      // of itself. The outer group is the shoulder joint.
      const wing = (mirror: boolean) => {
        const geometry = new BoxGeometry(10 / 16, 20 / 16, 2 / 16);
        applyBoxUv(geometry, scaleRects(WING_RECTS, sheet.w / 64), sheet);
        const mesh = new Mesh(geometry, material);
        mesh.name = "elytra";
        // Vanilla hangs the wing off the shoulder: the box spans -10/16 to 0 in x
        // and -20/16 to 0 in y, so the group's origin is the shoulder joint and a
        // rotation opens the wing the way the game does.
        const piece = new Group();
        piece.add(backPiece(geometry, sheet, true), mesh);
        // Offset the entire box, including its guides. A group's own scale
        // does not mirror its translation, so reflect the centre explicitly.
        piece.position.set((mirror ? 10 : -10) / 32, -10 / 16, 0);
        if (mirror) piece.scale.x = -1;
        const pivot = new Group();
        pivot.add(piece);
        // The shoulder joint is the cape's top edge, so switching Cape → Elytra
        // keeps the model where it was instead of dropping it half a unit: the
        // cape box is centred on the origin (top edge +8/16), and the wing hangs
        // its full 20/16 from the same line.
        pivot.position.y = 8 / 16;
        return pivot;
      };
      const left = wing(false);
      // In Y-up space a negative turn opens the left tip away from the seam.
      left.rotation.z = -angle;
      const right = wing(true);
      right.rotation.z = angle;
      stage.add(left, right);
    }

    scene.add(stage);
    stageRef.current = stage;
    draw();
  }, [mode, pose, textureSize?.w, textureSize?.h]);

  // --- texture ------------------------------------------------------------
  useEffect(() => {
    const material = materialRef.current;
    if (!material) return;
    if (!textureUrl) {
      material.map = null;
      material.color.set(0x9aa0a6);
      material.needsUpdate = true;
      draw();
      return;
    }
    let cancelled = false;
    new TextureLoader().load(textureUrl, (texture) => {
      if (cancelled) {
        texture.dispose();
        return;
      }
      texture.magFilter = NearestFilter;
      texture.minFilter = NearestFilter;
      texture.generateMipmaps = false;
      // Without this the sheet is read as linear and written back out as sRGB, so
      // every colour is lifted and flattened — a red cape came out pale pink.
      texture.colorSpace = SRGBColorSpace;
      // An elytra with no wing artwork of its own wears the cape, as it does in
      // the game. Painting is unaffected: this is a display copy of the sheet.
      const sheet = textureSize ?? { w: 64, h: 32 };
      const image = texture.image as HTMLImageElement | HTMLCanvasElement | undefined;
      const dressed = mode === "elytra" && image && image.width && image.height
        ? capeOnWings(image, sheet.w, sheet.h)
        : null;
      const map = dressed
        ? (() => {
            const copy = new CanvasTexture(dressed);
            copy.magFilter = NearestFilter;
            copy.minFilter = NearestFilter;
            copy.generateMipmaps = false;
            copy.colorSpace = SRGBColorSpace;
            return copy;
          })()
        : texture;
      if (dressed) texture.dispose();
      const previous = material.map;
      material.map = map;
      material.color.set(0xffffff);
      material.needsUpdate = true;
      previous?.dispose();
      draw();
    });
    return () => { cancelled = true; };
  }, [textureUrl, mode, pose, textureSize?.w, textureSize?.h]);

  // --- pointer: left paints, right (or drag) turns -------------------------
  const unpick = (event: React.PointerEvent<HTMLCanvasElement>) => {
    const camera = cameraRef.current;
    const stage = stageRef.current;
    const canvas = canvasRef.current;
    if (!camera || !stage || !canvas || !textureSize) return null;
    const rect = canvas.getBoundingClientRect();
    if (!rect.width || !rect.height) return null;
    const point = new Vector2(
      ((event.clientX - rect.left) / rect.width) * 2 - 1,
      -((event.clientY - rect.top) / rect.height) * 2 + 1,
    );
    const raycaster = new Raycaster();
    raycaster.setFromCamera(point, camera);
    for (const hit of raycaster.intersectObject(stage, true)) {
      if (!hit.uv) continue;
      // The checkerboard backing and the outline are guides: a click has to land
      // on the artwork itself.
      if (!(hit.object instanceof Mesh) || hit.object.name === "backing") continue;
      const x = Math.min(textureSize.w - 1, Math.max(0, Math.floor(hit.uv.x * textureSize.w)));
      const y = Math.min(textureSize.h - 1, Math.max(0, Math.floor((1 - hit.uv.y) * textureSize.h)));
      const normal = hit.face?.normal;
      const facing = normal
        ? `${Math.round(normal.x)},${Math.round(normal.y)},${Math.round(normal.z)}`
        : "none";
      return { x, y, surface: `${hit.object.name || "piece"}:${facing}` };
    }
    return null;
  };

  const onPointerDown = (event: React.PointerEvent<HTMLCanvasElement>) => {
    if (event.button !== 0 || !onPixel) {
      dragRef.current = { x: event.clientX, y: event.clientY, turning: true };
      event.currentTarget.setPointerCapture(event.pointerId);
      return;
    }
    const hit = unpick(event);
    if (!hit) {
      dragRef.current = { x: event.clientX, y: event.clientY, turning: true };
      event.currentTarget.setPointerCapture(event.pointerId);
      return;
    }
    event.currentTarget.setPointerCapture(event.pointerId);
    lastPixel.current = hit;
    onPixel(hit.x, hit.y, "down", hit.surface, event.shiftKey);
  };

  const onPointerMove = (event: React.PointerEvent<HTMLCanvasElement>) => {
    const drag = dragRef.current;
    if (drag) {
      const dx = event.clientX - drag.x;
      const dy = event.clientY - drag.y;
      yawRef.current += dx * 0.01;
      pitchRef.current = Math.max(-1.1, Math.min(1.1, pitchRef.current + dy * 0.01));
      dragRef.current = { ...drag, x: event.clientX, y: event.clientY };
      draw();
      return;
    }
    if (!onPixel || !lastPixel.current) return;
    if (frameRef.current) return;
    frameRef.current = requestAnimationFrame(() => { frameRef.current = 0; });
    const hit = unpick(event);
    if (!hit) return;
    lastPixel.current = hit;
    onPixel(hit.x, hit.y, "move", hit.surface, event.shiftKey);
  };

  const endStroke = (event: React.PointerEvent<HTMLCanvasElement>) => {
    if (dragRef.current) {
      dragRef.current = null;
      return;
    }
    if (!onPixel || !lastPixel.current) return;
    lastPixel.current = null;
    onPixel(0, 0, "up");
    void event;
  };

  if (unavailable) {
    return (
      <div className="grid h-full place-content-center justify-items-center gap-2 text-xs text-muted">
        <p>This preview needs WebGL.</p>
        <p className="text-[11px]">The texture still works: switch to Texture and paint there.</p>
      </div>
    );
  }

  return (
    <div ref={hostRef} className="relative h-full w-full">
      <canvas
        ref={canvasRef}
        className="block h-full w-full touch-none outline-none"
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={endStroke}
        onPointerCancel={endStroke}
        onWheel={(event) => {
          event.preventDefault();
          zoomRef.current = Math.max(1.4, Math.min(4.4, zoomRef.current + event.deltaY * 0.0012));
          draw();
        }}
        onContextMenu={(event) => event.preventDefault()}
      />
      {hint && (
        <p className="pointer-events-none absolute inset-x-0 bottom-0 text-center text-[11px] text-muted">{hint}</p>
      )}
    </div>
  );
};
