"""Exercise mod diagnosis across game launches and schematic gating."""
from playwright.sync_api import expect
from fixtures.browser import browser_page, bundle

script = bundle("""
import React from "react";
import {createRoot} from "react-dom/client";
import {ModDiagnostics} from "./src/components/ModTools";
import {ProfileContent} from "./src/components/ProfileContent";
import {nextTrial} from "./src/lib/modTrials";
const mods = ["litematica","malilib","other","other"].map((id,i)=>({
  file:i+".jar",ids:[id],versions:[String(i)],requires:i?[]:["malilib"],provides:[]
}));
window.nextTrial = nextTrial;
window.mods = mods;
window.tests = [];
let files = mods.map(m=>m.file);
let builds = [];
window.__TAURI_INTERNALS__ = {invoke:async(cmd,args)=>{
  const fingerprint = files.join(",");
  if(cmd==="inspect_mods") return {mods:mods.filter(m=>files.includes(m.file)), fingerprint};
  if(cmd==="explorer_list_dir") return files.map(name=>({name,relative_path:name,size_bytes:1024}));
  if(cmd==="content_fingerprint") return fingerprint;
  if(cmd==="check_content_updates") return {rows:{},fingerprint};
  if(cmd==="edit_content") {
    files=files.map(f=>args.names.includes(f)?f+".disabled":f);
    return;
  }
  if(cmd==="manage_schematics"){
    if(args.provider!=="0.jar") throw Error("wrong provider");
    if(args.action.import) builds.push(args.action.import.name);
    if(args.action.delete) builds=builds.filter(b=>b!==args.action.delete);
    return [...builds];
  }
  throw Error(cmd);
}};
function Fixture(){
  const [running, setRunning]=React.useState(false);
  const [repair, setRepair]=React.useState(false);
  return <><button onClick={()=>setRepair(!repair)}>Repair</button>
    {repair ? <ModDiagnostics running={running} id="sample" launch={async trial=>{
    window.tests.push(trial);
    setRunning(true);
    await new Promise(resolve=>setTimeout(resolve,60));
    setRunning(false);
    return true;
  }}/> : <ProfileContent running={running} profile={{id:"sample",name:"test",loader:"fabric"}}/>}</>;
}
createRoot(document.body).render(<Fixture/>);
""")
with browser_page() as page:
    page.set_default_timeout(5000)
    page.set_content("<body></body>")
    page.add_script_tag(content=script)

    def button(label):
        return page.get_by_role("button", name=label, exact=True)

    expect(page.get_by_text("Duplicate mod · other")).to_be_visible()
    button("Disable").first.click()
    expect(button("Start the process")).to_have_count(0)
    button("Schematics").click()
    expect(page.get_by_text("No schematics yet.")).to_be_visible()
    page.locator('input[type=file]').set_input_files(
        {"name": "House.litematic", "mimeType": "application/octet-stream", "buffer": b"test"})
    expect(page.get_by_text("House.litematic")).to_be_visible()
    button("Delete").click()
    button("Confirm deletion").click()
    expect(page.get_by_text("No schematics yet.")).to_be_visible()
    button("Repair").click()
    button("Start the process").click()
    button("Launch test").click()
    button("No, it worked").click()
    button("Launch test").click()
    button("Yes, reproduced").click()
    expect(page.get_by_text("Suspect mods and required dependencies · 3.jar")).to_be_visible()
    assert page.evaluate("tests.map(t=>t.exclude)") == [["0.jar","1.jar","3.jar"],["0.jar","1.jar"]]
    button("Undo answer").click()
    button("End search").click()
    button("Repair").click()
    page.get_by_role("switch").first.click()
    expect(button("Schematics")).to_have_count(0)
    assert page.evaluate("""() => {
      const answers = [];
      for(let i=0;i<30;i++){
        const {suspects,exclude}=nextTrial(mods,answers);
        if(!exclude) return suspects.map(m=>m.file);
        if(exclude.includes("1.jar") && !exclude.includes("0.jar")) throw Error("dependency dropped");
        answers.push({exclude,reproduced:!exclude.includes("0.jar") && !exclude.includes("3.jar")});
      }
      throw Error("search did not finish");
    }""") == ["0.jar","1.jar","3.jar"]
    print("PASS duplicate toggle, Litematica gating, import/delete, guided trials and dependency closure")
