"""Exercise the profile header without launching a real file manager."""
from playwright.sync_api import expect
from fixtures.browser import browser_page, bundle
from fixtures.select import choose

fixture = """
import {StartScreen} from './src/components/StartScreen';
import {LauncherBridge} from './src/lib/bridge';
import {createRoot} from 'react-dom/client';
import {ProfileWorkspace} from './src/components/ProfileWorkspace';
const root = createRoot(document.querySelector('#root'));
window.calls = [];
window.__TAURI_INTERNALS__ = {invoke: async (command, args) => {
  if (command === 'recoverable_folders') return ['Minecraft 26.3', 'Spare'];
  if (command === 'reconnect_profile') { window.reconnected = args; return [args.profile]; }
  if (command === 'open_profile_directory') {
    calls.push(args);
    if (window.fail) throw 'Profile not found';
  }
  return [];
}};
window.showProfile = (id, horizon) => root.render(
  <ProfileWorkspace profile={{id, name:'My World', loader:'none', icon:'cube', horizon}}
    mcVersions={[]} allProfiles={[]} logLines={[]} initialTab="worlds" returnWorld={{current:null}} running={horizon}
    onToast={message => window.toast = message}/>
);
window.showLibrary = () => root.render(
  <StartScreen profiles={[]} phases={{}} mcVersions={[{id:'26.3',type:'release'}]}
    onCreateProfile={(p, folder) => LauncherBridge.upsertProfile(p, folder)}/>
);
showProfile('java-id', false);
"""
script = bundle(fixture)
with browser_page() as page:
    page.set_default_timeout(4000)
    page.route("http://localhost/**", lambda route: route.fulfill(content_type="text/html", body='<div id="root"></div>'))
    page.goto("http://localhost/")
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.add_script_tag(content=script)
    folder = page.get_by_role("button", name="Open profile folder")
    folder.click()
    page.evaluate("showProfile('rust-id', true)")
    expect(page.get_by_text("Rust Edition", exact=True)).to_be_visible()
    folder.press("Enter")
    assert page.evaluate("calls") == [{"profileId": "java-id"}, {"profileId": "rust-id"}]
    page.evaluate("window.fail = true")
    folder.click()
    page.wait_for_function("window.toast === 'Profile not found'")
    expect(page.get_by_role("button", name="Profile settings")).to_have_attribute("aria-pressed", "false")
    page.evaluate("showLibrary()")
    page.get_by_role("button", name="Dismiss Minecraft 26.3").click()
    expect(page.get_by_role("button", name="Reconnect Minecraft 26.3")).to_have_count(0)
    page.reload()
    page.add_script_tag(content=script)
    page.evaluate("showLibrary()")
    expect(page.get_by_role("button", name="Reconnect Spare")).to_be_visible()
    expect(page.get_by_role("button", name="Reconnect Minecraft 26.3")).to_have_count(0)
    page.get_by_text("Dismissed folders (1)").click()
    page.get_by_role("button", name="Show Minecraft 26.3").click()
    page.evaluate("() => { Storage.prototype.setItem = () => { throw Error('quota') } }")
    page.get_by_role("button", name="Dismiss Spare").click()
    expect(page.get_by_role("alert")).to_contain_text("Could not save")
    expect(page.get_by_role("button", name="Reconnect Spare")).to_be_visible()
    page.get_by_role("button", name="Reconnect Minecraft 26.3").click()
    reconnect = page.get_by_role("button", name="Reconnect", exact=True)
    expect(reconnect).to_be_disabled()
    choose(page, "Minecraft version", "26.3")
    expect(reconnect).to_be_disabled()
    page.get_by_text("Fabric", exact=True).click()
    reconnect.click()
    page.wait_for_function("window.reconnected")
    result = page.evaluate("window.reconnected")
    assert result["folder"] == "Minecraft 26.3"
    assert result["profile"]["loader"] == "fabric"
    assert result["profile"]["mc_version"] == "26.3"
    assert not errors, errors
    print("PASS profile folder shortcut, keyboard activation failure feedback and folder reconnection")
