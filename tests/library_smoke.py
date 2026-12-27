"""Exercise the built launcher preview with a fresh, isolated browser profile."""
import struct
import zlib
from playwright.sync_api import expect
from fixtures.browser import preview
from fixtures.select import choose
with preview() as (page, base_url):
    page.goto(base_url)
    page.wait_for_function("localStorage.getItem('twilight_launcher_web_state_v1')")
    page.evaluate("""() => {
 const key='twilight_launcher_web_state_v1', s=JSON.parse(localStorage.getItem(key));
 s.accounts=['TestOne','TestTwo'].map((username,i)=>({id:username,username,uuid:username,active:i===0,account_type:'offline',official_capes:[]}));
 s.accounts.push({...s.accounts[1],id:'Fallback',username:'Fallback',account_type:'microsoft',secrets_in_file:true});
 s.profiles=['Fresh','Played'].map((name,i)=>({id:name,name,imported_seconds:i?0:3600,mc_version:'1.21.4',loader:'none',icon:'cube',last_played:i?'2026-01-01':null,custom_jvm_args:[],allocated_ram_mb:4096}));
 localStorage.setItem(key, JSON.stringify(s));
 }""")
    page.reload()
    page.get_by_role("button", name="Profiles", exact=True).click()
    page.get_by_role("button", name="Home", exact=True).click()
    expect(page.get_by_role("heading", name="Jump back in")).to_be_visible()
    expect(page.get_by_role("button", name="Play Played", exact=True)).to_be_visible()
    page.get_by_role("button", name="Profiles", exact=True).click()
    page.get_by_role("button", name="Import from launcher").click()
    expect(page.get_by_text("/example/Prism")).to_be_visible()
    page.get_by_role("button", name="Choose folder", exact=True).click()
    page.get_by_role("button", name="Copy into Twilight").click()
    expect(page.get_by_text("Imported Adventure")).to_be_visible()
    assert page.evaluate("window.lastImport") == {"id": "test-source"}
    adventure = page.get_by_role("heading", name="Adventure", exact=True)
    expect(adventure).to_have_count(1)
    page.reload()
    page.get_by_role("button", name="Profiles", exact=True).click()
    expect(adventure).to_have_count(1)
    page.get_by_role("button", name="Export .mrpack", exact=True).click()
    choose(page, "Profile to export", "Played")
    expect(page.get_by_role("checkbox", name="saves", exact=True)).not_to_be_checked()
    page.get_by_role("button", name="Save pack").click()
    expect(page.get_by_text("Exported to test.mrpack")).to_be_visible()
    exported = page.evaluate("window.lastExport")
    assert exported["profileId"] == "Played" and "saves" not in exported["folders"]
    for width, height in [(1024, 574), (1366, 768)]:
        page.set_viewport_size({"width": width, "height": height})
        page.get_by_role("button", name="New Profile", exact=True).click()
        modal = page.get_by_role("dialog", name="New Profile")
        expect(modal.get_by_role("button", name="Create", exact=True)).to_be_in_viewport(ratio=1)
        modal.get_by_role("button", name="Cancel").click()
        expect(modal).to_have_count(0)
    page.locator("main").get_by_text("Modrinth", exact=True).click()
    expect(page.get_by_role("button", name="Modpacks", exact=True)).to_be_visible()
    expect(page.get_by_role("button", name="Mods", exact=True)).to_have_count(0)
    page.locator("nav").get_by_role("button", name="Modrinth", exact=True).click()
    expect(page.get_by_role("button", name="Mods", exact=True)).to_be_visible()
    page.get_by_role("button", name="Profiles", exact=True).click()
    picker = page.get_by_role('button', name='Choose Minecraft account')
    # Hold the desktop response while the original picker is closed and reopened.
    page.evaluate("""() => new Promise(ready => {
        navigator.locks.request('twilight_launcher_web_state_v1', () =>
            new Promise(release => { window.releaseSwitch = release; ready(); }));
    })""")
    picker.click()
    page.get_by_role('button', name='TestTwo').click()
    page.keyboard.press('Escape')
    picker.click()
    page.evaluate("window.releaseSwitch()")
    expect(picker).to_contain_text('TestTwo')
    expect(picker).to_have_attribute('aria-expanded', 'true')
    page.keyboard.press('Escape')
    expect(page.get_by_text('New Instance', exact=True)).to_have_count(0)
    page.get_by_role('button', name='Select profiles').click()
    page.get_by_label('Select Fresh', exact=True).check()
    page.get_by_role('button', name='Favorite', exact=True).click()
    choose(page, 'Library view', 'favorites')
    expect(page.get_by_role('heading', name='Fresh')).to_have_count(1)
    expect(page.get_by_role('heading', name='Played')).to_have_count(0)
    page.get_by_label('Select Fresh', exact=True).check()
    page.get_by_label('Group name').fill('Survival')
    page.get_by_role('button', name='Move to group').click()
    choose(page, 'Library view', 'group:Survival')
    page.get_by_label('Select Fresh', exact=True).check()
    page.get_by_role('button', name='Hide', exact=True).click()
    choose(page, 'Library view', 'hidden')
    expect(page.get_by_role('heading', name='Fresh')).to_have_count(1)
    page.get_by_role("button", name="Notifications", exact=True).click()
    history = page.get_by_role("region", name="Notification history")
    history.get_by_role("button", name="Undo").first.click()
    expect(page.get_by_role("heading", name="Fresh")).to_have_count(0)
    choose(page, "Library view", "group:Survival")
    page.get_by_label("Select Fresh", exact=True).check()
    page.get_by_role("button", name="Hide", exact=True).click()
    expect(page.get_by_role("heading", name="Fresh")).to_have_count(0)
    page.reload()
    page.get_by_role("button", name="Profiles", exact=True).click()
    choose(page, 'Library view', 'hidden')
    expect(page.get_by_role('heading', name='Fresh')).to_have_count(1)
    page.get_by_role('button', name='Select profiles').click()
    page.get_by_label('Select Fresh', exact=True).check()
    page.get_by_role('button', name='Unhide', exact=True).click()
    choose(page, 'Library view', 'group:Survival')
    page.get_by_label('Select Fresh', exact=True).check()
    page.get_by_role('button', name='Ungroup', exact=True).click()
    expect(page.get_by_label('Library view')).to_contain_text('All profiles')
    page.get_by_role('button', name='Settings', exact=True).click()
    expect(page.get_by_text("Sign-in tokens are stored in state-v2.json", exact=False)).to_be_visible()
    username = page.get_by_label("Offline account username")
    for invalid in ["!", "testtwo", "a b"]:
        username.fill(invalid)
        expect(username).to_have_attribute("aria-invalid", "true")
        username.press("Enter")
        expect(picker).to_contain_text('TestTwo')
    username.fill("Valid_1")
    expect(username).to_have_attribute("aria-invalid", "false")
    username.fill("")
    appearance = page.get_by_role('button', name='Appearance', exact=True)
    accent = page.get_by_role('button', name='Choose accent colour')
    expect(accent).to_be_hidden()
    appearance.click()
    expect(accent).to_be_visible()
    expect(page.get_by_role('heading', name='Accounts', exact=True)).to_be_hidden()
    def chunk(tag, data):
        return struct.pack('>I', len(data)) + tag + data + struct.pack('>I', zlib.crc32(tag + data))
    png = b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', 64, 64, 8, 6, 0, 0, 0))
    png += chunk(b'IDAT', zlib.compress((b'\x00' + b'\xff\x00\x00\xff' * 64) * 64)) + chunk(b'IEND', b'')
    page.get_by_role("button", name="Light", exact=True).click()
    expect(page.locator("html")).to_have_attribute("data-theme", "light")
    seasonal = page.get_by_role('button', name='Seasonal', exact=True)
    seasonal.click()
    expect(seasonal).to_have_attribute('aria-pressed', 'true')
    # Custom opens the OS dialog itself now, so hand the file to the chooser
    # instead of setting the (hidden) input directly.
    with page.expect_file_chooser() as picked:
        page.get_by_role('button', name='Custom', exact=True).click()
    picked.value.set_files({'name': 'background.png', 'mimeType': 'image/png', 'buffer': png})
    expect(page.get_by_role('img', name='Background preview')).to_be_visible()
    page.get_by_role("button", name="Apply background").click()
    page.wait_for_function("JSON.parse(localStorage.getItem('twilight_launcher_web_state_v1')).settings.background_image?.startsWith('media:')")
    page.reload()
    expect(page.locator('img[src^="blob:"]').first).to_be_visible()
    page.get_by_role("button", name="Settings", exact=True).click()
    appearance.click()
    page.get_by_role('button', name='Remove background', exact=True).click()
    expect(seasonal).to_have_attribute('aria-pressed', 'true')
    expect(seasonal).to_be_enabled()
    for label in ('Falling weather', 'Ground accumulation', 'Cleaning robot',
                  'Robot interactions', 'Seasonal cottage', 'Seasonal tree'):
        expect(page.get_by_role('switch', name=label)).to_be_visible()
    tree = page.get_by_role('switch', name='Seasonal tree')
    tree.click()
    expect(tree).to_have_attribute('aria-checked', 'false')
    page.get_by_role('button', name='Back to Settings').click()
    expect(appearance).to_be_focused()
    expect(tree).to_be_hidden()
    page.reload()
    page.get_by_role('button', name='Settings', exact=True).click()
    appearance.click()
    expect(tree).to_have_attribute('aria-checked', 'false')
    expect(seasonal).to_have_attribute('aria-pressed', 'true')
    print('PASS removing a custom background restores Seasonal after reload')
    page.get_by_role('button', name='Back to Settings').click()
    changelog = page.get_by_role('button', name='View changelog', exact=True)
    changelog.click()
    dialog = page.get_by_role('dialog', name='Changelog')
    choose(page, 'Release version', '1.1.4')
    expect(dialog.get_by_text('Removed the bundled Linux web and GTK runtime libraries', exact=False)).to_be_visible()
    choose(page, 'Release version', '0.1.0')
    expect(dialog.get_by_text('First public Twilight Launcher release', exact=False)).to_be_visible()
    page.keyboard.press('Escape')
    expect(dialog).to_have_count(0)
    expect(changelog).to_be_focused()
    page.get_by_role('button', name='Profiles', exact=True).click()
    page.get_by_role('button', name='Fresh', exact=True).click()
    expect(page.get_by_role('heading', name='Installed content')).to_be_visible()
    expect(page.locator("nav").get_by_text("Statistics")).to_have_count(0)
    page.evaluate('''window.visits = [
        {profile:"Fresh",kind:"world",name:"Meadow",start:100,end:220},
        {profile:"Played",kind:"world",name:"Other world",start:100,end:500}]''')
    page.get_by_role("button", name="Statistics", exact=True).click()
    expect(page.get_by_text("1h 2m", exact=True)).to_be_visible()
    assert page.evaluate("window.lastStatistics") == "Fresh"
    expect(page.get_by_role("listitem").filter(has_text="Meadow")).to_be_visible()
    expect(page.get_by_role("listitem").filter(has_text="Other world")).to_have_count(0)
    page.get_by_role("button", name="Profile settings").click()
    expect(page.get_by_text("Create shortcut")).to_have_count(0)
    page.get_by_role("button", name="Back to profiles").click()
    page.evaluate('window.testPlatform = "windows"')
    page.get_by_role("button", name="Fresh", exact=True).click()
    page.get_by_role("button", name="Profile settings").click()
    page.get_by_role("button", name="Create shortcut").click()
    assert page.evaluate("window.shortcut") == "Fresh"
    page.evaluate("delete window.testPlatform")
    page.get_by_role("button", name="Content", exact=True).click()
    page.evaluate("""() => {
      const key = "twilight_launcher_web_vfs_v1";
      const files = JSON.parse(localStorage.getItem(key) || "{}");
      const modifiedAt = new Date().toISOString();
      files.Fresh = {
        "saves": { isDir: true, size: 0, modifiedAt },
        "saves/Island": { isDir: true, size: 0, modifiedAt },
        "saves/Island/level.dat": { isDir: false, size: 3, binary: "AQID", modifiedAt },
        "saves/Island 2": { isDir: true, size: 0, modifiedAt },
        "saves/Island 2/level.dat_old": { isDir: false, size: 3, binary: "AQID", modifiedAt },
        "saves/Notes": { isDir: true, size: 0, modifiedAt },
        "saves/Notes/level.dat": { isDir: true, size: 0, modifiedAt },
        "mods/old-example.jar.disabled": { isDir: false, size: 842000, modifiedAt },
      };
      localStorage.setItem(key, JSON.stringify(files));
    }""")
    def click(label):
        page.get_by_role("button", name=label, exact=True).click()
    click("Worlds")
    # A world row is a plain row: the name is a heading, and only real saves (with
    # level.dat, not a directory named level.dat) are listed at all.
    expect(page.get_by_role("heading", name="Island", exact=True)).to_be_visible()
    # A heading keeps its name when a button wraps it, so assert the button is gone
    # too: the heading alone would not notice a museum-style entry point returning.
    expect(page.get_by_role("button", name="Island", exact=True)).to_have_count(0)
    expect(page.get_by_role("heading", name="Notes", exact=True)).to_have_count(0)
    expect(page.get_by_text("Coming soon", exact=True)).to_have_count(0)
    expect(page.get_by_role("button", name="Save Island", exact=True)).to_be_visible()
    expect(page.get_by_role("button", name="Delete Notes")).to_have_count(0)
    click("Save Island")
    expect(page.get_by_text("Island is in Saves.")).to_be_visible()
    click("Delete Island")
    click("Cancel")
    click("Delete Island")
    expect(page.get_by_label("Save a backup first")).to_be_checked()
    click("Save and delete")
    expect(page.get_by_text("Deleted Island. A copy is in Saves.")).to_be_visible()
    expect(page.get_by_role("button", name="Delete Island", exact=True)).to_have_count(0)
    click("Save all worlds")
    expect(page.get_by_text("Island 2 is in Saves.")).to_be_visible()
    click("Open Saves")
    expect(page.get_by_role("heading", name="Island", exact=True).first).to_be_visible()
    expect(page.get_by_role("button", name="Island", exact=True)).to_have_count(0)
    expect(page.get_by_text("Coming soon", exact=True)).to_have_count(0)
    expect(page.get_by_role("heading", name="Island", exact=True)).to_have_count(2)
    choose(page, "Restore into", "Fresh")
    assert page.evaluate("""!document.body.dispatchEvent(new MouseEvent('contextmenu', {bubbles:true,cancelable:true}))""")
    copies = page.get_by_role("article").filter(has=page.get_by_role("heading", name="Island", exact=True))
    delete_copy = copies.first.get_by_role("button", name="Delete backup of Island", exact=True)
    delete_copy.click()
    prompt = page.get_by_role("dialog", name="Delete backup?")
    expect(prompt.get_by_role("button", name="Cancel")).to_be_focused()
    page.keyboard.press("Escape")
    expect(prompt).to_be_hidden()
    expect(copies).to_have_count(2)
    delete_copy.click()
    prompt.get_by_role("button", name="Cancel").click()
    expect(copies).to_have_count(2)
    delete_copy.click()
    prompt.get_by_role("button", name="Delete permanently").click()
    expect(copies).to_have_count(1)
    expect(page.get_by_text("Deleted the backup of Island.", exact=True)).to_be_visible()
    assert page.evaluate("""JSON.parse(localStorage.getItem('twilight_world_saves_v1')).filter(s=>s.world==='Island').length""") == 1
    copies.first.get_by_role("button", name="Restore as copy").click()
    expect(page.get_by_text("Restored as Island", exact=False)).to_be_visible()
    click("Profiles")
    click("Fresh")
    click("Worlds")
    expect(page.get_by_role("heading", name="Island (restored)", exact=True)).to_be_visible()
    expect(page.get_by_role("button", name="Island (restored)", exact=True)).to_have_count(0)
    click("Delete Island 2")
    page.get_by_label("Save a backup first").uncheck()
    click("Delete permanently")
    expect(page.get_by_text("Deleted Island 2.", exact=True)).to_be_visible()
    page.get_by_role("button", name="Modrinth", exact=True).last.click()
    for name in ["Mods", "Shaders", "Modpacks"]:
        expect(page.get_by_role("button", name=name, exact=True)).to_have_count(0)
    assert page.evaluate("""JSON.parse(localStorage.getItem('twilight_launcher_web_vfs_v1'))
        .Fresh['mods/old-example.jar.disabled'].size""") == 842000
    print("PASS disabled mod remains installed and unchanged")
    print("PASS Worlds tab, manual and bulk backups, cancel, delete and restore")
    settings = page.get_by_role('button', name='Profile settings')
    settings.hover()
    icon = settings.locator('svg')
    expect(icon).to_have_css('rotate', 'none')
    expect(icon).to_have_css('transform', 'none')
    settings.click()
    expect(settings).to_have_attribute('aria-pressed', 'true')
    expect(page.get_by_role('slider', name='Memory allocation · 4 GB', exact=True)).to_be_visible()
    expect(page.get_by_text('Suggested 4 GB', exact=False)).to_be_visible()
    page.get_by_role('button', name='Wardrobe', exact=True).click()
    page.locator('input[type=file]').first.set_input_files({'name': 'example.png', 'mimeType': 'image/png', 'buffer': png})
    page.get_by_role('button', name='Rename Skin 1', exact=True).click()
    page.get_by_role('textbox', name='Skin name').fill('Race Red')
    page.get_by_role('textbox', name='Skin name').press('Enter')
    expect(page.get_by_role('button', name='Rename Race Red', exact=True)).to_be_visible()
    page.reload()
    page.get_by_role('button', name='Wardrobe', exact=True).click()
    expect(page.get_by_role('button', name='Rename Race Red', exact=True)).to_be_visible()
    # An unreadable library layout is quarantined and reported, not silently
    # replaced by an empty one the next time a shelf is written.
    page.evaluate("localStorage.setItem('twilight.library.organization.v1', \"{oops\")")
    page.reload()
    page.get_by_role('button', name='Profiles', exact=True).click()
    # The message is raised as a persistent notification, so it is in the alerts
    # history rather than only in a toast that times out.
    assert page.evaluate("""JSON.parse(localStorage.getItem('twilight.alerts.v1') || '[]')
        .some(n => /library layout could not be read/.test(n.text))"""), "the fault is reported"
    kept = page.evaluate(
        "Object.keys(localStorage).filter(k => k.startsWith('twilight.library.organization.v1.unreadable.'))")
    assert kept, "the unreadable layout is kept beside the key"
    assert page.evaluate("(k) => localStorage.getItem(k)", kept[0]) == "{oops"
    print('PASS unreadable library layout is kept and reported')
    print('PASS account switching, status text, favorites, groups, hiding and persistence')
