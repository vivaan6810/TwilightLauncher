"""Exercise both World Museum entry points against the built launcher preview."""
import os
import shutil
import threading
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from playwright.sync_api import expect, sync_playwright
handler = partial(SimpleHTTPRequestHandler, directory='dist')
server = ThreadingHTTPServer(('127.0.0.1', 0), handler)
threading.Thread(target=server.serve_forever, daemon=True).start()
SEED = """() => {
 const stateKey = 'twilight_launcher_web_state_v1';
 const state = JSON.parse(localStorage.getItem(stateKey));
 state.accounts = [{id:'Curator',username:'Curator',uuid:'Curator',active:true,account_type:'offline',official_capes:[]}];
 state.profiles = [{id:'Curated',name:'Curated',mc_version:'1.21.4',loader:'none',icon:'cube',last_played:null,custom_jvm_args:[],allocated_ram_mb:4096}];
 localStorage.setItem(stateKey, JSON.stringify(state));
 const modified = '2026-01-02T03:04:05Z';
 localStorage.setItem('twilight_launcher_web_vfs_v1', JSON.stringify({ Curated: {
   saves: {isDir:true, size:0, modifiedAt:modified},
   'saves/Harbour': {isDir:true, size:0, modifiedAt:modified},
   'saves/Harbour/level.dat': {isDir:false, size:8, modifiedAt:modified, binary:''},
 } }));
 localStorage.setItem('twilight_world_saves_v1', JSON.stringify([
   {id:'2b1c9f8e-0000-4000-8000-000000000001', world:'Old Harbour', profile:'Curated', created_at:'2026-01-03T04:05:06Z', zip:''},
 ]));
}"""
with sync_playwright() as p:
    b = p.chromium.launch(executable_path=os.environ.get('CHROME_BIN') or shutil.which('google-chrome'), args=['--no-sandbox'])
    page = b.new_page()
    page.goto(f'http://127.0.0.1:{server.server_port}')
    page.wait_for_function("localStorage.getItem('twilight_launcher_web_state_v1')")
    page.evaluate(SEED)
    page.reload()
    # Entry point 1: the body of a Java backup row on the Saves screen.
    page.get_by_role("button", name="Saves", exact=True).click()
    backup_row = page.get_by_role("button", name="Old Harbour", exact=True)
    expect(backup_row).to_be_visible()
    backup_row.click()
    museum = page.get_by_role("region", name="World Museum")
    expect(museum.get_by_role("heading", name="Old Harbour")).to_be_visible()
    expect(museum).to_contain_text("Backup · Curated")
    expect(museum).to_contain_text("Kind")
    expect(museum).to_contain_text("World backup")
    expect(museum).to_contain_text("Backed up")
    expect(museum).to_contain_text(page.evaluate("new Date('2026-01-03T04:05:06Z').toLocaleString()"))
    expect(museum).to_contain_text("Read-only")
    # A backup says what it is: it has no edition of its own, and its own dates.
    expect(museum).to_contain_text("Kind")
    expect(museum).not_to_contain_text("Edition")
    expect(museum).not_to_contain_text("Last modified")
    # Nothing in the museum may write to the world it shows: Back is the only control.
    expect(museum.get_by_role("button")).to_have_count(1)
    # The browser preview has no NBT reader, so the record facts must stay absent
    # instead of being filled in with invented values.
    expect(museum).not_to_contain_text("Spawn point")
    expect(museum).not_to_contain_text("Game mode")
    expect(museum).not_to_contain_text("Invalid Date")
    # Player statistics are read from the world's stats file, which the preview
    # does not have either.
    expect(museum).not_to_contain_text("Play time")
    expect(museum).not_to_contain_text("Blocks mined")
    expect(museum).not_to_contain_text("Read from")
    expect(museum).not_to_contain_text("Most mined")
    expect(museum).not_to_contain_text("Most killed")
    expect(museum).not_to_contain_text("Advancements")
    expect(museum).not_to_contain_text("World map")
    expect(museum).not_to_contain_text("Deaths")
    expect(museum).not_to_contain_text("Distance walked")
    expect(museum).not_to_contain_text("Jumps")
    expect(museum).not_to_contain_text("Mobs killed")
    # The copy the museum used to narrate itself with never comes back.
    expect(museum).not_to_contain_text("Twilight reads this world without changing it")
    expect(museum).not_to_contain_text("Each square is a region")
    expect(museum).not_to_contain_text("The palette is Twilight's")
    # Surface colours need readable chunk blocks, which a backup in the preview
    # cannot offer, so the museum must not claim any.
    expect(museum).not_to_contain_text("Surface colours")
    expect(museum).not_to_contain_text("chunks coloured")
    expect(museum).not_to_contain_text("Your markers")
    expect(museum).not_to_contain_text("Recorded points")
    page.keyboard.press("Escape")
    expect(museum).to_have_count(0)
    expect(page.get_by_role("button", name="Old Harbour", exact=True)).to_be_focused()
    # The whole row body opens the museum, not only the name text.
    page.locator('[data-museum-row-target="2b1c9f8e-0000-4000-8000-000000000001"]').click(position={"x": 6, "y": 6})
    expect(museum.get_by_role("heading", name="Old Harbour")).to_be_visible()
    museum.get_by_role("button", name="Back").click()
    expect(museum).to_have_count(0)
    # Entry point 2: the body of an existing Java world row in an instance's Worlds tab.
    page.get_by_role("button", name="Profiles", exact=True).click()
    page.get_by_role("button", name="Curated", exact=True).first.click()
    page.get_by_role("button", name="Worlds", exact=True).click()
    world_row = page.get_by_role("button", name="Harbour", exact=True)
    expect(world_row).to_be_visible()
    world_row.click()
    expect(museum.get_by_role("heading", name="Harbour")).to_be_visible()
    expect(museum).to_contain_text("Instance world · Curated")
    expect(museum).to_contain_text("Minecraft Java 1.21.4")
    expect(museum).not_to_contain_text("Surface colours")
    expect(museum).not_to_contain_text("The palette is Twilight's")
    expect(museum).to_contain_text("Last modified")
    # An instance world is not a backup, so it carries no backup rows.
    expect(museum).not_to_contain_text("Kind")
    expect(museum).not_to_contain_text("Backed up")
    expect(museum).to_contain_text(page.evaluate("new Date('2026-01-02T03:04:05Z').toLocaleString()"))
    expect(museum.get_by_role("button")).to_have_count(1)
    museum.get_by_role("button", name="Back").click()
    expect(museum).to_have_count(0)
    expect(page.get_by_role("button", name="Harbour", exact=True)).to_be_focused()
    # Same for an instance world: the row body is the target, and it stays
    # clickable while the game runs because reading does not need the lock.
    page.locator('[data-museum-row-target="Harbour"]').click(position={"x": 6, "y": 6})
    expect(museum.get_by_role("heading", name="Harbour")).to_be_visible()
    museum.get_by_role("button", name="Back").click()
    expect(museum).to_have_count(0)
    # The museum never offers a way to write to the world it shows.
    expect(page.get_by_role("button", name="Harbour", exact=True)).to_be_visible()
