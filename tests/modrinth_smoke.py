"""Exercise per-profile Modrinth actions with a simulated Tauri bridge."""
from playwright.sync_api import expect
from fixtures.browser import browser_page, bundle
from fixtures.select import choose

fixture = """
import React from 'react';
import {LauncherBridge} from './src/lib/bridge';
window.bridge = LauncherBridge;
import {createRoot} from 'react-dom/client';
import {NotificationCenter} from './src/components/NotificationCenter';
import {ModrinthBrowser} from './src/components/ModrinthBrowser';
const profiles = ['Alpha', 'Beta', 'Gamma'].map(id => ({id,name:id,loader:'fabric',mc_version:'26.3'}));
const hit = {project_id:'P7dR8mSH', title:'Fabric API',slug:'fabric-api',categories:['fabric'],
  versions:['26.3'],downloads:1000,description:'Test',author:'Test'};
const current = {name:'renamed.jar.disabled',version:'2',update:null};
const old = {...current,version:'1',update:{hash:'original',id:'v2',label:'2'}};
window.files={Alpha:current,Beta:old};
window.mutations=[];
window.cancelled=[];
window.__TAURI_INTERNALS__={transformCallback:()=>1,invoke: async (cmd,args={})=>{
  if(cmd==='modrinth_details'){
    const {resource,id} = args;
    if(window.failDetails) throw Error('Offline');
    if(resource==='project') return { ...hit, id, project_type:'mod', title:id==='dep'?'Library':hit.title,
      body:'# Overview\\n\\n[Docs](https://example.com) <script>window.injection=true</script><img src=x onerror=alert(1)>',
      license:{id:'MIT'}, loaders:['fabric'],game_versions:['26.3'],followers:5,
      gallery:id==='dep'?[]:[{url:'https://twilight.test/example.png',title:'Demo'}]};
    if(resource==='versions') return [{project_id:id, id:'exact',version_number:'2.0',name:'Stable build',
      loaders:id==='dep'?['forge']:['fabric'],game_versions:['26.3'],date_published:'2026-01-01',version_type:'release',
      changelog:'Fixes',dependencies:id==='dep'?[]:[{dependency_type:'required',project_id:'dep',version_id:'exact'}]}];
  }
  if(cmd==='open_project_link'){window.openedUrl=args.url;return;}
  if(cmd==='modpack_versions') return [{id:'current',label:'Latest'}, {id:'old',label:'Previous'}];
  if(cmd==='install_modpack_new_profile_cmd') {
    window.pack=args;
    return new Promise(resolve=>window.finish=resolve);
  }
  if(cmd==='cancel_modpack'){
    if(window.failCancel) { window.failCancel=false; throw Error('Test cancellation failure'); }
    cancelled.push(args.requestId);
    finish(null);
    return;
  }
  if(cmd==='get_launcher_state') return {profiles};
  const id=args.profileId;
  if(cmd==='search_modrinth_cmd')return {hits:[hit],total_hits:1};
  if(cmd==='modrinth_inventory'){
    if(window.fail)throw Error('Offline');
    if(args.folder!=='mods')return {};
    return files[id]?{[hit.project_id]:files[id]}:{};
  }
  if(cmd==='install_modrinth_to_profile_cmd'||cmd==='apply_content_updates'){
    if(window.replace && !args.request?.approved.length)
      return [{id:'exact',name:'old.jar',version:'2.0',hash:'original'}];
    mutations.push([cmd,args]);
    files[id]=current;
    return cmd==='apply_content_updates'?1:[];
  }
  throw Error(cmd);
}};
const root=createRoot(document.getElementById('root'));
window.show=(id)=>root.render(<><NotificationCenter/><ModrinthBrowser key={id} scopedProfile={profiles.find(p=>p.id===id)||null}
  profiles={profiles} onProfilesChanged={(_,p)=>window.opened=p?.id??null} onToast={()=>{}}/></>);
window.old=old;
show('main');
"""
script = bundle(fixture)
with browser_page() as page:
    page.set_default_timeout(5000)
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.route("https://twilight.test/", lambda route: route.fulfill(content_type="text/html", body='<div id="root"></div>'))
    page.goto("https://twilight.test/")
    page.add_script_tag(content=script)

    def button(name, scope=page):
        return scope.get_by_role("button", name=name, exact=True)

    dialog = page.get_by_role("dialog")
    button("Install").click()
    expect(dialog.get_by_role("button").filter(has_text="Alpha")).to_contain_text("Installed")
    expect(button("Installed", dialog)).to_be_disabled()
    beta = dialog.get_by_role("button").filter(has_text="Beta")
    expect(beta).to_contain_text("Update")
    beta.click()
    button("Update", dialog).click()
    expect(dialog).to_have_count(0)
    assert page.evaluate("mutations[0]") == ["apply_content_updates", {
        "profileId": "Beta", "folder": "mods",
        "selections": [{"id":"v2","name":"renamed.jar.disabled","hash":"original"}]}]
    button("Install").click()
    expect(dialog.get_by_role("button").filter(has_text="Beta")).to_contain_text("Installed")
    dialog.get_by_role("button").filter(has_text="Gamma").click()
    button("Install", dialog).click()
    expect(dialog).to_have_count(0)
    assert page.evaluate("mutations[1][1].profileId") == "Gamma"
    page.evaluate("show('Gamma')")
    expect(button("Installed")).to_be_disabled()
    page.evaluate("files.Beta=old; show('Beta')")
    button("Update").click()
    expect(button("Installed")).to_be_disabled()
    assert page.evaluate("mutations[2]") == ["apply_content_updates", {
        "profileId": "Beta", "folder": "mods",
        "selections": [{"id":"v2","name":"renamed.jar.disabled","hash":"original"}]}]
    page.evaluate("delete files.Alpha; window.fail=true; show('Alpha')")
    expect(button("Retry")).to_be_visible()
    page.evaluate("window.fail=false")
    button("Retry").click()
    button("Install").click()
    expect(button("Installed")).to_be_disabled()
    assert page.evaluate("mutations[3][1].profileId") == "Alpha"
    page.evaluate("show('main')")
    button("Install").click()
    expect(dialog.get_by_role("button").filter(has_text="Alpha")).to_contain_text("Installed")
    button("Close", dialog).click()
    expect(dialog).to_have_count(0)
    button("Modpacks").click()
    button("Install").click()
    picker = dialog.get_by_label("Modpack version")
    choose(page, "Modpack version", "old")
    dialog.get_by_label("Profile name").fill("Custom pack")
    button("Install", dialog).click()
    expect(picker).to_be_disabled()
    expect(dialog.get_by_label("Profile name")).to_be_disabled()
    assert page.evaluate("pack.versionId === 'old' && pack.customName === 'Custom pack'")
    page.evaluate("pack.progress.onmessage({stage:'archive',completed:50,total:100})")
    expect(dialog.get_by_role("progressbar")).to_have_attribute("aria-valuenow", "50")
    page.evaluate("pack.progress.onmessage({stage:'files',completed:3,total:4})")
    expect(dialog.get_by_role("progressbar")).to_have_attribute("aria-valuenow", "75")
    button("Close", dialog).click()
    expect(dialog).to_have_count(0)
    assert page.evaluate("cancelled.length") == 0
    button("Notifications").click()
    expect(page.get_by_text("Verified 3 of 4 files")).to_be_visible()
    button("Cancel").click()
    page.wait_for_function("cancelled[0] === pack.requestId")
    button("Install").click()
    button("Install", dialog).click()
    page.evaluate("window.failCancel=true")
    button("Cancel", dialog).click()
    page.evaluate("pack.progress.onmessage({stage:'preparing',completed:0,total:0})")
    expect(dialog.get_by_text("Cancellation failed. Try again.")).to_be_visible()
    button("Cancel", dialog).click()
    expect(dialog).to_have_count(0)
    assert page.evaluate("cancelled.length === 2 && cancelled[1] === pack.requestId")
    button("Install").click()
    button("Install", dialog).click()
    button("Close", dialog).click()
    expect(dialog).to_have_count(0)
    page.evaluate("finish({id:'created',name:'Test'})")
    page.wait_for_function("window.opened === null")
    # Cancellation before native registration must never start an install.
    assert page.evaluate("""async () => {
        const previous = window.pack;
        const result = await bridge.installModpackNewProfile(
            "pack", "release", "Cancelled", null, AbortSignal.abort(), () => {}, () => {});
        return window.pack === previous && result === null;
    }""")
    page.evaluate("window.failDetails=true; show('Gamma')")
    button("View Fabric API").click()
    expect(page.get_by_role("alert")).to_contain_text("Offline")
    page.evaluate("window.failDetails=false")
    button("Retry").click()
    expect(page.get_by_role("heading", name="Overview")).to_be_visible()
    assert not page.evaluate("window.injection || !!document.querySelector('[onerror]')")
    button("Docs").click()
    assert page.evaluate("window.openedUrl") == "https://example.com"
    button("Gallery").click()
    page.get_by_alt_text("Demo").click()
    button("Close screenshot").click()
    button("Versions").click()
    button("Install 2.0").wait_for()
    choose(page, "channels", "release")
    page.get_by_role("button", name="Stable build").click()
    page.get_by_role("button", name="Library").click()
    expect(button("Gallery")).to_have_count(0)
    expect(page.get_by_role("heading", name="Library")).to_be_visible()
    expect(page.get_by_text("Pinned version", exact=False).last).to_be_visible()
    expect(button("Install pinned version")).to_be_disabled()
    button("Back").click()
    expect(page.get_by_text("Fixes", exact=True)).to_be_visible()
    page.evaluate("window.replace=true")
    before = page.evaluate("mutations.length")
    button("Install 2.0").click()
    expect(dialog).to_contain_text("old.jar")
    button("Cancel", dialog).click()
    assert page.evaluate("mutations.length") == before
    button("Install 2.0").click()
    button("Replace and install").click()
    page.wait_for_function("n => mutations.length > n", arg=before)
    request = page.evaluate("mutations.at(-1)[1].request")
    assert request["versionId"] == "exact" and request["approved"][0]["hash"] == "original"
    button("Back").click()
    expect(button("View Fabric API")).to_be_visible()
    print("PASS project details, safe Markdown, gallery, nested dependency, exact version and replacement approval")
    for category in ["Shaders", "Resource Packs", "Data Packs", "Modpacks"]:
        button(category).click()
        button("View Fabric API").click()
        expect(page.get_by_role("heading", name="Overview")).to_be_visible()
        button("Back").click()
        expect(button(category)).to_have_attribute("aria-pressed", "true")
    page.evaluate("show('main')")
    button("View Fabric API").click()
    button("Versions").click()
    page.get_by_role("button", name="Stable build").click()
    page.get_by_role("button", name="Library").click()
    button("Install pinned version").click()
    expect(dialog.get_by_role("button").filter(has_text="Alpha")).to_be_disabled()
    expect(dialog.get_by_role("button").filter(has_text="Gamma")).to_be_disabled()
    assert not errors, errors
    print("PASS Modrinth profile isolation, installs, disabled mods, updates, removal, retry, modpack release selection, background progress and cancellation")
