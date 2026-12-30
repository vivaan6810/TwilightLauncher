"""Run with python tests/cloud_preview.py after npm ci. Uses disposable browser storage."""
import subprocess
from fixtures.browser import browser_page
from playwright.sync_api import expect

origin = "http://127.0.0.1:1421"
service = subprocess.Popen(["node", "scripts/cloud-preview.mjs"], stdout=subprocess.PIPE, text=True)
try:
    for line in service.stdout:
        if "Local cloud simulation" in line:
            break
    else:
        raise RuntimeError("Preview did not start")
    with browser_page() as page:
        page.set_default_timeout(10000)
        errors = []
        page.on("pageerror", lambda error: errors.append(str(error)))
        page.goto(origin)

        def button(name):
            return page.get_by_role("button", name=name, exact=True)

        def click(name):
            button(name).click()

        def authorize():
            with page.expect_popup() as popup:
                click("Continue in browser")
            return popup.value

        def close():
            page.locator('dialog[open]').get_by_role('button', name='Close', exact=True).click()

        def state():
            return page.evaluate("JSON.parse(localStorage.getItem('twilight_launcher_web_state_v1'))")

        def active():
            account, = [a for a in state()["accounts"] if a["active"]]
            return account

        def set_accounts(accounts):
            page.evaluate("""accounts => {
              const key = 'twilight_launcher_web_state_v1';
              localStorage.setItem(key, JSON.stringify({...JSON.parse(localStorage.getItem(key)), accounts}));
            }""", accounts)

        # Exercise onboarding and settings, including the account the picker actually displays.
        click("Offline")
        page.get_by_label("Username", exact=True).fill("TestTwo")
        click("Continue")
        click("Settings")
        username = page.get_by_label("Offline account username")
        username.fill("TestOne")
        username.press("Enter")
        expect(button("Choose Minecraft account")).to_contain_text("TestOne")
        assert active()["username"] == "TestOne"
        page.evaluate("""() => {
          const key = 'twilight_launcher_web_state_v1', state = JSON.parse(localStorage.getItem(key));
          state.accounts[0].active = true; // persisted by older previews
          state.accounts.push(
            {id:'Premium', username:'Premium', active:false, account_type:'microsoft', official_capes:[]},
            {id:'External', username:'External', active:false, account_type:'offline', official_capes:[],
             external_yggdrasil_url:'https://example.invalid'}
          );
          const c = document.createElement('canvas');
          c.width = c.height = 64;
          state.wardrobe = ['Red', 'Blue', 'Cape'].map((name,i) => {
            if (i===2) c.height = 32;
            const ctx = c.getContext('2d');
            ctx.fillStyle = i===0 ? 'red' : 'blue';
            ctx.fillRect(0,0,64,c.height);
            return {name, kind:i===2?'cape':'skin', sha256:name, variant:'classic', preview_data_url:c.toDataURL()};
          });
          state.settings = {...state.settings, cloud_api_base_url: 'https://preview.invalid/api/v1'};
          localStorage.setItem(key,JSON.stringify(state));
        }""")
        page.reload()
        expect(button("Choose Minecraft account")).to_contain_text("TestOne")
        assert active()["username"] == "TestOne"

        # Reload must dismiss the now unusable approval tab.
        click("Choose Minecraft account")
        click("Secure your account")
        tab = authorize()
        with tab.expect_event("close"):
            page.reload()

        click("Choose Minecraft account")
        click("Secure your account")
        page.evaluate("() => { window.originalOpen = window.open; window.open = () => null; }")
        click("Continue in browser")
        expect(page.get_by_text("Allow pop-ups", exact=False)).to_be_visible()
        page.evaluate("() => { window.open = window.originalOpen; }")
        authorize().get_by_text("Deny", exact=True).click()
        expect(page.get_by_text("Approval denied.", exact=False)).to_be_visible()
        tab = authorize()
        page.evaluate("() => { window.now = Date.now; Date.now = () => window.now() + 61000; }")
        tab.get_by_text("Approve", exact=True).click()
        expect(page.get_by_text("Approval expired.", exact=False)).to_be_visible()
        page.evaluate("() => { Date.now = window.now; }")
        # A storage change can precede delivery of its event. Neither window may report success.
        tab = authorize()
        accounts = state()["accounts"]
        set_accounts([dict(a, active=a["username"] == "TestTwo") for a in accounts])
        tab.get_by_text("Approve", exact=True).click()
        expect(tab.get_by_text("Account changed.", exact=False)).to_be_visible()
        expect(page.get_by_role("alert")).to_contain_text("Account changed.")
        set_accounts(accounts)
        assert page.evaluate("id => window.__TAURI_INTERNALS__.invoke('linked_account', {accountId:id})",
                             active()["id"]) is None
        tab = authorize()
        page.keyboard.press("Escape")
        # Escape only dismisses the dialog; the attempt stays alive in the
        # approval tab, and approving there still completes the link.
        expect(page.get_by_role("dialog")).to_be_hidden()
        tab.get_by_text("Approve", exact=True).click()
        expect(tab.get_by_text("Approved", exact=True)).to_be_visible()
        tab.close()
        if button("Choose Minecraft account").get_attribute("aria-expanded") == "false":
            click("Choose Minecraft account")
        click("Manage account")
        expect(button("Unlink this device")).to_be_visible()
        close()
        click("Wardrobe")
        page.get_by_text("Red", exact=True).click()
        page.get_by_role("radio", name="Slim", exact=True).click()
        assert active()["skin_sha256"] == "Red" and active()["skin_variant"] == "slim"
        page.get_by_text("Cape", exact=True).click()
        assert active()["custom_cape_sha256"] == "Cape"
        click("None")
        assert active()["custom_cape_sha256"] is None and active()["skin_variant"] == "slim"

        click("Cloud skin")
        click("Save to cloud")
        expect(page.get_by_text("Cloud skin · Red")).to_be_visible()
        page.get_by_label("Show equipped skin to other launcher players").check()
        expect(page.get_by_role("dialog").get_by_text("Other launcher players can see this equipped item.")).to_be_visible()
        expect(page.get_by_label("Show equipped skin to other launcher players")).to_be_checked()
        page.get_by_label("Show equipped skin to other launcher players").uncheck()
        expect(page.get_by_role("dialog").get_by_text("This item is private again.")).to_be_visible()
        page.get_by_label("Local skin", exact=True).select_option("Blue")
        click("Replace cloud skin")
        expect(page.get_by_text("Cloud skin · Blue")).to_be_visible()
        close()
        click("Cloud cape")
        click("Save to cloud")
        expect(page.get_by_text("Cloud cape · Cape")).to_be_visible()
        close()
        click("Remove Blue")
        click("Cloud skin")
        click("Restore and equip")
        expect(page.get_by_role("dialog").get_by_text("Added to your wardrobe and equipped.")).to_be_visible()
        expect(page.get_by_label("Local skin", exact=True)).to_have_value("Blue")
        close()
        assert active()["skin_sha256"] == "Blue"
        assert len(state()["wardrobe"]) == 3
        click("Remove Cape")
        click("Cloud cape")
        click("Restore and equip")
        expect(page.get_by_role("dialog").get_by_text("Added to your wardrobe and equipped.")).to_be_visible()
        expect(page.get_by_label("Local cape", exact=True)).to_have_value("Cape")
        expect(button("Replace cloud cape")).to_be_enabled()
        click("Restore and equip")
        close()
        assert active()["custom_cape_sha256"] == "Cape"
        assert len(state()["wardrobe"]) == 3

        click("Choose Minecraft account")
        click("TestTwo")
        click("Cloud skin")
        expect(button("Continue in browser")).to_be_visible()
        tab = authorize()
        with page.expect_popup() as opened:
            page.evaluate("() => { window.open(location.href, '_blank'); }")
        other_page = opened.value
        other_page.get_by_role("button", name="Choose Minecraft account").click()
        with tab.expect_event("close"):
            other_page.get_by_role("button", name="TestOne", exact=True).click()
        expect(page.get_by_role("alert")).to_contain_text("Approval cancelled.")
        other_page.close()
        set_accounts([dict(a, active=a["username"] == "TestTwo") for a in state()["accounts"]])
        # Reopen before the old close event runs and deliver the new lookup afterwards.
        page.evaluate("""async () => {
          const ipc = window.__TAURI_INTERNALS__, invoke = ipc.invoke;
          const dialog = document.querySelector('dialog[open]');
          const closed = new Promise(resolve => dialog.addEventListener('close', resolve, {once:true}));
          ipc.invoke = async (...args) => { await closed; return invoke(...args); };
          dialog.querySelector('button:last-child').click();
          document.querySelector('button[aria-label="Cloud skin"]').click();
          await closed;
          ipc.invoke = invoke;
        }""")
        expect(button("Continue in browser")).to_be_enabled()
        close()
        for name in ("Premium", "External"):
            click("Choose Minecraft account")
            click(name)
            expect(button("Choose Minecraft account")).to_contain_text(name)
            expect(button("Cloud skin")).to_have_count(0)
            expect(button("Cloud cape")).to_have_count(0)
        click("Choose Minecraft account")
        click("TestOne")
        click("Choose Minecraft account")
        click("Manage account")
        click("Unlink this device")
        expect(button("Continue in browser")).to_be_visible()
        close()
        click("Wardrobe")
        click("Cloud cape")
        expect(button("Continue in browser")).to_be_visible()
        authorize().get_by_text("Approve", exact=True).click()
        expect(page.get_by_text("Cloud cape · Cape")).to_be_visible()
        close()
        page.reload()
        click("Wardrobe")
        click("Cloud cape")
        expect(button("Continue in browser")).to_be_visible()
        authorize().get_by_text("Approve", exact=True).click()
        expect(page.get_by_text("No cape saved yet.")).to_be_visible()
        assert active()["custom_cape_sha256"] == "Cape"
        close()

        # Check the IPC contract for two players sharing a skin and an outdated slot revision.
        def invoke(command, **args):
            return page.evaluate("([cmd, args]) => window.__TAURI_INTERNALS__.invoke(cmd, args)", [command, args])

        owner = active()["id"]
        other = state()["accounts"][0]["id"]
        skin = dict(accountId=owner, kind="skin")
        png = next(w["preview_data_url"] for w in state()["wardrobe"] if w["sha256"] == "Red")
        invoke("equip_existing_wardrobe_item", **skin, sha256="Red", variant="slim")
        invoke("equip_existing_wardrobe_item", accountId=other, kind="skin", sha256="Red", variant="classic")
        saved = invoke("save_cloud_item", **skin, sha256="Red", expectedRevision=None)
        revision = saved["slots"]["skin"]["revision"]
        for command in ("save_cloud_item", "restore_cloud_item"):
            error = page.evaluate("""([cmd, args]) => window.__TAURI_INTERNALS__.invoke(cmd, args)
                .then(() => '', String)""", [command, dict(**skin, sha256="Blue", expectedRevision=None)])
            assert "Cloud copy changed" in error
        assert invoke("linked_account", accountId=owner) == saved
        shown = invoke("set_cloud_public", **skin, expectedRevision=revision, isPublicEquipped=True)
        assert shown["slots"]["skin"]["is_public_equipped"] is True
        assert shown["slots"]["skin"]["revision"] != revision
        revision = shown["slots"]["skin"]["revision"]
        invoke("remove_wardrobe_item", sha256="Red", kind="skin")
        invoke("import_and_equip_wardrobe_png", **skin, base64Png=png, variant="classic")
        local_id = active()["skin_sha256"]
        invoke("rename_wardrobe_skin", sha256=local_id, name="Local name")
        restored = invoke("restore_cloud_item", **skin, expectedRevision=revision)
        local, = [w for w in restored["wardrobe"] if w["preview_data_url"] == png]
        assert local["name"] == "Local name" and local["sha256"] == local_id
        assert local["variant"] == active()["skin_variant"] == "slim"
        assert active()["skin_sha256"] == local_id and active()["custom_cape_sha256"] == "Cape"

        # Servers screen: approved list, maintenance badge, ticket preparation IPC.
        click("Servers")
        expect(page.get_by_text("Preview Main", exact=True)).to_be_visible()
        expect(page.get_by_text("Maintenance", exact=True)).to_be_visible()
        expect(button("Under maintenance")).to_be_disabled()
        servers = invoke("list_cloud_servers", accountId=owner)
        assert [s["id"] for s in servers] == ["preview-main", "preview-maintenance"]
        assert servers[1]["maintenance"] is True
        invoke("prepare_cloud_join", accountId=owner, serverId="preview-main", profileId="preview-profile")
        assert invoke("delete_cloud_item", **skin, expectedRevision=revision) is True
        assert not errors, errors
        print("PASS account creation, approvals, selections, slots, revisions, shared models and isolation")
finally:
    service.terminate()
    service.wait(timeout=10)
