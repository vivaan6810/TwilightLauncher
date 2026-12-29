import { transferRate } from "../lib/transfer";
import { Skeleton } from "./Skeleton";
import { randomId } from "../lib/randomId";
import { ProgressBar } from "./NotificationCenter";
import { activity } from "../lib/notifications";
import React, { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { AnimatePresence, motion } from "framer-motion";
import {
  ArrowLeft,
  Check,
  ChevronLeft,
  ChevronRight,
  Download,
  Globe,
  Layers,
  Loader2,
  Package,
  Plus,
  Search,
  Sparkles,
  X,
} from "lucide-react";
import { LauncherBridge, MODRINTH_PAGE_SIZE, type PackProgress, type PackRelease, type Replacement } from "../lib/bridge";
import { Select } from "./Select";
import {
  PRESS_TAP,
  PRESS_TRANSITION,
  MODAL_IN,
  MODAL_SHOWN,
  MODAL_OUT,
  MODAL_TRANSITION,
  INDICATOR_SPRING,
  type DatapackInstallTarget,
  type ModLoaderKind,
  type ModrinthContentKind,
  type ModrinthSearchHit,
  type Profile,
} from "../types/launcher";

const ModrinthProject = React.lazy(() => import("./ModrinthProject"));
type Page = {hit: ModrinthSearchHit; kind: ModrinthContentKind; pin?: string; scroll: number};

interface Props {
  modpacksOnly?: boolean;
  scopedProfile: Profile | null;
  profiles: Profile[];
  onBack?: () => void;
  onProfilesChanged: (profiles: Profile[], newlyCreated?: Profile) => void;
  onToast: (msg: string) => void;
}

const CONTENT_TABS: { id: ModrinthContentKind; label: string }[] = [
  { id: "mod", label: "Mods" },
  { id: "modpack", label: "Modpacks" },
  { id: "resourcepack", label: "Resource Packs" },
  { id: "shader", label: "Shaders" },
  { id: "datapack", label: "Data Packs" },
];

type Inventory = Awaited<ReturnType<typeof LauncherBridge.modrinthInventory>>;
type LoadResult = { data: Inventory } | { error: string };
const folders: Partial<Record<ModrinthContentKind, string>> = {
  mod: "mods", resourcepack: "resourcepacks", shader: "shaderpacks",
};

// Search and pagination share one snapshot. Opening a picker or switching profiles
// takes a fresh snapshot, including files installed elsewhere or toggled off.
function useInventory(profiles: Profile[], scoped: Profile | null, kind: ModrinthContentKind, pending: ModrinthSearchHit | null) {
  const folder = folders[kind];
  const projectId = scoped ? null : pending?.project_id ?? null;
  const targets = scoped ? [scoped] : pending ? profiles : [];
  const signature = JSON.stringify(targets.map(p => [p.id, p.mc_version, p.loader]));
  const [revision, setRevision] = useState(0);
  const key = JSON.stringify([folder, projectId, signature, revision]);
  const [snapshot, setSnapshot] = useState<{ key: string; results: Map<string, LoadResult> }>({key: "", results: new Map()});

  useEffect(() => {
    if (!folder || !targets.length) return;
    let active = true;
    const queue = targets.slice();
    async function worker(directory: string) {
      while (active && queue.length) {
        const profile = queue.shift()!;
        let result: LoadResult;
        try {
          result = { data: await LauncherBridge.modrinthInventory(profile.id, directory, projectId) };
        } catch (error) {
          result = { error: String(error) };
        }
        if (active) setSnapshot(previous => ({
          key, results: new Map(previous.key === key ? previous.results : []).set(profile.id, result),
        }));
      }
    }
    // Limit concurrent disk scans for users with many instances.
    const timer = window.setTimeout(() => {
      for (let i = 0; i < Math.min(3, targets.length); i++) void worker(folder);
    }, 0);
    return () => { active = false; window.clearTimeout(timer); };
  }, [key]);

  function action(profileId: string, id: string) {
    if (!folder) return { label: "Install" };
    const result = snapshot.key === key ? snapshot.results.get(profileId) : undefined;
    if (!result) return { label: "Checking…", disabled: true };
    if ("error" in result) return { label: "Retry", hint: result.error };
    const entry = Object.prototype.hasOwnProperty.call(result.data, id) ? result.data[id] : undefined;
    if (!entry) return { label: "Install" };
    const hint = [entry.version, entry.name.endsWith(".disabled") ? "Disabled" : ""].filter(Boolean).join(" · ");
    if (!entry.update) return { label: "Installed", hint, disabled: true };
    const { hash, id: versionId, label } = entry.update;
    return { label: "Update", hint: hint + " → " + label, selection: { name: entry.name, hash, id: versionId } };
  }
  return { action, folder, refresh: () => setRevision(value => value + 1) };
}

function describePack({ stage, completed, total }: PackProgress) {
  const percent = total ? Math.min(100, Math.floor(completed * 100 / total)) : undefined;
  const mb = (bytes: number) => (bytes / 1048576).toFixed(1);
  const detail = {
    preparing: "Preparing download…",
    archive: `Archive · ${mb(completed)}${total ? " / " + mb(total) : ""} MiB`,
    verifying: "Verifying archive…",
    files: `Verified ${completed} of ${total} files`,
    extracting: "Extracting overrides…",
    finishing: "Creating profile…",
  }[stage];
  return { percent, detail };
}

export const ModrinthBrowser: React.FC<Props> = ({
  scopedProfile, modpacksOnly,
  profiles: allProfiles,
  onBack,
  onProfilesChanged,
  onToast,
}) => {
  const profiles = allProfiles.filter(p => !p.horizon);
  const vanilla = scopedProfile?.loader === "none";
  const [searchKind, setKind] = useState<ModrinthContentKind>(modpacksOnly ? "modpack" : vanilla ? "resourcepack" : "mod");
  const [trail, setTrail] = useState<Page[]>([]);
  const kind = trail[trail.length - 1]?.kind ?? searchKind;
  const [requested, setRequested] = useState<string>();
  const [confirmation, setConfirmation] = useState<{changes: Replacement[]; accept: () => void}>();
  const container = useRef<HTMLDivElement>(null);
  const scrollTo = useRef<number>();
  React.useLayoutEffect(() => {
    const main = container.current?.closest("main");
    if (main && scrollTo.current !== undefined) main.scrollTop = scrollTo.current;
    scrollTo.current = undefined;
  }, [trail]);
  function visit(hit: ModrinthSearchHit, pin?: string) {
    const type = trail.length ? CONTENT_TABS.find(t => t.id === hit.project_type)?.id : searchKind;
    if (!type || (vanilla && type !== "resourcepack" && type !== "datapack")) return onToast("This project type cannot be installed in Twilight.");
    scrollTo.current = 0;
    setTrail([...trail, {hit, kind:type, pin, scroll:container.current?.closest("main")?.scrollTop ?? 0}]);
  }
  function back() {
    scrollTo.current = trail[trail.length - 1]?.scroll;
    setTrail(trail.slice(0,-1));
  }
  const [query, setQuery] = useState("");
  const [page, setPage] = useState(0);
  const [totalHits, setTotalHits] = useState(0);
  const resultsTop = useRef<HTMLDivElement>(null);
  const [hits, setHits] = useState<ModrinthSearchHit[]>([]);
  const [loading, setLoading] = useState(true);
  const [searchError, setSearchError] = useState<string | null>(null);
  const worldRequest = useRef(0);

  const [pendingItem, setPendingItem] = useState<ModrinthSearchHit | null>(null);
  const [selectedProfileId, setSelectedProfileId] = useState<string>("");
  const [availableWorlds, setAvailableWorlds] = useState<string[]>([]);
  const [datapackMode, setDatapackMode] = useState<"all_worlds" | "specific">("all_worlds");
  const [chosenWorlds, setChosenWorlds] = useState<string[]>([]);
  const [newModpackName, setNewModpackName] = useState("");
  const [releases, setReleases] = useState<PackRelease[]>([]);
  const [versionId, setVersionId] = useState("");
  const [releaseError, setReleaseError] = useState("");
  const [packStatus, setPackStatus] = useState<{detail: string; percent?: number; cancel?: () => void} | null>(null);
  const packDialog = useRef(0);
  useEffect(() => () => { packDialog.current++; }, []);

  function closeDialog() {
    if (installingId) return;
    packDialog.current++;
    setPackStatus(null);
    setPendingItem(null);
  }

  async function loadReleases(hit: ModrinthSearchHit, pin?: string) {
    const generation = ++packDialog.current;
    setReleaseError("");
    setReleases([]);
    setVersionId("");
    try {
      const list = await LauncherBridge.modpackVersions(hit.project_id);
      if (generation !== packDialog.current) return;
      if (!list.length) throw new Error("No installable modpack versions found.");
      if (pin && !list.some(v => v.id === pin)) throw new Error("Selected modpack version is unavailable.");
      setReleases(list);
      setVersionId(pin ?? list[0].id);
    } catch (error) {
      if (generation === packDialog.current) setReleaseError(String(error));
    }
  }

  const [installingId, setInstallingId] = useState<string | null>(null);
  const inventory = useInventory(profiles, scopedProfile, kind, pendingItem);
  const selectedAction = pendingItem ? inventory.action(selectedProfileId, pendingItem.project_id) : null;

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setSearchError(null);
    const run = async () => {
      try {
        const mcVer = scopedProfile && searchKind !== "modpack" ? scopedProfile.mc_version : null;
        const ldr: ModLoaderKind | null =
          scopedProfile && searchKind === "mod" ? scopedProfile.loader : null;
        const results = await LauncherBridge.searchModrinth(query, searchKind, mcVer, ldr, page * MODRINTH_PAGE_SIZE);
        if (cancelled) return;
        setHits(results.hits);
        setTotalHits(results.total_hits);
        const lastPage = Math.max(0, Math.ceil(results.total_hits / MODRINTH_PAGE_SIZE) - 1);
        if (page > lastPage) setPage(lastPage);
      } catch (err) {
        if (!cancelled) {
          setHits([]);
          setSearchError(String(err));
        }
      } finally {
        if (!cancelled) setLoading(false);
      }
    };
    const timer = window.setTimeout(run, 180);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [query, searchKind, page, scopedProfile]);

  const loadWorldsForProfile = async (profId: string) => {
    const request = ++worldRequest.current;
    setAvailableWorlds([]);
    setChosenWorlds([]);
    setDatapackMode("all_worlds");
    try {
      const worlds = await LauncherBridge.listProfileWorlds(profId);
      if (worldRequest.current !== request) return;
      setAvailableWorlds(worlds);
      setChosenWorlds(worlds.slice(0, 1));
    } catch (err) {
      if (worldRequest.current === request) onToast(String(err));
    }
  };

  const isProfileCompatible = (
    p: Profile,
    hit: ModrinthSearchHit,
    itemKind: ModrinthContentKind
  ): boolean => {
    const verOk = hit.versions.length === 0 || hit.versions.includes(p.mc_version);
    if (itemKind === "mod") {
      if (p.loader === "none") return false;
      const ldrOk =
        hit.categories.length === 0 || hit.categories.includes(p.loader);
      return verOk && ldrOk;
    }
    return verOk;
  };

  const handleClickInstall = async (hit: ModrinthSearchHit, pin?: string) => {
    setRequested(pin);
    if (kind === "modpack") {
      setPendingItem(hit);
      setNewModpackName(hit.title);
      void loadReleases(hit, pin);
      return;
    }

    if (scopedProfile) {
      if (kind === "datapack") {
        setPendingItem(hit);
        setSelectedProfileId(scopedProfile.id);
        await loadWorldsForProfile(scopedProfile.id);
        return;
      }
      await executeInstallToProfile(scopedProfile, hit, undefined, pin);
      return;
    }

    inventory.refresh();
    setPendingItem(hit);
    const firstCompatible =
      profiles.find((p) => isProfileCompatible(p, hit, kind)) ?? profiles[0];
    if (firstCompatible) {
      setSelectedProfileId(firstCompatible.id);
      if (kind === "datapack") {
        await loadWorldsForProfile(firstCompatible.id);
      }
    } else {
      setSelectedProfileId("");
    }
  };

  const executeInstallToProfile = async (
    targetProf: Profile,
    hit: ModrinthSearchHit,
    dpTarget?: DatapackInstallTarget, pin?: string, approved: Replacement[] = []
  ) => {
    const action = inventory.action(targetProf.id, hit.project_id);
    if (installingId || (action.disabled && !pin)) return;
    if (action.label === "Retry") {
      inventory.refresh();
      return;
    }
    setInstallingId(hit.project_id);
    const id = randomId();
    const update = pin ? undefined : action.selection;
    const text = (update ? "Updating " : "Installing ") + hit.title + " · " + targetProf.name;
    let tracking = true;
    activity(id, {text, detail: "Checking compatibility and dependencies…"});
    try {
      if (update && inventory.folder) {
        await LauncherBridge.updateModrinthProject(targetProf.id, inventory.folder, update);
      } else {
        const changes = await LauncherBridge.installModrinthToProfile(targetProf.id,
          { projectId:hit.project_id, kind, versionId:pin, datapackTarget:dpTarget, approved },
          ([done,total,file]) => tracking && activity(id, {text, detail:done + "/" + total + " · " + file, percent:100*done/total}));
        if (changes.length) {
          setConfirmation({changes, accept: () => void executeInstallToProfile(targetProf, hit, dpTarget, pin, changes)});
          return;
        }
      }
      onToast((update ? "Updated " : "Installed ") + hit.title + " → " + targetProf.name);
      setPendingItem(null);
    } catch (err) {
      onToast(String(err));
    } finally {
      tracking = false;
      activity(id);
      inventory.refresh();
      setInstallingId(null);
    }
  };

  const handleConfirmModal = async () => {
    if (!pendingItem) return;

    if (kind === "modpack") {
      if (!versionId || packStatus) return;
      const generation = packDialog.current;
      const id = randomId();
      const controller = new AbortController();
      const rate = transferRate();
      const text = "Installing " + pendingItem.title;
      const update = (detail: string, percent?: number, cancel?: () => void) => {
        if (packDialog.current === generation) setPackStatus({ detail, percent, cancel });
        activity(id, { text, detail, percent, action: cancel && { label: "Cancel", run: cancel } });
      };
      const cancel = () => {
        if (controller.signal.aborted) return;
        update("Cancelling…");
        controller.abort();
      };
      update("Preparing download…", undefined, cancel);
      try {
        const created = await LauncherBridge.installModpackNewProfile(
          pendingItem.project_id, versionId, newModpackName.trim() || pendingItem.title,
          pendingItem.icon_url, controller.signal, event => {
            const { detail, percent } = describePack(event);
            update(detail + (event.stage === "archive" ? rate(event.completed, event.total) : ""), percent, event.stage === "finishing" ? undefined : cancel);
          }, retry => update("Cancellation failed. Try again.", undefined, () => {
            update("Cancelling…");
            retry();
          })
        );
        if (created) {
          const state = await LauncherBridge.getState().catch(() => null);
          if (!state) {
            if (generation === packDialog.current) closeDialog();
            onToast(`Installed ${created.name}. Restart Twilight to refresh the profile list.`);
            return;
          }
          onProfilesChanged(state.profiles, generation === packDialog.current ? created : undefined);
          onToast(`Created ${created.name}`);
        } else {
          onToast(`Cancelled ${pendingItem.title}`);
        }
        if (generation === packDialog.current) closeDialog();
      } catch (err) {
        onToast(String(err));
      } finally {
        activity(id);
        if (generation === packDialog.current) setPackStatus(null);
      }
      return;
    }

    const target = profiles.find((p) => p.id === selectedProfileId);
    if (!target) return;

    const dpTarget: DatapackInstallTarget | undefined =
      kind === "datapack"
        ? datapackMode === "all_worlds"
          ? { mode: "all_worlds" }
          : { mode: "specific_worlds", worlds: chosenWorlds }
        : undefined;

    await executeInstallToProfile(target, pendingItem, dpTarget, requested);
  };

  const handleCreateQuickCompatibleProfile = async () => {
    if (!pendingItem) return;
    const mcVer = pendingItem.versions.find((v) => /^\d+\.\d+(?:\.\d+)?$/.test(v)) ??
      pendingItem.versions[0] ?? "26.3";
    const inferredLoader: ModLoaderKind =
      kind === "mod"
        ? (["fabric", "neoforge", "quilt", "forge"].find((l) =>
            pendingItem.categories.includes(l)
          ) as ModLoaderKind) || "fabric"
        : "none";

    const created: Profile = {
      id: `prof-${Date.now()}`,
      name: `${pendingItem.title} (${mcVer})`,
      icon: "crafting-table",
      banner_screenshot: null,
      mc_version: mcVer,
      loader: inferredLoader,
      loader_version: "latest",
      auto_update_loader: true,
      allocated_ram_mb: 4096,
      fullscreen_override: null,
      custom_jvm_args: [],
      created_at: new Date().toISOString(),
      last_played: null,
      linked_modpack_id: null,
      isolated_game_dir: true,
    };
    try {
      const updated = await LauncherBridge.upsertProfile(created);
      onProfilesChanged(updated);
      setSelectedProfileId(created.id);
      if (kind === "datapack") await loadWorldsForProfile(created.id);
    } catch (err) {
      onToast(String(err));
    }
  };

  const exact = requested && kind !== "modpack";
  const canSwitch = exact && selectedAction?.label === "Installed";
  const submitLabel = exact && selectedAction?.label !== "Retry" ? "Install version" : selectedAction?.label ?? "Install";
  const pageCount = Math.max(1, Math.ceil(totalHits / MODRINTH_PAGE_SIZE));
  const changePage = (next: number) => {
    setLoading(true);
    setPage(next);
    resultsTop.current?.scrollIntoView({ block: "nearest" });
  };
  const pagination = (label: string) => (
    <nav aria-label={label} className="flex w-full items-center justify-between gap-1.5 text-xs sm:w-fit sm:gap-3">
      <button type="button" aria-label="Previous page" disabled={loading || page === 0}
        onClick={() => changePage(page - 1)} className="inline-flex min-h-11 items-center gap-1 rounded-xl bg-elevated px-2 disabled:opacity-40 sm:px-3">
        <ChevronLeft size={14} aria-hidden="true" /> Prev
      </button>
      <span aria-live="polite" className="text-center tabular-nums text-muted">Page {page + 1} of {pageCount}</span>
      <button type="button" aria-label="Next page" disabled={loading || page + 1 >= pageCount}
        onClick={() => changePage(page + 1)} className="inline-flex min-h-11 items-center gap-1 rounded-xl bg-elevated px-2 disabled:opacity-40 sm:px-3">
        Next <ChevronRight size={14} aria-hidden="true" />
      </button>
    </nav>
  );

  return (
    <div ref={container}>
      {trail.map(({hit, pin}, i) => <div key={i} hidden={i !== trail.length - 1}>
        <React.Suspense fallback={<p role="status">Loading project…</p>}>
          <ModrinthProject hit={hit} pin={pin} profile={scopedProfile} busy={!!installingId}
            back={back} visit={visit} install={handleClickInstall}
            action={scopedProfile ? inventory.action(scopedProfile.id, hit.project_id) : {label:"Install"}}/>
        </React.Suspense>
      </div>)}
      <div hidden={!!trail.length} className="space-y-5">
      <div className="flex items-center gap-3">
        {onBack && (
          <motion.button
            type="button"
            whileTap={PRESS_TAP}
            transition={PRESS_TRANSITION}
            onClick={onBack}
            aria-label="Back"
            className="p-2 rounded-xl bg-surface border border-border hover:bg-elevated"
          >
            <ArrowLeft className="w-4 h-4" />
          </motion.button>
        )}
        <h2 className="launcher-heading text-3xl">{modpacksOnly ? "Modrinth modpacks" : "Modrinth"}</h2>
      </div>

      {/* Category Tabs + Search */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex max-w-full flex-wrap gap-1 rounded-2xl bg-surface p-1">
          {CONTENT_TABS.filter(tab => modpacksOnly ? tab.id === "modpack" : !vanilla || tab.id === "resourcepack" || tab.id === "datapack").map((tab) => {
            const active = kind === tab.id;
            return (
              <button
                key={tab.id}
                type="button"
                disabled={!!installingId}
                onClick={() => {
                  if (active) return;
                  setLoading(true);
                  setPage(0);
                  setTotalHits(0);
                  setKind(tab.id);
                }}
                aria-pressed={active}
                className={`relative px-3.5 py-1.5 text-xs font-medium rounded-xl transition-colors ${
                  active ? "text-fg" : "text-muted hover:text-fg"
                }`}
              >
                {active && (
                  <motion.div
                    layoutId={scopedProfile ? "modrinthTabScoped" : "modrinthTabGlobal"}
                    transition={INDICATOR_SPRING}
                    className="absolute inset-0 bg-elevated rounded-xl"
                  />
                )}
                <span className="relative z-10">{tab.label}</span>
              </button>
            );
          })}
        </div>

        <div className="relative w-full sm:flex-1 sm:min-w-[220px] sm:max-w-sm">
          <Search className="w-4 h-4 text-muted absolute left-3.5 top-1/2 -translate-y-1/2" />
          <input
            value={query}
            onChange={(e) => {
              setLoading(true);
              setPage(0);
              setTotalHits(0);
              setQuery(e.target.value);
            }}
            placeholder="Search..."
            aria-label="Search Modrinth"
            className="w-full pl-9 pr-4 py-2 text-xs rounded-xl bg-surface border border-border text-fg placeholder:text-muted focus:outline-none focus:border-fg"
          />
        </div>
      </div>

      <div ref={resultsTop}>
        {pageCount > 1 && pagination("Modrinth result pages")}
      </div>

      {/* Results Grid (Original Colorful Icons Preserved) */}
      {loading ? (
        <Skeleton label="Modrinth results" rows={6} />
      ) : searchError ? (
        <p role="alert" className="rounded-2xl border border-border bg-surface p-4 text-sm">
          Modrinth search failed. {searchError}
        </p>
      ) : hits.length === 0 ? (
        <p className="rounded-2xl border border-border bg-surface p-4 text-sm text-muted">No results found.</p>
      ) : (
        <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
          {hits.map((hit) => {
            const action = scopedProfile ? inventory.action(scopedProfile.id, hit.project_id) : { label: "Install" };
            return <div
              key={hit.project_id}
              className="relative p-4 rounded-2xl bg-surface hover:bg-elevated flex items-start justify-between gap-4"
            >
              <button type="button" className="absolute inset-0 rounded-2xl focus-visible:ring-2 focus-visible:ring-accent"
                aria-label={"View " + hit.title} onClick={() => visit(hit)}/>
              <div className="pointer-events-none flex items-start gap-3.5 min-w-0">
                {hit.icon_url ? (
                  <img
                    src={hit.icon_url}
                    alt={hit.title}
                    className="w-11 h-11 rounded-xl object-cover bg-elevated border border-border shrink-0"
                  />
                ) : (
                  <div className="w-11 h-11 rounded-xl bg-elevated border border-border flex items-center justify-center shrink-0">
                    <Package className="w-5 h-5 text-muted" />
                  </div>
                )}
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <h3 className="text-sm font-semibold truncate">{hit.title}</h3>
                    <span className="text-[10px] font-mono text-muted shrink-0">
                      {hit.author}
                    </span>
                  </div>
                  <p className="text-xs text-muted line-clamp-2 mt-1">{hit.description}</p>
                  <div className="flex flex-wrap items-center gap-1.5 mt-2">
                    <span className="text-[10px] font-mono px-2 py-0.5 rounded bg-elevated text-muted">
                      {(hit.downloads / 1_000_000).toFixed(1)}M
                    </span>
                    {hit.categories.slice(0, 3).map((cat) => (
                      <span
                        key={cat}
                        className="text-[10px] px-2 py-0.5 rounded bg-elevated border border-border/60 text-muted"
                      >
                        {cat}
                      </span>
                    ))}
                  </div>
                </div>
              </div>

              <motion.button
                type="button"
                whileTap={PRESS_TAP}
                transition={PRESS_TRANSITION}
                disabled={!!installingId || action.disabled}
                title={action.hint}
                onClick={() => void handleClickInstall(hit)}
                className="relative shrink-0 inline-flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-fg text-bg text-xs font-medium disabled:opacity-50"
              >
                {installingId === hit.project_id || action.label === "Checking…" ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : action.label === "Installed" ? (
                  <Check className="w-3.5 h-3.5" />
                ) : (
                  <Download className="w-3.5 h-3.5" />
                )}
                <span>{action.label}</span>
              </motion.button>
            </div>;
          })}
        </div>
      )}

      {!loading && hits.length > 0 && pageCount > 1 && pagination("Modrinth result pages bottom")}

      </div>
      {confirmation && <dialog ref={el => { if (el && !el.open) el.showModal(); }}
        onClose={() => setConfirmation(undefined)}
        className="m-auto bg-surface border border-border p-5 rounded-2xl max-w-md text-fg backdrop:bg-black/70">
        <h3 className="font-semibold">Replace installed versions?</h3>
        <ul className="my-4 max-h-60 overflow-auto text-sm space-y-1">{confirmation.changes.map(change =>
          <li key={change.id} className="break-words">{change.name} → {change.version}</li>)}</ul>
        <div className="flex gap-3 justify-end text-sm">
          <button autoFocus onClick={() => setConfirmation(undefined)}>Cancel</button>
          <button className="rounded-xl px-4 py-2 bg-fg text-bg" onClick={() => {
            setConfirmation(undefined);
            confirmation.accept();
          }}>Replace and install</button>
        </div>
      </dialog>}
      {/* Full-Viewport Portal Modal with Full-Screen Blur */}
      {typeof document !== "undefined" &&
        createPortal(
          <AnimatePresence>
            {pendingItem && (
              <motion.div
                initial={{ opacity: 0 }}
                animate={{ opacity: 1 }}
                exit={{ opacity: 0 }}
                onClick={closeDialog}
                className="fixed inset-0 z-[100] bg-black/65 backdrop-blur-md flex items-center justify-center p-4"
              >
                <motion.div
                  layout
                  role="dialog"
                  aria-modal="true"
                  aria-label={pendingItem.title}
                  initial={MODAL_IN}
                  animate={MODAL_SHOWN}
                  exit={MODAL_OUT}
                  transition={MODAL_TRANSITION}
                  onClick={(e) => e.stopPropagation()}
                  className="w-full max-w-md bg-surface border border-border rounded-2xl p-5 shadow-2xl space-y-4"
                >
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-2.5 min-w-0">
                      {pendingItem.icon_url ? (
                        <img
                          src={pendingItem.icon_url}
                          alt={pendingItem.title}
                          className="w-8 h-8 rounded-lg object-cover shrink-0"
                        />
                      ) : (
                        <Layers className="w-4 h-4 shrink-0" />
                      )}
                      <h3 className="text-sm font-semibold truncate">
                        {pendingItem.title}
                      </h3>
                    </div>
                    <button
                      type="button"
                      aria-label="Close"
                      onClick={closeDialog}
                      className="p-1 rounded-lg text-muted hover:text-fg"
                    >
                      <X className="w-4 h-4" />
                    </button>
                  </div>

                  {kind === "modpack" ? (
                    <div className="space-y-1.5">
                      <label className="text-xs text-muted">Profile Name</label>
                      <input
                        autoFocus
                        aria-label="Profile name"
                        disabled={!!packStatus}
                        value={newModpackName}
                        onChange={(e) => setNewModpackName(e.target.value)}
                        className="w-full px-3.5 py-2 text-xs rounded-xl bg-elevated border border-border text-fg focus:outline-none focus:border-fg"
                      />
                      <label className="block pt-2 text-xs text-muted" htmlFor="pack-version">Modpack version</label>
                      <Select id="pack-version" label="Modpack version" value={versionId} onChange={setVersionId}
                        disabled={!releases.length || !!packStatus}
                        className="w-full rounded-xl border border-border bg-elevated px-3 py-2 text-xs text-fg"
                        items={releases.length
                          ? releases.map(v => ({ value: v.id, label: v.label }))
                          : [{ value: "", label: releaseError ? "No versions available" : "Loading versions…" }]} />
                      {releaseError && <p role="alert" className="text-xs text-muted">{releaseError}{" "}
                        <button type="button" className="underline" onClick={() => void loadReleases(pendingItem, requested)}>Retry</button>
                      </p>}
                      {packStatus && <div className="space-y-2 pt-3 text-xs tabular-nums">
                        <div className="flex justify-between"><span>{packStatus.detail}</span>
                          {packStatus.percent !== undefined && <span>{packStatus.percent}%</span>}
                        </div>
                        <ProgressBar label={pendingItem.title} percent={packStatus.percent} />
                        <p className="text-muted">Close to keep downloading in Notifications.</p>
                      </div>}
                    </div>
                  ) : (
                    <>
                      {!scopedProfile && (
                        <div className="space-y-2">
                          <div className="flex items-center justify-between">
                            <label className="text-xs text-muted">Profile</label>
                            <button
                              type="button"
                              disabled={!!installingId}
                              onClick={() => void handleCreateQuickCompatibleProfile()}
                              className="inline-flex items-center gap-1 text-[11px] font-medium hover:underline"
                            >
                              <Plus className="w-3 h-3" /> New Profile
                            </button>
                          </div>

                          {profiles.length === 0 ? (
                            <div className="p-3 rounded-xl bg-elevated border border-border text-xs text-muted flex items-center justify-between">
                              <span>No profiles</span>
                              <button
                                type="button"
                                disabled={!!installingId}
                                onClick={() => void handleCreateQuickCompatibleProfile()}
                                className="px-2.5 py-1 rounded-lg bg-fg text-bg text-[11px] font-semibold"
                              >
                                Create Profile
                              </button>
                            </div>
                          ) : (
                            <div className="max-h-44 overflow-y-auto space-y-1.5">
                              {profiles.map((p) => {
                                const compat = isProfileCompatible(p, pendingItem, kind);
                                const selected = p.id === selectedProfileId;
                                const action = inventory.action(p.id, pendingItem.project_id);
                                return (
                                  <button
                                    key={p.id}
                                    type="button"
                                    disabled={!!installingId || (!!exact && !compat)}
                                    aria-pressed={selected}
                                    title={action.hint}
                                    onClick={async () => {
                                      setSelectedProfileId(p.id);
                                      if (kind === "datapack") {
                                        await loadWorldsForProfile(p.id);
                                      }
                                    }}
                                    className={`w-full flex items-center justify-between px-3.5 py-2.5 rounded-xl border text-left text-xs transition-colors ${
                                      selected
                                        ? "bg-fg text-bg border-fg"
                                        : "bg-elevated/60 border-border hover:border-fg/40"
                                    }`}
                                  >
                                    <div>
                                      <div className="font-medium">{p.name}</div>
                                      <div
                                        className={`text-[11px] font-mono ${
                                          selected ? "text-bg/75" : "text-muted"
                                        }`}
                                      >
                                        {p.mc_version} •{" "}
                                        {p.loader === "none" ? "Vanilla" : p.loader}
                                      </div>
                                    </div>
                                    {inventory.folder && <span className="ml-auto mr-2 text-xs font-medium">{action.label}</span>}
                                    {!compat && (
                                      <span className="text-[10px] font-mono opacity-65">
                                        Mismatch
                                      </span>
                                    )}
                                  </button>
                                );
                              })}
                            </div>
                          )}
                        </div>
                      )}

                      {kind === "datapack" && selectedProfileId && (
                        <div className="space-y-2 pt-2 border-t border-border">
                          <label className="text-xs text-muted flex items-center gap-1.5">
                            <Globe className="w-3.5 h-3.5" /> Worlds
                          </label>

                          <div className="grid grid-cols-2 gap-2">
                            <button
                              type="button"
                              onClick={() => setDatapackMode("all_worlds")}
                              className={`p-2.5 rounded-xl border text-left text-xs ${
                                datapackMode === "all_worlds"
                                  ? "bg-fg text-bg border-fg"
                                  : "bg-elevated border-border"
                              }`}
                            >
                              <div className="font-semibold flex items-center gap-1">
                                <Sparkles className="w-3.5 h-3.5" /> All Worlds
                              </div>
                            </button>

                            <button
                              type="button"
                              disabled={availableWorlds.length === 0}
                              onClick={() => setDatapackMode("specific")}
                              className={`p-2.5 rounded-xl border text-left text-xs disabled:opacity-40 ${
                                datapackMode === "specific"
                                  ? "bg-fg text-bg border-fg"
                                  : "bg-elevated border-border"
                              }`}
                            >
                              <div className="font-semibold">
                                Specific ({availableWorlds.length})
                              </div>
                            </button>
                          </div>

                          {datapackMode === "specific" && availableWorlds.length > 0 && (
                            <div className="space-y-1 max-h-28 overflow-y-auto pt-1">
                              {availableWorlds.map((w) => {
                                const checked = chosenWorlds.includes(w);
                                return (
                                  <button
                                    key={w}
                                    type="button"
                                    onClick={() =>
                                      setChosenWorlds((prev) =>
                                        prev.includes(w)
                                          ? prev.filter((x) => x !== w)
                                          : [...prev, w]
                                      )
                                    }
                                    className="w-full flex items-center justify-between px-3 py-1.5 rounded-lg bg-elevated text-xs"
                                  >
                                    <span>{w}</span>
                                    {checked && <Check className="w-3.5 h-3.5" />}
                                  </button>
                                );
                              })}
                            </div>
                          )}
                        </div>
                      )}
                    </>
                  )}

                  {selectedAction?.selection && <p className="text-xs text-muted">Required dependencies may also be installed or updated.</p>}
                  {selectedAction?.hint && <p className="break-words text-xs text-muted" role="status">{selectedAction.hint}</p>}
                  <div className="flex items-center justify-end gap-2 pt-2">
                    <button
                      type="button"
                      disabled={!!installingId || (!!packStatus && !packStatus.cancel)}
                      onClick={packStatus?.cancel ?? closeDialog}
                      className="px-3.5 py-2 rounded-xl text-xs bg-elevated text-muted hover:text-fg"
                    >
                      Cancel
                    </button>
                    <motion.button
                      type="button"
                      whileTap={PRESS_TAP}
                      transition={PRESS_TRANSITION}
                      disabled={
                        Boolean(installingId) || (selectedAction?.disabled && !canSwitch) ||
                        (exact && !profiles.some(p => p.id === selectedProfileId && isProfileCompatible(p, pendingItem, kind))) ||
                        (kind === "modpack" && (!versionId || !!packStatus)) ||
                        (kind !== "modpack" && !selectedProfileId) ||
                        (kind === "datapack" && datapackMode === "specific" && chosenWorlds.length === 0)
                      }
                      onClick={() => void handleConfirmModal()}
                      className="px-4 py-2 rounded-xl text-xs font-semibold bg-fg text-bg disabled:opacity-45"
                    >
                      {packStatus || installingId ? "Installing…" : submitLabel}
                    </motion.button>
                  </div>
                </motion.div>
              </motion.div>
            )}
          </AnimatePresence>,
          document.body
        )}
    </div>
  );
};
