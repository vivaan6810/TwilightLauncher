"""Run after npm install. Exercise Content with a simulated desktop bridge."""
import os
import shutil
import subprocess
from playwright.sync_api import expect, sync_playwright

fixture = """
import React from "react";
import {createRoot} from "react-dom/client";
import {ProfileContent} from "./src/components/ProfileContent";
let mods = ["first.jar", "second.jar"];
window.calls = [];
const choice = {id:"new", label:"2.0", channel:"release", hash:"original"};
window.__TAURI_INTERNALS__ = {invoke: async (cmd, args) => {
  window.calls.push([cmd,args]);
  if (cmd === "list_profile_worlds_cmd") return ["Home"];
  if (cmd === "explorer_list_dir") return (args.relativeDir === "mods" ? mods : ["pack.zip"])
    .map(name => ({name,relative_path:name,size_bytes:2048}));
  if (cmd === "edit_content") {
    mods = mods.flatMap(name => !args.names.includes(name) ? [name] :
      args.action === "remove" ? [] : [args.action === "disable" ? name+".disabled" :
        name.endsWith(".disabled") ? name.slice(0,-9) : name]);
    return;
  }
  if (cmd === "content_versions") return [choice];
  if (cmd === "content_fingerprint") return (args.folder === "mods" ? mods : ["pack.zip"]).join(",");
  if (cmd === "check_content_updates") {
    const files = args.folder === "mods" ? mods : ["pack.zip"];
    return {rows: Object.fromEntries(files.map(name =>
      [name, {title:"Fabric API " + name,icon:"https://cdn.modrinth.com/icon.png",version:"1.0",update:choice}])), fingerprint: files.join(",")};
  }
  if (cmd === "apply_content_updates") return args.selections.length;
  throw Error(cmd);
}};
createRoot(document.body).render(<ProfileContent notify={text => window.notice = text} profile={{name:"Test",id:"profile",loader:"fabric",linked_modpack_id:"pack"}} />);
"""
script = subprocess.run(
    ["node_modules/.bin/esbuild", "--bundle", "--loader=jsx", "--jsx=automatic"],
    input=fixture, text=True, capture_output=True, check=True,
).stdout

with sync_playwright() as pw:
    browser = pw.chromium.launch(executable_path=os.environ.get("CHROME_BIN") or shutil.which("google-chrome"))
    page = browser.new_page()
    page.set_default_timeout(4000)
    page.set_content("<body></body>")
    page.add_script_tag(content=script)

    def click(label):
        page.get_by_role("button", name=label, exact=True).click()

    def updates():
        return page.evaluate("calls.filter(([cmd]) => cmd==='apply_content_updates').map(c=>c[1])")

    expect(page.get_by_text("Browse modpack versions")).to_be_visible()
    expect(page.get_by_text("Fabric API first.jar", exact=True)).to_be_visible()
    expect(page.locator('img[src="https://cdn.modrinth.com/icon.png"]')).to_have_count(2)
    expect(page.get_by_text("1.0", exact=True).first).to_be_visible()
    assert page.evaluate("calls.filter(([cmd])=>cmd==='check_content_updates').length") == 1
    assert not updates()
    page.get_by_role("switch").first.click()
    expect(page.get_by_text("Disabled", exact=True)).to_be_visible()
    page.get_by_label("Select all files").check()
    click("Enable")
    click("Check for updates")
    click("Update All (2)")
    click("Confirm")
    expect(page.get_by_text("Updated 2 files.")).to_be_visible()
    assert page.evaluate("window.notice") == "Test · Updated 2 files."
    assert sorted(s["name"] for s in updates()[0]["selections"]) == ["first.jar", "second.jar"]
    click("Change version of first.jar")
    page.get_by_label("Compatible version").select_option("new")
    click("Confirm")
    expect(page.get_by_text("Updated 1 file.")).to_be_visible()
    assert updates()[1]["selections"][0]["name"] == "first.jar"
    click("Delete first.jar")
    click("Cancel")
    expect(page.get_by_label("Select first.jar")).to_be_visible()
    click("Data packs")
    page.get_by_label("World for data packs").select_option("Home")
    click("Update pack.zip")
    click("Confirm")
    expect(page.get_by_text("Updated 1 file.")).to_be_visible()
    assert updates()[2]["folder"] == "saves/Home/datapacks"
    browser.close()
    print("PASS linked content, toggles, batch, version selection, delete cancellation and world scope")
