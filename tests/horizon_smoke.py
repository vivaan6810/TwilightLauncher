"""Exercise the Rust mod browser against a deliberately delayed desktop bridge."""
import os
import shutil
import subprocess
from playwright.sync_api import expect, sync_playwright

fixture = """
import {createRoot} from "react-dom/client";
import {HorizonPanel} from "./src/components/HorizonPanel";
const root = createRoot(document.querySelector("#root"));
const icon = "https://horizon-rust.github.io/horizon-mods/icons/zoom.png";
const zoom = {id:"zoom", title:"Zoom", summary:"Zoom in", icon, author:"Horizon", categories:["Tools"]};
const fps = {id:"fps", title:"FPS Counter", summary:"Frames", author:"Horizon", categories:["HUD"]};
const pack = hit => ({...hit, file:hit.id+".hmod", source:"horizon", project:hit.id, kind:"mod", enabled:true, switchable:true, mod_type:"WebAssembly", mod_status:"Ready", number:"3.0.3"});
window.entries = [pack(zoom)]; window.resetEntries = () => {window.entries=[pack(zoom)]};
window.calls = [];
window.__TAURI_INTERNALS__ = {transformCallback:()=>1,invoke:async(cmd,{action,value}) => {
  calls.push(action);
  if(action==="installed_preview") {
    if(window.delayPreview) await new Promise(resolve => window.previewReady=resolve);
    return entries.map(({mod_status,switchable,enabled,...preview}) => preview);
  }
  if(action==="installed") {
    if(window.failStatus) throw Error("Status unavailable offline");
    if(!window.ready) await new Promise(resolve => window.release = () => {window.ready=true;resolve()});
    return entries;
  }
  if(["enable","disable","uninstall"].includes(action)) {
    if(value!=="zoom") throw Error("Wrong project");
    entries = action==="uninstall" ? entries.filter(e=>e.project!==value) :
      entries.map(e=>e.project===value?{...e,enabled:action==="enable",mod_status:action==="enable"?"Ready":"Off"}:e);
    return;
  }
  if(action==="search") return value==="fps" ? [fps] : [zoom,fps];
  if(action==="check_update") return false;
  if(action==="install" && value==="fps") {
    entries = [...entries,pack(fps)];
    if(window.partial) throw Error("Partial install");
    return;
  }
  throw Error(action);
}};
window.show = (installed,id="one") => root.render(<HorizonPanel key={id} profile={{id}} content visible
  showInstalled={installed} running={false} accountSignal="" save={async()=>{}}/>);
show(true);
"""
script = subprocess.run(
    ["node_modules/.bin/esbuild", "--bundle", "--loader=jsx", "--loader:.css=empty", "--jsx=automatic"],
    input=fixture, text=True, capture_output=True, check=True,
).stdout

with sync_playwright() as pw:
    browser = pw.chromium.launch(executable_path=os.getenv("CHROME_BIN") or shutil.which("google-chrome"))
    page = browser.new_page()
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.route("https://horizon-rust.github.io/**", lambda route: route.fulfill(
        content_type="image/svg+xml", body='<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><circle r="20"/></svg>'))
    page.set_content('<div id="root"></div>')
    page.add_style_tag(path="src/components/SquishSwitch.css")
    page.add_script_tag(content=script)
    expect(page.get_by_text("Refreshing mod status…")).to_be_visible()
    page.wait_for_function("document.querySelector('li img')?.naturalWidth > 0")
    expect(page.get_by_role("switch")).to_have_count(0)
    expect(page.get_by_role("button", name="Uninstall Zoom")).to_have_count(0)
    page.evaluate("release()")
    expect(page.get_by_text("Ready", exact=True)).to_be_visible()
    page.evaluate("show(false)")
    expect(page.get_by_role("button", name="Installed Zoom").first).to_be_disabled()
    page.wait_for_function("document.querySelector('aside img')?.naturalWidth > 0")
    page.get_by_label("Filter results by category").select_option("HUD")
    expect(page.locator("aside h3")).to_have_text("FPS Counter")
    page.get_by_label("Filter results by category").select_option("")
    page.evaluate("show(true)")
    expect(page.get_by_text("Zoom", exact=True)).to_be_visible()
    page.evaluate("show(false)")
    expect(page.get_by_role("button", name="Installed Zoom").first).to_be_disabled()
    assert page.evaluate("calls") == ["installed_preview", "installed", "search", "check_update"]
    page.get_by_role("button", name="Install FPS Counter").first.click()
    expect(page.get_by_role("button", name="Installed FPS Counter").first).to_be_disabled()
    assert page.evaluate("calls.filter(c => c==='installed').length") == 2
    page.evaluate("window.ready=false; show(false,'two')")
    page.wait_for_function("calls.filter(c => c==='installed').length===3")
    expect(page.locator("aside h3")).to_have_text("Zoom")
    expect(page.get_by_role("button", name="Checking… Zoom").first).to_be_disabled()
    page.evaluate("release()")
    expect(page.get_by_role("button", name="Installed Zoom").first).to_be_disabled()
    # Force a fresh submitted search without a cached installed list.
    page.evaluate("window.failStatus=true; show(false,'three')")
    retry = page.get_by_role("button", name="Retry status Zoom").first
    expect(retry).to_be_enabled()
    page.evaluate("window.failStatus=false; window.ready=false; window.release=null")
    page.get_by_label("Search Horizon").fill("fps")
    page.get_by_role("button", name="Search", exact=True).click()
    expect(page.locator("aside h3")).to_have_text("FPS Counter")
    page.wait_for_function("typeof window.release === 'function'")
    expect(page.get_by_role("button", name="Checking… FPS Counter").first).to_be_disabled()
    page.evaluate("release()")
    expect(page.get_by_role("button", name="Installed FPS Counter").first).to_be_disabled()

    page.evaluate("window.failStatus=true; window.delayPreview=true; show(true,'four')")
    expect(page.get_by_role("status")).to_contain_text("Status unavailable offline")
    page.evaluate("previewReady()")
    expect(page.get_by_text("Zoom", exact=True)).to_be_visible()
    expect(page.get_by_role("status")).to_contain_text("Status unavailable offline")
    page.evaluate("resetEntries(); window.partial=true; show(false)")
    expect(retry).to_be_enabled()
    page.evaluate("window.failStatus=false")
    retry.click()
    page.get_by_role("button", name="Install FPS Counter").first.click()
    expect(page.get_by_role("alert")).to_contain_text("Partial install")
    expect(page.get_by_role("button", name="Installed FPS Counter").first).to_be_disabled()
    assert page.evaluate("calls.filter(c => c==='install').length") == 2
    page.evaluate("window.delayPreview=false; show(true)")
    switch = page.get_by_role("switch", name="Zoom")
    expect(switch).to_be_checked()
    expect(page.get_by_text("WebAssembly").first).to_be_visible()
    switch.click()
    expect(switch).not_to_be_checked()
    expect(page.get_by_text("Off", exact=True)).to_be_visible()
    switch.press("Space")
    expect(switch).to_be_checked()
    page.get_by_role("button", name="Details for Zoom").click()
    expect(page.get_by_text("zoom · zoom.hmod")).to_be_visible()
    uninstall = page.get_by_role("button", name="Uninstall Zoom")
    uninstall.click()
    page.get_by_role("button", name="Cancel").click()
    assert page.evaluate("!calls.includes('uninstall')")
    uninstall.click()
    page.get_by_role("button", name="Confirm uninstall").click()
    expect(page.get_by_role("switch", name="FPS Counter")).to_be_checked()
    expect(switch).to_have_count(0)
    page.evaluate("show(false)")
    expect(page.get_by_role("button", name="Install Zoom").first).to_be_enabled()
    assert page.evaluate("calls.filter(c => c==='uninstall').length") == 1
    assert not errors, errors
    browser.close()
    print("PASS Horizon preview, icons, cached tabs, install refresh, profile isolation, early search, toggles and confirmed removal")
