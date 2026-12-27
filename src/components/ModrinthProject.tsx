import { useEffect, useRef, useState } from "react";
import { marked } from "marked";
import DOMPurify from "dompurify";
import { ArrowLeft, ChevronRight, Download, ExternalLink, Heart, X } from "lucide-react";
import { LauncherBridge } from "../lib/bridge";
import type { ModrinthSearchHit as Hit, Profile } from "../types/launcher";
import { Select } from "./Select";

interface Image { url: string; title?: string; description?: string }
interface Project {
  id: string; slug: string; project_type: string; title: string; description: string;
  body: string; icon_url: string | null; categories: string[]; loaders: string[];
  game_versions: string[]; downloads: number; followers: number; gallery: Image[];
  client_side: string; server_side: string; license: { name: string; id: string; url?: string };
  source_url?: string; issues_url?: string; wiki_url?: string; discord_url?: string;
}
interface Dependency {
  dependency_type: string; project_id?: string; version_id?: string; file_name?: string;
}
interface Version {
  id: string; project_id: string; name: string; version_number: string; version_type: string;
  loaders: string[]; game_versions: string[]; date_published: string; changelog?: string;
  dependencies: Dependency[];
}
interface Props {
  hit: Hit; profile: Profile | null; action: { label: string; disabled?: boolean; hint?: string };
  busy: boolean; back: () => void; visit: (hit: Hit, pin?: string) => void; pin?: string;
  install: (hit: Hit, version?: string) => void;
}

const control = "px-3 py-2 rounded-xl bg-elevated hover:bg-accent/15 text-xs disabled:opacity-50";
const primary = "px-4 py-2 rounded-xl bg-fg text-bg text-xs font-semibold disabled:opacity-50";
const details = LauncherBridge.projectDetails;

function Link({ url, children }: { url?: string; children: React.ReactNode }) {
  const [failed, setFailed] = useState(false);
  if (!url?.startsWith("https://")) return <>{children}</>;
  return <button type="button" title={url} className="text-fg text-sm font-medium hover:underline break-words"
    onClick={() => {
      void LauncherBridge.openProjectLink(url).catch(() => setFailed(true));
    }}>{children}{failed && " (could not open)"}</button>;
}

// Restrict both Markdown and inline HTML to static content. Links leave the webview.
function Body({ text }: { text: string }) {
  const content = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let html: string;
    try { html = marked.parse(text, { async: false }); }
    catch { content.current?.replaceChildren(text); return; }
    const fragment = DOMPurify.sanitize(html, {
      RETURN_DOM_FRAGMENT: true,
      ALLOWED_TAGS: ["p","br","hr","a","img","h1","h2","h3","h4","h5","h6","ul","ol","li","em","i",
        "strong","b","del","code","pre","blockquote","table","thead","tbody","th","td","tr","details","summary"],
      ALLOWED_ATTR: ["src","href","alt","title"],
      ALLOW_DATA_ATTR: false,
      ALLOW_ARIA_ATTR: false,
    });
    if (!fragment) { content.current?.replaceChildren(text); return; }
    for (const image of fragment.querySelectorAll("img")) {
      if (!image.getAttribute("src")?.startsWith("https://")) image.remove();
      else { image.referrerPolicy = "no-referrer"; image.loading = "lazy"; }
    }
    for (const anchor of fragment.querySelectorAll("a")) {
      const url = anchor.getAttribute("href");
      anchor.removeAttribute("href");
      if (!url?.startsWith("https://")) continue;
      const button = document.createElement("button");
      button.type = "button";
      button.className = "text-accent hover:underline";
      button.title = url;
      button.append(...anchor.childNodes);
      button.onclick = () => void LauncherBridge.openProjectLink(url).catch(() => { button.textContent = "Could not open link"; });
      anchor.replaceWith(button);
    }
    content.current?.replaceChildren(fragment);
  }, [text]);
  return <div ref={content} className="space-y-3 text-sm leading-relaxed break-words overflow-x-auto
    [&_h1]:text-2xl [&_h2]:text-xl [&_h3]:text-lg [&_ul]:list-disc [&_ol]:list-decimal
    [&_li]:ml-5 [&_pre]:overflow-auto [&_pre]:bg-bg [&_pre]:p-3 [&_blockquote]:text-muted
    [&_td]:p-2 [&_th]:p-2 [&_td]:border [&_td]:border-border [&_img]:rounded-xl"/>;
}

function Requirement({ dep, visit }: { dep: Dependency; visit: Props["visit"] }) {
  const [project, setProject] = useState<Project>();
  const [error, setError] = useState(false);
  const { project_id: id, version_id: pin } = dep;
  useEffect(() => {
    let active = true;
    async function lookup() {
      const projectId = id || (pin && (await details<Version>("version", pin)).project_id);
      if (!projectId) return;
      const data = await details<Project>("project", projectId);
      if (active) setProject(data);
    }
    void lookup().catch(() => { if (active) setError(true); });
    return () => { active = false; };
  }, [id, pin]);
  return <button type="button" className="flex w-full items-center justify-between gap-2 text-left text-xs py-2 hover:text-accent"
    disabled={!project} onClick={() => project && visit({
      title: project.title, description: project.description, downloads: project.downloads,
      slug: project.slug, icon_url: project.icon_url, project_type: project.project_type,
      project_id: project.id, author: "", latest_version: null,
      versions: project.game_versions, categories: [...project.loaders, ...project.categories],
    }, pin)}>
    {project?.icon_url && <img loading="lazy" className="size-6 rounded-md" alt="" src={project.icon_url}/>}
    <span className="min-w-0 flex-1 break-words">{project?.title ?? dep.file_name ?? id ?? pin ?? "Unknown file"}{error && " · unavailable"}</span>
    <span className="flex items-center gap-2 text-muted capitalize">{dep.dependency_type}{pin && " · pinned"}{project && <ChevronRight size={14}/>}</span>
  </button>;
}

// Large packs can contain hundreds of entries. Resolve only visible rows.
function Dependencies({list, visit}: {list: Dependency[]; visit: Props["visit"]}) {
  const [limit, setLimit] = useState(8);
  return <section>
    <h3 className="font-semibold text-sm">Dependencies</h3>
    {list.slice(0,limit).map((dep,i) => <Requirement key={i} dep={dep} visit={visit}/>)}
    {list.length > limit && <button className={control} onClick={() => setLimit(limit+8)}>Show more dependencies</button>}
  </section>;
}

function supports(hit: Hit, profile: Profile | null, v: Version) {
  return !profile || hit.project_type === "modpack" || (v.game_versions.includes(profile.mc_version)
    && (hit.project_type !== "mod" || v.loaders.includes(profile.loader)));
}

function versionHit(hit: Hit, v: Version) {
  return {...hit, versions: v.game_versions, categories: v.loaders};
}

function Versions({ hit, profile, busy, install, pin, versions, error, retry, select }: Props & {
  versions?: Version[]; error: string; retry: () => void; select: (version?: Version) => void;
}) {
  const [game, setGame] = useState(pin ? "" : profile?.mc_version ?? "");
  const [loader, setLoader] = useState(pin || hit.project_type !== "mod" || profile?.loader === "none" ? "" : profile?.loader ?? "");
  const [channel, setChannel] = useState("");
  const [expanded, setExpanded] = useState(pin ?? "");
  if (error) return <button className={control} onClick={retry}>{error} · Retry</button>;
  if (!versions) return <p role="status">Loading versions…</p>;
  const filter = (label: string, values: string[], value: string, change: (v: string) => void) =>
    <Select label={label} className={control} value={value} onChange={change}
      items={[{value:"", label:"All " + label}, ...Array.from(new Set(values), v => ({value:v,label:v}))]} />;
  const visible = versions.filter(v => (!game || v.game_versions.includes(game)) &&
    (!loader || v.loaders.includes(loader)) && (!channel || v.version_type === channel));
  return <section className="space-y-3">
    <div className="flex flex-wrap gap-2">
      {filter("Minecraft versions", versions.flatMap(v => v.game_versions), game, setGame)}
      {filter("loaders", versions.flatMap(v => v.loaders), loader, setLoader)}
      {filter("channels", versions.map(v => v.version_type), channel, setChannel)}
    </div>
    {pin && !versions.some(v => v.id === pin) && <p role="alert">The pinned version is unavailable.</p>}
    {!visible.length && <p className="text-sm text-muted">No versions match these filters.</p>}
    {visible.map(v => {
      const compatible = supports(hit, profile, v);
      return <article key={v.id} className="bg-surface border border-border p-4 rounded-2xl">
        <div className="flex gap-3 items-center">
          <button type="button" aria-expanded={expanded === v.id} className="flex-1 text-left min-w-0"
            onClick={() => { select(expanded === v.id ? undefined : v); setExpanded(expanded === v.id ? "" : v.id); }}>
            <span className="block text-sm font-semibold break-words">{v.name} {v.id === pin && "· Pinned version"}</span>
            <span className="block text-xs text-muted mt-1">{v.version_type} · {v.loaders.join(", ")} · {v.date_published.slice(0,10)}</span>
            <span className="block truncate text-xs text-muted" title={v.game_versions.join(", ")}>{v.game_versions.join(", ")}</span>
          </button>
          <button type="button" className={primary} disabled={busy || !compatible}
            onClick={() => install(versionHit(hit, v), v.id)}>
            {compatible ? "Install " + v.version_number : "Incompatible"}
          </button>
        </div>
        {expanded === v.id && <div className="border-t border-border mt-4 pt-4 space-y-3">

          <h3 className="font-semibold text-sm">Changelog</h3>
          <Body text={v.changelog || "No changelog provided."}/>
        </div>}
      </article>;
    })}
  </section>;
}

export default function ModrinthProject(props: Props) {
  const {hit, back, action, install, busy, pin} = props;
  const [versions, setVersions] = useState<Version[]>();
  const [versionError, setVersionError] = useState("");
  const [selected, setSelected] = useState<Version>();
  const pinned = pin ? versions?.find(v => v.id === pin) : undefined;
  const release = selected ?? (pin ? pinned : versions?.find(v => supports(hit, props.profile, v)));
  const [tab, setTab] = useState(pin ? "Versions" : "Description");
  const [project, setProject] = useState<Project>();
  const [retry, setRetry] = useState(0);
  const [error, setError] = useState("");
  const [image, setImage] = useState<Image>();
  useEffect(() => {
    let active = true;
    setError("");
    details<Project>("project", hit.project_id).then(p => {
      if (p.id !== hit.project_id) throw new Error("Unexpected Modrinth project.");
      if (active) setProject(p);
    }).catch(e => { if (active) setError(String(e)); });
    return () => { active = false; };
  }, [hit.project_id, retry]);
  useEffect(() => {
    let active = true;
    setVersionError("");
    void details<Version[]>("versions", hit.project_id).then(rows => {
      if (active) setVersions(rows.filter(v => v.project_id === hit.project_id)
        .sort((a,b) => Number(b.id === pin) - Number(a.id === pin) || b.date_published.localeCompare(a.date_published)));
    }).catch(e => { if (active) setVersionError(String(e)); });
    return () => { active = false; };
  }, [hit.project_id, pin, retry]);
  const links = project && Object.entries({
    Modrinth: "https://modrinth.com/" + project.project_type + "/" + project.slug,
    Source:project.source_url, Issues:project.issues_url, Wiki:project.wiki_url, Discord:project.discord_url,
  });
  return <div className="space-y-5">
    <button className="flex gap-2 items-center text-sm text-muted hover:text-fg" onClick={back}>
      <ArrowLeft size={16}/> Back</button>
    <header className="flex flex-wrap items-center gap-4">
      {hit.icon_url && <img className="rounded-2xl size-16" alt="" src={hit.icon_url}/>}
      <div className="flex-1 min-w-40"><h2 className="launcher-heading text-2xl break-words">{hit.title}</h2>
        <div className="flex flex-wrap gap-2 items-center text-xs text-muted">
          {hit.author} <Download size={13}/>{hit.downloads.toLocaleString()}
          {project && <><Heart size={13}/>{project.followers.toLocaleString()}</>}
        </div>
      </div>
      <button className={primary} disabled={busy || (pin ? !pinned || !supports(hit, props.profile, pinned) : action.disabled)} title={action.hint}
        onClick={() => install(pinned ? versionHit(hit, pinned) : hit, pin)}>{pin ? "Install pinned version" : action.label}</button>
    </header>
    <p className="max-w-prose rounded-xl bg-surface/90 p-3 text-sm leading-relaxed text-fg">{hit.description}</p>
    {error && <p role="alert">{error} <button className={control} onClick={() => setRetry(n=>n+1)}>Retry</button></p>}
    {!error && !project && <p role="status">Loading project…</p>}
    {project && <div className="grid gap-6 md:grid-cols-[minmax(0,1fr)_16rem]">
      <div className="space-y-4 min-w-0">
        <nav className="flex flex-wrap gap-2" aria-label="Project sections">
          {["Description","Versions",...(project.gallery.length ? ["Gallery"] : [])].map(name =>
            <button key={name} aria-pressed={tab===name} className={control+" aria-pressed:bg-fg aria-pressed:text-bg"}
              onClick={() => setTab(name)}>{name}</button>)}
        </nav>
        {tab==="Description" && <Body text={project.body || hit.description}/>}
        {tab==="Versions" && <Versions {...props} versions={versions} select={setSelected} error={versionError} retry={() => setRetry(n => n+1)}/>}
        {tab==="Gallery" && <div className="grid sm:grid-cols-2 gap-3">
          {project.gallery.map(img => <button key={img.url} className="text-left text-xs" onClick={() => setImage(img)}>
            <img className="rounded-xl mb-2 aspect-video w-full object-cover" loading="lazy" src={img.url} alt={img.title || "View screenshot"}/>
            {img.description}</button>)}
          {image && <dialog ref={el => { if (el && !el.open) el.showModal(); }} onClose={() => setImage(undefined)}
            className="m-auto rounded-2xl p-4 bg-surface text-fg backdrop:bg-black/80 max-w-[95vw]">
            <button autoFocus aria-label="Close screenshot" onClick={() => setImage(undefined)}><X/></button>
            <img className="max-h-[80vh] object-contain" src={image.url} alt={image.title || ""}/>
            <p className="text-sm">{image.description}</p>
          </dialog>}
        </div>}
      </div>
      <aside className="space-y-3 self-start rounded-2xl bg-surface p-4 text-xs text-muted break-words">
        <h3 className="text-fg font-semibold">Compatibility</h3>
        <p>{project.loaders.join(", ")}</p>
        <ul className="flex max-h-40 flex-wrap gap-1.5 overflow-auto" aria-label="Supported Minecraft versions">
          {[...new Set(project.game_versions)].reverse().map(game => <li key={game} className="rounded-md bg-elevated px-2 py-1 text-fg">{game}</li>)}
        </ul>
        <p>Client · {project.client_side}<br/>Server · {project.server_side}</p>
        <h3 className="text-fg font-semibold">License</h3>
        <Link url={project.license.url}>{project.license.name || project.license.id}</Link>
        <div className="flex flex-wrap gap-2">{project.categories.map(c => <span className="bg-elevated px-2 py-1 rounded-md" key={c}>{c}</span>)}</div>
        {!!release?.dependencies.length && <div className="border-y border-border py-3">
          <p className="mb-1 break-all text-xs">{release.version_number}</p>
          <Dependencies key={release.id} list={release.dependencies} visit={props.visit}/>
        </div>}
        {links?.map(([name,url]) => url && <div key={name}><Link url={url}>{name} <ExternalLink className="inline" size={15}/></Link></div>)}
      </aside>
    </div>}
  </div>;
}
