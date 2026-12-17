"""World actions in the production preview. No native terrain provider in web mode."""
import os
import shutil
import threading
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from playwright.sync_api import expect, sync_playwright

server = ThreadingHTTPServer(('127.0.0.1', 0), partial(SimpleHTTPRequestHandler, directory='dist'))
threading.Thread(target=server.serve_forever, daemon=True).start()
with sync_playwright() as p:
    b = p.chromium.launch(executable_path=os.environ.get('CHROME_BIN') or shutil.which('google-chrome'), args=['--no-sandbox'])
    page = b.new_page(viewport={"width":960, "height":640})
    page.goto(f'http://127.0.0.1:{server.server_port}')
    page.wait_for_function("localStorage.getItem('twilight_launcher_web_state_v1')")
    page.evaluate("""() => {
    const key = "twilight_launcher_web_state_v1", state = JSON.parse(localStorage.getItem(key));
    state.accounts = [{id:'Ada', username:'Ada', uuid:'Ada', active:true, account_type:'offline', official_capes:[]}];
    state.profiles = [{id:'Maps',name:'Maps',mc_version:'1.21.4',loader:'none',icon:'cube',last_played:null,custom_jvm_args:[],allocated_ram_mb:4096}];
    localStorage.setItem(key, JSON.stringify(state));
    const modifiedAt='2026-01-01T00:00:00Z';
    localStorage.setItem("twilight_launcher_web_vfs_v1", JSON.stringify({Maps:{
        saves:{isDir:true,size:0,modifiedAt},
        'saves/Oak Hollow':{isDir:true,size:0,modifiedAt},
        'saves/Oak Hollow/level.dat':{isDir:false,size:10,modifiedAt,binary:''}
    }}));
    }""")
    page.reload()
    page.get_by_role("button",name="Profiles",exact=True).click()
    page.get_by_role("button",name="Maps",exact=True).first.click()
    page.get_by_role("button",name="Worlds",exact=True).click()
    row=page.get_by_role('article').filter(has_text='Oak Hollow')
    row.click()
    menu=page.get_by_role("menu",name="World actions")
    expect(menu).to_have_count(0)
    row.click(button='right')
    items=menu.get_by_role("menuitem")
    expect(items).to_have_count(4)
    expect(items.first).to_be_focused()
    expect(items.first).to_be_disabled()
    expect(menu).to_contain_text("The map needs the desktop app")
    page.keyboard.press("End")
    expect(items.last).to_be_focused()
    page.keyboard.press("Tab")
    expect(items.first).to_be_focused()
    page.keyboard.press("Escape")
    expect(row).to_be_focused()
    page.keyboard.press("Shift+F10")
    expect(menu).to_have_attribute("data-keyboard", "true")
    assert menu.evaluate("m => getComputedStyle(m).animationName") == "none"
    page.keyboard.press("Escape")
    page.keyboard.press("ContextMenu")
    expect(items.first).to_be_focused()
    page.keyboard.press("ArrowUp")
    page.keyboard.press("Enter")
    expect(page.get_by_role("alertdialog")).to_be_visible()
    page.get_by_role("button",name="Cancel",exact=True).click()
    expect(row).to_be_visible()
    b.close()
server.shutdown()
