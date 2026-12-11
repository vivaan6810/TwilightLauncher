"""Exercise the built launcher preview with a fresh, isolated browser profile."""
import os
import shutil
import threading
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from playwright.sync_api import expect, sync_playwright
handler = partial(SimpleHTTPRequestHandler, directory='dist')
server = ThreadingHTTPServer(('127.0.0.1', 0), handler)
threading.Thread(target=server.serve_forever, daemon=True).start()
with sync_playwright() as p:
    b = p.chromium.launch(executable_path=os.environ.get('CHROME_BIN') or shutil.which('google-chrome'), args=['--no-sandbox'])
    page = b.new_page()
    page.goto(f'http://127.0.0.1:{server.server_port}')
    page.wait_for_function("localStorage.getItem('twilight_launcher_web_state_v1')")
    page.evaluate("""() => {
 const key='twilight_launcher_web_state_v1', s=JSON.parse(localStorage.getItem(key));
 s.accounts=['TestOne','TestTwo'].map((username,i)=>({id:username,username,uuid:username,active:i===0,account_type:'offline',official_capes:[]}));
 s.profiles=['Fresh','Played'].map((name,i)=>({id:name,name,mc_version:'1.21.4',loader:'none',icon:'cube',last_played:i?'2026-01-01':null,custom_jvm_args:[],allocated_ram_mb:4096}));
 localStorage.setItem(key, JSON.stringify(s));
 }""")
    page.reload()
    picker = page.get_by_role('button', name='Choose Minecraft account')
    picker.click()
    page.get_by_role('button', name='TestTwo').click()
    expect(picker).to_contain_text('TestTwo')
    expect(page.get_by_text('New Instance', exact=True)).to_have_count(1)
    page.get_by_role('button', name='Select profiles').click()
    page.get_by_label('Select Fresh', exact=True).check()
    page.get_by_role('button', name='Favorite', exact=True).click()
    page.get_by_label('Library view').select_option('favorites')
    expect(page.get_by_role('heading', name='Fresh')).to_have_count(1)
    expect(page.get_by_role('heading', name='Played')).to_have_count(0)
    page.get_by_label('Select Fresh', exact=True).check()
    page.get_by_label('Group name').fill('Survival')
    page.get_by_role('button', name='Move to group').click()
    page.get_by_label('Library view').select_option('group:Survival')
    page.get_by_label('Select Fresh', exact=True).check()
    page.get_by_role('button', name='Hide', exact=True).click()
    page.get_by_label('Library view').select_option('hidden')
    expect(page.get_by_role('heading', name='Fresh')).to_have_count(1)
    page.reload()
    page.get_by_label('Library view').select_option('hidden')
    expect(page.get_by_role('heading', name='Fresh')).to_have_count(1)
    page.get_by_role('button', name='Select profiles').click()
    page.get_by_label('Select Fresh', exact=True).check()
    page.get_by_role('button', name='Unhide', exact=True).click()
    page.get_by_label('Library view').select_option('group:Survival')
    page.get_by_label('Select Fresh', exact=True).check()
    page.get_by_role('button', name='Ungroup', exact=True).click()
    expect(page.get_by_label('Library view')).to_have_value('all')
    changelog = page.get_by_role('button', name='Changelog')
    changelog.click()
    dialog = page.get_by_role('dialog', name='Changelog')
    dialog.get_by_label('Release version').select_option('1.1.4')
    expect(dialog.get_by_text('Removed the bundled Linux web and GTK runtime libraries', exact=False)).to_be_visible()
    dialog.get_by_label('Release version').select_option('0.1.0')
    expect(dialog.get_by_text('First public Twilight Launcher release', exact=False)).to_be_visible()
    page.keyboard.press('Escape')
    expect(dialog).to_have_count(0)
    expect(changelog).to_be_focused()
    print('PASS account switching, status text, favorites, groups, hiding and persistence')
    b.close()
server.shutdown()
