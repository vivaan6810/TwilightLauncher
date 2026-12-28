"""Verify the production wardrobe with disposable accounts and delayed local files."""
from base64 import b64decode

from playwright.sync_api import expect

from fixtures.browser import preview


with preview() as (page, url):
    page.set_default_timeout(10000)
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(url)

    def click(name):
        page.get_by_role("button", name=name, exact=True).click()

    def active():
        return page.evaluate("JSON.parse(localStorage.twilight_launcher_web_state_v1).accounts.find(a => a.active)")

    def upload(name, data):
        page.locator('.wardrobe-frame input[type=file]').first.set_input_files(
            {"name": name, "mimeType": "image/png", "buffer": data}
        )

    click("Skip for now")
    click("Wardrobe")
    upload("guest.png", b"guest")
    expect(page.get_by_text("Add an account in Settings before importing a skin.")).to_be_visible()

    # Both players wear Red. The most recent player chose Wide, the active one wears Slim.
    red = page.evaluate("""async () => {
      const invoke = window.__TAURI_INTERNALS__.invoke;
      const first = await invoke('create_offline_account_cmd', {username:'First'});
      const second = await invoke('create_offline_account_cmd', {username:'Second'});
      const canvas = document.createElement('canvas');
      canvas.width = canvas.height = 64;
      const ctx = canvas.getContext('2d');
      const add = async (name, variant) => {
        ctx.fillStyle = name;
        ctx.fillRect(0,0,64,64);
        const png = canvas.toDataURL();
        const state = await invoke('import_and_equip_wardrobe_png', {kind:'skin', variant,
          accountId:first.accounts[0].id, name, base64Png:png});
        await invoke('rename_wardrobe_skin', {sha256:state.accounts[0].skin_sha256, name});
        return png;
      };
      await add('Blue', 'classic');
      const png = await add('Red', 'slim');
      await invoke('import_and_equip_wardrobe_png', {kind:'skin', variant:'classic',
        accountId:second.accounts[1].id, name:'Red', base64Png:png});
      await invoke('set_active_account', {accountId:first.accounts[0].id});
      return png.split(',')[1];
    }""")
    page.reload()
    click("Wardrobe")
    click("Edit Red")
    expect(page.get_by_text("Alex (slim)", exact=False)).to_be_visible()
    click("Back")
    page.get_by_text("Red", exact=True).click()
    assert active()["skin_variant"] == "slim"

    page.evaluate("""() => {
      const read = FileReader.prototype.readAsDataURL;
      window.reads = [];
      FileReader.prototype.readAsDataURL = function(file) {
        window.reads.push(file.name);
        if (file.name === 'slow.png') {
          window.finishRead = () => new Promise(resolve => {
            this.addEventListener('loadend', () => resolve(true), {once:true});
            read.call(this, file);
          });
        } else this.dispatchEvent(new Event('error'));
      };
    }""")
    upload("large.png", b"x" * (1024 * 1024 + 1))
    expect(page.get_by_text("Choose a PNG up to 1 MiB.")).to_be_visible()
    assert page.evaluate("window.reads") == []
    upload("unreadable.png", b"unreadable")
    expect(page.get_by_text("Could not read this PNG. Choose the file again.")).to_be_visible()
    upload("slow.png", b64decode(red))
    page.get_by_text("Blue", exact=True).click()
    current = active()
    page.evaluate("window.finishRead()")
    assert active()["skin_sha256"] == current["skin_sha256"]

    # A rejected replacement file still supersedes the read already running:
    # choosing an oversized file must not let the earlier PNG finish and equip.
    upload("slow.png", b64decode(red))
    before = active()["skin_sha256"]
    upload("large.png", b"x" * (1024 * 1024 + 1))
    expect(page.get_by_text("Choose a PNG up to 1 MiB.").first).to_be_visible()
    page.evaluate("window.finishRead()")
    page.wait_for_timeout(750)
    assert active()["skin_sha256"] == before

    # Choosing None cancels a pending cape read even when no cape is
    # equipped, so the delayed file cannot equip a cape afterwards.
    assert active()["custom_cape_sha256"] is None
    page.locator('.wardrobe-frame input[type=file]').nth(1).set_input_files(
        {"name": "slow.png", "mimeType": "image/png", "buffer": b64decode(red)}
    )
    page.get_by_role("button", name="None", exact=True).click()
    page.evaluate("window.finishRead()")
    page.wait_for_timeout(750)
    assert active()["custom_cape_sha256"] is None

    # A native write can complete before a switch but deliver its snapshot afterwards.
    picker = page.get_by_role("button", name="Choose Minecraft account")
    for command, player in [("equip_existing_wardrobe_item", "Second"), ("rename_wardrobe_skin", "First")]:
        page.evaluate("""command => {
          const ipc = window.__TAURI_INTERNALS__, invoke = ipc.invoke;
          window.release = null;
          ipc.invoke = async (cmd, args) => {
            const result = await invoke(cmd, args);
            if (cmd === command) {
              ipc.invoke = invoke;
              await new Promise(resolve => { window.release = resolve; });
            }
            return result;
          };
        }""", command)
        if command == "rename_wardrobe_skin":
            click("Rename Blue")
            page.get_by_label("Skin name", exact=True).fill("Navy")
            click("Save")
        else:
            page.get_by_text("Red", exact=True).click()
        page.wait_for_function("window.release !== null")
        picker.click()
        click(player)
        expect(picker).to_contain_text(player)
        page.evaluate("""() => new Promise(resolve => {
          window.release();
          requestAnimationFrame(() => requestAnimationFrame(() => resolve(true)));
        })""")
        expect(picker).to_contain_text(player)
        assert active()["username"] == player
    expect(page.get_by_text("Navy", exact=True)).to_be_visible()

    # An equip queued behind a wardrobe refresh must not be stranded by a
    # rename submitted in the meantime: the equip's result (and the new
    # name) both belong in the wardrobe when the equip finally lands.
    page.evaluate("""() => {
      const ipc = window.__TAURI_INTERNALS__, invoke = ipc.invoke;
      window.releaseEquip = null;
      ipc.invoke = async (cmd, args) => {
        if (cmd === 'equip_existing_wardrobe_item') {
          ipc.invoke = invoke;
          await new Promise(resolve => { window.releaseEquip = resolve; });
        }
        return invoke(cmd, args);
      };
    }""")
    page.get_by_text("Navy", exact=True).click()
    page.wait_for_function("window.releaseEquip !== null")
    click("Rename Red")
    page.get_by_label("Skin name", exact=True).fill("Scarlet")
    click("Save")
    expect(page.get_by_text("Scarlet", exact=True)).to_be_visible()
    page.evaluate("""() => new Promise(resolve => {
      window.releaseEquip();
      requestAnimationFrame(() => requestAnimationFrame(() => resolve(true)));
    })""")
    expect(page.locator('.wardrobe-frame div[aria-pressed="true"]')).to_contain_text("Navy")
    expect(page.get_by_text("Scarlet", exact=True)).to_be_visible()

    # Leaving Wardrobe while an equip's snapshot is still in flight must not
    # drop the completed write: the backend already saved it, and reopening
    # the wardrobe (which never reloads offline state) shows the selection.
    page.evaluate("""command => {
      const ipc = window.__TAURI_INTERNALS__, invoke = ipc.invoke;
      window.release = null;
      ipc.invoke = async (cmd, args) => {
        const result = await invoke(cmd, args);
        if (cmd === command) {
          ipc.invoke = invoke;
          await new Promise(resolve => { window.release = resolve; });
        }
        return result;
      };
    }""", "equip_existing_wardrobe_item")
    page.get_by_text("Scarlet", exact=True).click()
    page.wait_for_function("window.release !== null")
    click("Home")
    page.evaluate("window.release()")
    page.wait_for_timeout(300)
    click("Wardrobe")
    expect(page.locator('.wardrobe-frame div[aria-pressed="true"]')).to_contain_text("Scarlet")

    # A held equip reply must not resurrect the previous account after the
    # player leaves Wardrobe and switches accounts before it arrives. The
    # equip still belongs in the saved wardrobe state.
    page.evaluate("""command => {
      const ipc = window.__TAURI_INTERNALS__, invoke = ipc.invoke;
      window.release = null;
      ipc.invoke = async (cmd, args) => {
        const result = await invoke(cmd, args);
        if (cmd === command) {
          ipc.invoke = invoke;
          await new Promise(resolve => { window.release = resolve; });
        }
        return result;
      };
    }""", "equip_existing_wardrobe_item")
    page.get_by_text("Navy", exact=True).click()
    page.wait_for_function("window.release !== null")
    click("Home")
    picker.click()
    click("Second")
    expect(picker).to_contain_text("Second")
    page.evaluate("window.release()")
    page.wait_for_timeout(500)
    expect(picker).to_contain_text("Second")
    assert active()["username"] == "Second"
    navy = page.evaluate("JSON.parse(localStorage.twilight_launcher_web_state_v1).wardrobe.find(w => w.kind === 'skin' && w.name === 'Navy').sha256")
    first = page.evaluate("JSON.parse(localStorage.twilight_launcher_web_state_v1).accounts.find(a => a.username === 'First')")
    assert first["skin_sha256"] == navy
    assert not errors, errors
    print("PASS guest imports, shared models, upload errors, rejected replacements, late reads, stale account snapshots, rename during a queued equip, a None click during a cape read, leaving during an equip and leaving then switching during an equip")
