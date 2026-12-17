import { useCallback, useEffect, useRef, useState } from "react";
import { ArrowLeft, Crosshair, Download, LocateFixed, SlidersHorizontal } from "lucide-react";
import { MapCanvas, type Controls } from "../components/MapCanvas";
import { isTauriDesktop, LauncherBridge as api, type MapInfo, type MapOptions } from "../lib/bridge";
import { randomId } from "../lib/randomId";
import type { LauncherSettings } from "../types/launcher";
const button =
  "inline-flex shrink-0 items-center justify-center gap-2 rounded-xl bg-elevated px-3 h-9 text-xs hover:text-accent disabled:opacity-40";
const overworld = "minecraft:overworld";
function dimensionName(id: string) {
  const [ns, name] = id.split(":");
  return (
    name.replaceAll("_", " ").replace(/\b\w/g, (c) => c.toUpperCase()) +
    (ns === "minecraft" ? "" : " (" + ns + ")")
  );
}
interface Props {
  profileId: string;
  world: string;
  running: boolean;
  settings: LauncherSettings;
  saveOptions: (o: MapOptions) => Promise<void>;
  back: () => void;
}
const optionNames = { water: "Water blending", shading: "Slope shading", altitude_shading: "Altitude shading" };
export default function WorldMapView({ profileId, world, running, settings, saveOptions, back }: Props) {
  const key = JSON.stringify([profileId, world]);
  const [dimension, setDimension] = useState(() => {
    try {
      return localStorage.getItem("map-dim:" + key) || overworld;
    } catch {
      return overworld;
    }
  });
  const [session, setSession] = useState<{ info: MapInfo; id: string }>();
  const [error, setError] = useState("");
  const [options, setOptions] = useState<MapOptions>(
    settings.map_options ?? { water: true, shading: true, altitude_shading: true },
  );
  const [saving, setSaving] = useState(false);
  const [panel, setPanel] = useState<"options" | "go" | "unknown" | null>(null);
  const [unknown, setUnknown] = useState<string[]>([]);
  const [notice, setNotice] = useState("");
  const [exporting, setExporting] = useState(false);
  const controls = useRef<Controls | null>(null);
  const trigger = useRef<HTMLButtonElement | null>(null);
  const keyboard = useRef(false);
  function toggle(event: React.MouseEvent<HTMLButtonElement>, next: typeof panel) {
    trigger.current = event.currentTarget;
    keyboard.current = event.detail === 0;
    setPanel(panel === next ? null : next);
  }
  const toolBar = useRef<HTMLDivElement>(null);
  const report = useCallback(
    (names: string[]) => setUnknown((old) => [...new Set([...old, ...names])].sort()),
    [],
  );
  const desktop = isTauriDesktop();
  const info = session?.info;
  const title = info?.name || world;
  useEffect(() => {
    if (!desktop) return;
    let alive = true;
    const id = randomId();
    function cancel() {
      void api.mapCancel(id).catch(() => {});
    }
    setError(running ? "Close Minecraft to open the map." : "");
    setSession(undefined);
    setUnknown([]);
    setPanel(null);
    setNotice("");
    if (running) return;
    api
      .mapOpen(profileId, world, dimension, id)
      .then((value) => {
        if (!alive) {
          cancel();
          return;
        }
        setSession({ info: value, id });
        try {
          localStorage.setItem("map-dim:" + key, dimension);
        } catch {
          /* optional */
        }
      })
      .catch((err) => {
        if (alive) setError(String(err));
      });
    return () => {
      alive = false;
      cancel();
    };
  }, [profileId, world, dimension, key, desktop, running]);
  useEffect(() => {
    function escape(e: KeyboardEvent) {
      if (e.key !== "Escape" || e.defaultPrevented || document.querySelector('[role="dialog"],dialog[open]'))
        return;
      if (panel) {
        setPanel(null);
        trigger.current?.focus();
      } else back();
    }
    function outside(e: PointerEvent) {
      if (!toolBar.current?.contains(e.target as Node)) setPanel(null);
    }
    window.addEventListener("keydown", escape);
    window.addEventListener("pointerdown", outside);
    return () => {
      window.removeEventListener("keydown", escape);
      window.removeEventListener("pointerdown", outside);
    };
  }, [back, panel]);
  useEffect(() => {
    if (notice) {
      const t = setTimeout(() => setNotice(""), 6500);
      return () => clearTimeout(t);
    }
  }, [notice]);
  async function exportMap() {
    if (!controls.current || exporting) return;
    setExporting(true);
    setNotice("");
    try {
      setNotice("Saved " + (await controls.current.exportPNG()));
    } catch (e) {
      setNotice(String(e));
    } finally {
      setExporting(false);
    }
  }
  return (
    <section aria-label="World map" className="world-map relative flex h-full min-w-0 flex-col">
      <header className="relative z-10 flex flex-wrap items-center gap-3 bg-surface p-4">
        <button className={button} onClick={back}>
          <ArrowLeft size={15} />
          Back
        </button>
        <div className="min-w-0 flex-1 basis-44">
          <h1 className="launcher-heading truncate text-xl" title={title}>
            {title}
          </h1>
          {info && (
            <p className="text-xs text-muted">
              {info.version && "Minecraft " + info.version + " · "}Data version {info.data_version} · Colours from{" "}
              {info.color_version}
            </p>
          )}
        </div>
        {info && (
          <div ref={toolBar} className="relative flex flex-wrap items-center gap-2">
            {info.dimensions.length > 1 && (
              <select
                aria-label="Dimension"
                className={button + " max-w-40"}
                value={dimension}
                onChange={(e) => setDimension(e.target.value)}
              >
                {info.dimensions.map((d) => (
                  <option key={d} value={d}>
                    {dimensionName(d)}
                  </option>
                ))}
              </select>
            )}
            <button
              className={button}
              onClick={() => {
                setPanel(null);
                controls.current?.go(...info.spawn, true);
              }}
            >
              <LocateFixed size={15} />
              Recenter
            </button>
            <button className={button} aria-expanded={panel === "go"} onClick={(e) => toggle(e, "go")}>
              <Crosshair size={15} />
              Go to
            </button>
            <button className={button} aria-expanded={panel === "options"} onClick={(e) => toggle(e, "options")}>
              <SlidersHorizontal size={15} />
              Options
            </button>
            <button
              className={button}
              disabled={exporting}
              onClick={() => void exportMap()}
              title="Save the visible map as PNG to Pictures"
            >
              <Download size={15} />
              {exporting ? "Saving…" : "Export PNG"}
            </button>
            {unknown.length > 0 && (
              <button className={button} onClick={(e) => toggle(e, "unknown")}>
                {unknown.length} unknown block kinds
              </button>
            )}
            {panel && (
              <div
                key={panel}
                data-keyboard={keyboard.current}
                ref={(node) => {
                  if (!node || !trigger.current) return;
                  const button = trigger.current.getBoundingClientRect();
                  node.style.transformOrigin =
                    Math.max(0, button.left + button.width / 2 - node.getBoundingClientRect().left) + "px top";
                }}
                className="map-popover absolute right-0 top-full mt-3 w-64 max-h-[50vh] overflow-auto rounded-2xl border border-border bg-surface p-4 text-sm shadow-xl"
              >
                {panel === "options" ? (
                  (Object.keys(optionNames) as (keyof MapOptions)[]).map((k) => (
                    <label key={k} className="flex cursor-pointer items-center justify-between py-2">
                      {optionNames[k]}
                      <input
                        type="checkbox"
                        autoFocus={keyboard.current && k === "water"}
                        className="accent-accent"
                        disabled={saving}
                        checked={options[k]}
                        onChange={() => {
                          const next = { ...options, [k]: !options[k] };
                          setSaving(true);
                          void saveOptions(next)
                            .then(() => setOptions(next))
                            .catch(() => setNotice("Could not save map settings. Your previous settings are still active."))
                            .finally(() => setSaving(false));
                        }}
                      />
                    </label>
                  ))
                ) : panel === "go" ? (
                  <form
                    className="space-y-3"
                    onSubmit={(e) => {
                      e.preventDefault();
                      const data = new FormData(e.currentTarget);
                      controls.current?.go(Number(data.get("X")), Number(data.get("Z")));
                      setPanel(null);
                    }}
                  >
                    <p>Go to block coordinates</p>
                    {["X", "Z"].map((axis) => (
                      <label className="flex items-center gap-3" key={axis}>
                        {axis}
                        <input
                          className="w-full rounded-lg bg-elevated p-2"
                          required
                          autoFocus={axis === "X"}
                          name={axis}
                          type="number"
                          step={1}
                          min={-30000000}
                          max={30000000}
                        />
                      </label>
                    ))}
                    <button className={button + " w-full"}>Go to location</button>
                  </form>
                ) : (
                  <>
                    <p>Unknown blocks use fallback colours.</p>
                    {unknown.slice(0, 20).map((s) => (
                      <p key={s} className="break-all text-xs text-muted">
                        {s === "<unparsed palette entry>"
                          ? "Some chunks use an encoding this build does not read."
                          : s}
                      </p>
                    ))}
                  </>
                )}
              </div>
            )}
          </div>
        )}
      </header>
      {info && !info.supported && (
        <p className="bg-surface px-4 pb-2 text-xs text-amber-300">
          This data version is unverified. New blocks may appear white.
        </p>
      )}
      {notice && (
        <p
          role="status"
          className="absolute inset-x-4 top-24 z-20 mx-auto w-fit max-w-[80%] break-all rounded-xl bg-surface px-4 py-2 text-xs shadow-lg"
        >
          {notice}
        </p>
      )}
      {session ? (
        <MapCanvas
          key={session.id}
          requestId={session.id}
          name={title}
          storageKey={"map-camera:" + key + ":" + session.info.dimension}
          options={options}
          spawn={session.info.spawn}
          controls={controls}
          unknown={report}
        />
      ) : (
        <div className="grid flex-1 place-content-center gap-4 p-4 text-sm" role="status">
          {!desktop
            ? "The map needs the desktop app — it reads your world files directly."
            : error || "Reading " + world + "…"}
          {error && dimension !== overworld && (
            <button className={button} onClick={() => setDimension(overworld)}>
              Open Overworld
            </button>
          )}
        </div>
      )}
    </section>
  );
}
