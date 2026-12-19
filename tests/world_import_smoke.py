"""Check both desktop import destinations with a simulated native picker."""
import os
import shutil
import subprocess
from playwright.sync_api import expect, sync_playwright

fixture = """
import {createRoot} from 'react-dom/client';
import {ProfileWorlds, SavesView} from './src/components/WorldSaves';
const saves = [], worlds = [];
window.__TAURI_INTERNALS__ = {
  invoke: async (cmd,args) => {
    if (cmd === 'profile_worlds') return args.profileId === 'busy' ? [{name:'Active', modified_at:0}] : [...worlds];
    if (cmd === 'list_world_saves') return [...saves];
    if (cmd !== 'import_world') throw Error(cmd);
    if (window.cancelPicker) return null;
    if (args.profileId === null && args.folder) {
      saves.push({id:'demo', world:'Island', profile:'Imported', created_at:0});
      return 'Island';
    }
    if (args.profileId === 'play' && !args.folder) {
      if (window.invalid) throw 'No level.dat found';
      worlds.push({name:'Village', modified_at:0});
      return 'Village';
    }
    throw Error('Unexpected destination or picker');
  }
};
createRoot(document.querySelector('#root')).render(<>
  <section id="saves"><SavesView profiles={[]}/></section>
  <section id="play"><ProfileWorlds profile={{id:'play', name:'Demo', horizon:true}} openMap={name => window.openedMap = name} running={false} returnWorld={{current:null}}/></section>
  <section id="running"><ProfileWorlds profile={{id:'busy', name:'Busy', horizon:true}} running returnWorld={{current:null}}/></section>
</>);
"""
script = subprocess.run(["node_modules/.bin/esbuild", "--bundle", "--loader=jsx", "--jsx=automatic"],
    input=fixture, text=True, capture_output=True, check=True).stdout
with sync_playwright() as pw:
    browser = pw.chromium.launch(executable_path=os.environ.get("CHROME_BIN") or shutil.which("google-chrome"))
    page = browser.new_page()
    page.route("http://localhost/**", lambda route: route.fulfill(content_type="text/html", body='<div id="root"></div>'))
    page.goto("http://localhost/")
    page.add_script_tag(content=script)
    page.set_default_timeout(4000)

    def button(section):
        return page.locator(section).get_by_role("button", name="Import world")

    expect(button("#running")).to_be_disabled()
    button("#saves").click()
    dialog = page.get_by_role("dialog")
    page.evaluate("window.cancelPicker = true")
    dialog.get_by_text("Choose folder").click()
    expect(dialog).to_be_visible()
    expect(page.locator("#saves article")).to_have_count(0)
    page.evaluate("window.cancelPicker = false")
    dialog.get_by_text("Choose folder").click()
    expect(page.locator("#saves article")).to_contain_text("Island")
    expect(dialog).to_have_count(0)

    button("#play").click()
    page.evaluate("window.invalid = true")
    dialog.get_by_text("Choose ZIP").click()
    expect(dialog.get_by_role("alert")).to_contain_text("No level.dat")
    page.evaluate("window.invalid = false")
    dialog.get_by_text("Choose ZIP").click()
    expect(page.locator("#play article")).to_contain_text("Village")
    expect(dialog).to_have_count(0)
    page.locator("#running article").click(button="right")
    expect(page.get_by_role("menuitem", name="Open map")).to_be_disabled()
    expect(page.get_by_role("menuitem", name="Reveal folder")).to_be_enabled()
    page.keyboard.press("Escape")
    row = page.locator("#play article")
    row.click(button="right")
    action = page.get_by_role("menuitem", name="Open map")
    expect(action).to_be_enabled()
    page.keyboard.press("Escape")
    expect(row).to_be_focused()
    page.keyboard.press("Shift+F10")
    expect(action).to_be_focused()
    page.keyboard.press("Enter")
    expect(page.get_by_role("menu")).to_have_count(0)
    assert page.evaluate("window.openedMap") == "Village"
    browser.close()
