import React, { useEffect, useRef, useState } from "react";
import { useReducedMotion } from "framer-motion";
import { IdleAnimation, SkinViewer } from "skinview3d";
// The viewer already depends on three, so this is the same copy it uses.
import { Raycaster, Vector2, type Object3D } from "three";
import { getDefaultSteveSkinDataUrl } from "../lib/defaultSteve";
import type { SkinVariant } from "../types/launcher";
import { SkinHead } from "./SkinHead";

interface Props {
  skinUrl: string | null;
  capeUrl: string | null;
  variant: SkinVariant;
  waveRequest: number;
  allowSteveFallback?: boolean;
  /** Fits a sidebar or a corner card: keeps the model legible at ~200px. */
  compact?: boolean;
  /**
   * `paint` stops the orbit so a drag reaches the texture, `rotate` leaves the
   * orbit alone, `view` (the default) is a passive preview.
   */
  mode?: "view" | "paint" | "rotate";
  /** Texture the model is mapped onto, so a hit can be turned into a pixel. */
  textureSize?: { w: number; h: number };
  /** Texture pixel under the pointer, with the phase of the gesture. */
  /**
   * A hit on the model, as a texture pixel plus the face it landed on. The face
   * matters: two separate faces can sit next to each other in the texture, and a
   * stroke that jumped between them would paint pixels nobody pointed at.
   */
  onPixel?: (
    x: number,
    y: number,
    phase: "down" | "move" | "up",
    surface?: string,
    /** Shift is the tool's alternate action, exactly as it is in the flat view. */
    shift?: boolean,
  ) => void;
  /** Hides the second layer, so the base under a hat can be painted. */
  hideOuterLayer?: boolean;
  /** Body parts the diagram has switched off; they stop rendering entirely. */
  hiddenParts?: string[];
  /** Only accept hits on the body or on the cape, so a cape edit cannot paint skin pixels. */
  hitFilter?: "skin" | "cape";
  onDecodeError?: (msg: string) => void;
}

async function predecodeImage(src: string): Promise<HTMLImageElement> {
  const img = new Image();
  img.crossOrigin = "anonymous";
  img.src = src;
  await img.decode();
  return img;
}

export const SkinViewer3D: React.FC<Props> = ({
  skinUrl,
  capeUrl,
  variant,
  waveRequest,
  allowSteveFallback = true,
  compact = false,
  mode = "view",
  textureSize,
  onPixel,
  hideOuterLayer = false,
  hiddenParts,
  hitFilter,
  onDecodeError,
}) => {
  const [unavailable, setUnavailable] = useState(false);
  const reducedMotion = useReducedMotion();
  const containerRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const viewerRef = useRef<SkinViewer | null>(null);
  const mountedRef = useRef(false);
  const skinGenRef = useRef(0);
  const capeGenRef = useRef(0);
  const lastWave = useRef(0);
  const raycaster = useRef(new Raycaster());
  const frame = useRef(0);
  const onDecodeErrorRef = useRef(onDecodeError);

  useEffect(() => {
    onDecodeErrorRef.current = onDecodeError;
  }, [onDecodeError]);

  useEffect(() => {
    const container = containerRef.current;
    const canvas = canvasRef.current;
    if (!container || !canvas) return;

    const initW = Math.max(compact ? 160 : 240, container.clientWidth || 420);
    const initH = Math.max(compact ? 150 : 300, container.clientHeight || 520);

    let viewer: SkinViewer;
    try {
      viewer = new SkinViewer({ canvas, width: initW, height: initH });
    } catch {
      setUnavailable(true);
      return;
    }
    mountedRef.current = true;
    viewer.fov = 50;
    viewer.zoom = compact ? 1.05 : 0.86;
    viewer.controls.enableRotate = true;
    viewer.controls.enableZoom = true;
    viewer.controls.enablePan = false;


    viewerRef.current = viewer;

    const observer = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (!entry || !viewerRef.current) return;
      const w = Math.max(compact ? 140 : 180, Math.floor(entry.contentRect.width));
      const h = Math.max(compact ? 130 : 220, Math.floor(entry.contentRect.height));
      viewerRef.current.setSize(w, h);
    });
    observer.observe(container);

    return () => {
      mountedRef.current = false;
      skinGenRef.current += 1;
      capeGenRef.current += 1;
      observer.disconnect();
      viewer.dispose();
      viewerRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [compact]);

  useEffect(() => {
    if (viewerRef.current) {
      viewerRef.current.animation = reducedMotion ? null : new IdleAnimation();
      viewerRef.current.playerObject.rotation.y = 0.45;
    }
  }, [reducedMotion]);

  // Orbiting and painting both start with a drag on the canvas, so exactly one
  // of them is live at a time.
  useEffect(() => {
    const viewer = viewerRef.current;
    if (!viewer) return;
    // Zoom stays live while painting; only orbiting would fight the brush.
    viewer.controls.enabled = true;
    viewer.controls.enableRotate = mode !== "paint";
    if (canvasRef.current) {
      canvasRef.current.style.cursor = mode === "paint" ? "crosshair" : mode === "rotate" ? "grab" : "";
    }
  }, [mode]);

  // Outer-layer meshes are named "outer" by the model; hiding them lets the
  // pointer reach the base skin underneath, which is what the layer switch means.
  useEffect(() => {
    const viewer = viewerRef.current;
    if (!viewer) return;
    viewer.playerObject.traverse((object) => {
      if (object.name === "outer") object.visible = !hideOuterLayer;
    });
  }, [hideOuterLayer, skinUrl, capeUrl]);

  // The diagram's switches hide whole limbs, so they are keyed by part name:
  // skinview3d gives each group the same name the editor uses (head, leftArm…).
  useEffect(() => {
    const viewer = viewerRef.current;
    if (!viewer) return;
    const hidden = new Set(hiddenParts ?? []);
    viewer.playerObject.traverse((object) => {
      if (object.name === "head" || object.name === "body"
        || object.name === "rightArm" || object.name === "leftArm"
        || object.name === "rightLeg" || object.name === "leftLeg") {
        object.visible = !hidden.has(object.name);
      }
    });
  }, [hiddenParts, hideOuterLayer, skinUrl, capeUrl, variant]);

  useEffect(() => {
    if (!viewerRef.current) return;
    const gen = ++skinGenRef.current;
    const fallbackSteve = getDefaultSteveSkinDataUrl();
    const resolvedSkin = skinUrl || fallbackSteve;
    const resolvedModel = variant === "slim" ? "slim" : "default";

    void predecodeImage(resolvedSkin)
      .then((img) => {
        if (!mountedRef.current || skinGenRef.current !== gen || !viewerRef.current) {
          return;
        }
        const viewer = viewerRef.current;
        viewer.playerObject.skin.visible = true;
        viewer.loadSkin(img, { model: resolvedModel });
        if (!waveRequest || lastWave.current === waveRequest) return;
        lastWave.current = waveRequest;
        if (!viewer.animation) return;
        const idle = new IdleAnimation();
        viewer.animation = idle;
        viewer.playerObject.rotation.y = 0.45;
        idle.addAnimation((player, t, id) => {
          const ramp = Math.min(1, t / 0.28, Math.max(0, (1.55 - t) / 0.38));
          const lift = ramp * ramp * (3 - 2 * ramp);
          const offset = viewer.controls.getAzimuthalAngle() - 0.45;
          player.rotation.y = 0.45 + lift * Math.atan2(Math.sin(offset), Math.cos(offset));
          player.skin.rightArm.rotation.z -= lift * (2.55 + 0.25 * Math.sin(t * 15));
          player.skin.rightArm.rotation.x = -0.22 * lift;
          if (t >= 1.55) idle.removeAnimation(id);
        });
      })
      .catch(() => {
        if (!mountedRef.current || skinGenRef.current !== gen || !viewerRef.current) {
          return;
        }
        if (!allowSteveFallback) {
          viewerRef.current.playerObject.skin.visible = false;
          onDecodeErrorRef.current?.("Could not display the Minecraft skin.");
          return;
        }
        void viewerRef.current.loadSkin(fallbackSteve, { model: resolvedModel });
        if (skinUrl) {
          onDecodeErrorRef.current?.("Invalid skin PNG; reverted preview to Steve");
        }
      });
  }, [skinUrl, variant, waveRequest, allowSteveFallback]);

  useEffect(() => {
    const gen = ++capeGenRef.current;
    const viewer = viewerRef.current;
    if (!viewer) return;

    if (!capeUrl) {
      viewer.loadCape(null);
      return;
    }

    void predecodeImage(capeUrl)
      .then((img) => {
        if (!mountedRef.current || capeGenRef.current !== gen || !viewerRef.current) {
          return;
        }
        return viewerRef.current.loadCape(img);
      })
      .catch(() => {
        if (mountedRef.current && capeGenRef.current === gen && viewerRef.current) {
          viewerRef.current.loadCape(null);
        }
      });
  }, [capeUrl]);

  const unpick = (event: React.PointerEvent<HTMLCanvasElement>): { x: number; y: number; surface: string } | null => {
    const viewer = viewerRef.current;
    const canvas = canvasRef.current;
    if (!viewer || !canvas || !textureSize) return null;
    const rect = canvas.getBoundingClientRect();
    if (!rect.width || !rect.height) return null;
    const point = new Vector2(
      ((event.clientX - rect.left) / rect.width) * 2 - 1,
      -((event.clientY - rect.top) / rect.height) * 2 + 1
    );
    raycaster.current.setFromCamera(point, viewer.camera);
    const hits = raycaster.current.intersectObject(viewer.playerObject, true);
    const belongsTo = (object: Object3D): string | null => {
      let node: Object3D | null = object;
      while (node) {
        if (node.name === "skin" || node.name === "cape") return node.name;
        node = node.parent;
      }
      return null;
    };
    for (const hit of hits) {
      // Every skin part is mapped into the texture's UV space, so the
      // intersection's UV *is* the pixel that belongs under the pointer.
      // three.js still reports hidden meshes, so a part switched off in the
      // diagram (or an outer layer that is hidden) must be skipped here too.
      let shown = hit.object.visible;
      for (let node: Object3D | null = hit.object.parent; node && shown; node = node.parent) shown = node.visible;
      if (!hit.uv || !shown) continue;
      if (hitFilter && belongsTo(hit.object) !== hitFilter) continue;
      const x = Math.min(textureSize.w - 1, Math.max(0, Math.floor(hit.uv.x * textureSize.w)));
      const y = Math.min(textureSize.h - 1, Math.max(0, Math.floor((1 - hit.uv.y) * textureSize.h)));
      // One box has six faces, so the mesh plus the face's own normal names the
      // surface: "head:0,0,1" is the face of the head that looks at +z.
      const normal = hit.face?.normal;
      const direction = normal
        ? `${Math.round(normal.x)},${Math.round(normal.y)},${Math.round(normal.z)}`
        : "none";
      return { x, y, surface: `${hit.object.name || hit.object.uuid}:${direction}` };
    }
    return null;
  };

  const paintEvent = (phase: "down" | "move" | "up") => (event: React.PointerEvent<HTMLCanvasElement>) => {
    if (mode !== "paint" || !onPixel) return;
    if (phase === "up") {
      if (frame.current) cancelAnimationFrame(frame.current);
      frame.current = 0;
      onPixel(0, 0, "up");
      return;
    }
    const hit = unpick(event);
    if (!hit) return;
    if (phase === "down") {
      event.currentTarget.setPointerCapture(event.pointerId);
      onPixel(hit.x, hit.y, "down", hit.surface, event.shiftKey);
      return;
    }
    if (!event.currentTarget.hasPointerCapture(event.pointerId)) return;
    // Re-picking per frame is enough for a smooth stroke and keeps the pointer
    // handler from queueing work faster than the compositor.
    if (frame.current) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = 0;
    });
    onPixel(hit.x, hit.y, "move", hit.surface, event.shiftKey);
  };

  if (unavailable) {
    return (
      <div className="grid h-full place-content-center justify-items-center gap-2 text-xs text-muted">
        <SkinHead skinUrl={skinUrl ?? getDefaultSteveSkinDataUrl()} />
        <span>3D preview unavailable</span>
      </div>
    );
  }

  return (
    <div
      ref={containerRef}
      className="relative w-full h-full flex items-center justify-center overflow-hidden select-none cursor-grab active:cursor-grabbing"
    >
      <canvas
        ref={canvasRef}
        className="block outline-none touch-none"
        onPointerDown={paintEvent("down")}
        onPointerMove={paintEvent("move")}
        onPointerUp={paintEvent("up")}
        onPointerCancel={paintEvent("up")}
      />
    </div>
  );
};
