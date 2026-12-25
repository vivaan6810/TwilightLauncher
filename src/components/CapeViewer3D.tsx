import React, { useEffect, useRef, useState } from "react";
import {
  AmbientLight, BoxGeometry, BufferAttribute, Color, DirectionalLight, Group,
  Mesh, MeshLambertMaterial, NearestFilter, PerspectiveCamera, Raycaster, Scene,
  TextureLoader, Vector2, WebGLRenderer,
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

/** Frees a stage's geometry, materials and the texture each material maps. */
const disposeObject = (root: Group | null) => {
  root?.traverse((child) => {
    const mesh = child as Mesh;
    mesh.geometry?.dispose();
    const material = mesh.material as MeshLambertMaterial | MeshLambertMaterial[] | undefined;
    const list = Array.isArray(material) ? material : material ? [material] : [];
    list.forEach((entry) => {
      entry.map?.dispose();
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

    const scene = new Scene();
    scene.add(new AmbientLight(0xffffff, 2.1));
    const key = new DirectionalLight(0xffffff, 1.5);
    key.position.set(2.5, 3, 4);
    scene.add(key);
    const rim = new DirectionalLight(new Color(0x8fb4ff), 0.75);
    rim.position.set(-3, -1, -2.5);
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
    camera.position.set(0, 0.1, zoomRef.current);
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
      side: 2, // DoubleSide: the lining is a back face and must still draw.
    });
    materialRef.current = material;
    const stage = new Group();

    if (mode === "cape") {
      const geometry = new BoxGeometry(10 / 16, 16 / 16, 1 / 16);
      applyBoxUv(geometry, CAPE_RECTS, { w: 64, h: 32 });
      const mesh = new Mesh(geometry, material);
      mesh.name = "cape";
      mesh.position.y = 0;
      stage.add(mesh);
    } else {
      const angle = (POSE[pose] * Math.PI) / 180;
      const wing = () => {
        const geometry = new BoxGeometry(10 / 16, 20 / 16, 2 / 16);
        applyBoxUv(geometry, WING_RECTS, { w: 64, h: 32 });
        const mesh = new Mesh(geometry, material);
        mesh.name = "elytra";
        // Vanilla puts the wing's inner edge at the shoulder: the box hangs from
        // x=0 down to -10/16, so the origin is the shoulder, not the middle.
        mesh.position.x = -10 / 32;
        return mesh;
      };
      const left = new Group();
      left.add(wing());
      left.rotation.z = angle;
      const right = new Group();
      const mirrored = wing();
      mirrored.scale.x = -1;
      right.add(mirrored);
      right.rotation.z = -angle;
      stage.add(left, right);
      stage.position.y = -0.1;
    }

    scene.add(stage);
    stageRef.current = stage;
    draw();
  }, [mode, pose]);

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
      const previous = material.map;
      material.map = texture;
      material.color.set(0xffffff);
      material.needsUpdate = true;
      previous?.dispose();
      draw();
    });
    return () => { cancelled = true; };
  }, [textureUrl, mode, pose]);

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
