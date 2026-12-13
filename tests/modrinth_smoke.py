"""Exercise per-profile Modrinth actions with a simulated Tauri bridge."""
import os
import shutil
import subprocess
from playwright.sync_api import expect, sync_playwright

fixture = """
import React from 'react';
import {createRoot} from 'react-dom/client';
import {ModrinthBrowser} from './src/components/ModrinthBrowser';
const profiles = ['Alpha', 'Beta', 'Gamma'].map(id => ({id,name:id,loader:'fabric',mc_version:'26.3'}));
const hit = {project_id:'P7dR8mSH', title:'Fabric API',slug:'fabric-api',categories:['fabric'],
  versions:['26.3'],downloads:1000,description:'Test',author:'Test'};
const current = {name:'renamed.jar.disabled',version:'2',update:null};
const old = {...current,version:'1',update:{hash:'original',id:'v2',label:'2'}};
window.files={Alpha:current,Beta:old};
window.mutations=[];
window.__TAURI_INTERNALS__={invoke: async (cmd,args)=>{
  const id=args.profileId;
  if(cmd==='search_modrinth_cmd')return {hits:[hit],total_hits:1};
  if(cmd==='modrinth_inventory'){
    if(window.fail)throw Error('Offline');
    if(args.folder!=='mods')return {};
    return files[id]?{[hit.project_id]:files[id]}:{};
  }
  if(cmd==='install_modrinth_to_profile_cmd'||cmd==='apply_content_updates'){
    mutations.push([cmd,args]);
    files[id]=current;
    return cmd==='apply_content_updates'?1:['fabric-api.jar'];
  }
  throw Error(cmd);
}};
const root=createRoot(document.getElementById('root'));
window.show=(id)=>root.render(<ModrinthBrowser key={id} scopedProfile={profiles.find(p=>p.id===id)||null}
  profiles={profiles} onProfilesChanged={()=>{}} onToast={()=>{}}/>);
window.old=old;
show('main');
"""
script = subprocess.run(["node_modules/.bin/esbuild", "--bundle", "--loader=jsx", "--jsx=automatic"],
    input=fixture, text=True, capture_output=True, check=True).stdout

with sync_playwright() as pw:
    browser = pw.chromium.launch(executable_path=os.environ.get("CHROME_BIN") or shutil.which("google-chrome"))
    page = browser.new_page()
    page.set_default_timeout(5000)
    page.set_content('<div id="root"></div>')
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
    browser.close()
    print("PASS Modrinth profile isolation, installs, disabled mods, updates, removal and retry")
