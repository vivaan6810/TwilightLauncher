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
        page.set_default_timeout(8000)
        errors = []
        page.on("pageerror", lambda error: errors.append(str(error)))
        page.goto(origin)
        page.wait_for_function("localStorage.getItem('twilight_launcher_web_state_v1')")
        page.evaluate("""() => {
          const key = 'twilight_launcher_web_state_v1', state = JSON.parse(localStorage.getItem(key));
          state.accounts = ['TestOne','TestTwo','Premium'].map((username,i) => ({
            id:username, username, uuid:username, active:i===0, account_type:i===2?'microsoft':'offline', official_capes:[]
          }));
          const c = document.createElement('canvas');
          c.width = c.height = 64;
          state.wardrobe = ['Red', 'Blue', 'Cape'].map((name,i) => {
            if (i===2) c.height = 32;
            const ctx = c.getContext('2d');
            ctx.fillStyle = i===0 ? 'red' : 'blue';
            ctx.fillRect(0,0,64,c.height);
            return {name, kind:i===2?'cape':'skin', sha256:name, variant:'classic', preview_data_url:c.toDataURL()};
          });
          localStorage.setItem(key,JSON.stringify(state));
        }""")
        page.reload()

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

        click("Choose Minecraft account")
        click("Secure your account")
        authorize().get_by_text("Deny", exact=True).click()
        expect(page.get_by_text("Approval denied.", exact=False)).to_be_visible()
        tab = authorize()
        with tab.expect_event("close"):
            page.keyboard.press("Escape")
        if button("Choose Minecraft account").get_attribute("aria-expanded") == "false":
            click("Choose Minecraft account")
        click("Secure your account")
        authorize().get_by_text("Approve", exact=True).click()
        expect(button("Unlink this device")).to_be_visible()
        close()
        click("Wardrobe")
        click("Cloud skin")
        click("Save to cloud")
        expect(page.get_by_text("Cloud skin · Red")).to_be_visible()
        page.get_by_label("Local skin", exact=True).select_option("Blue")
        click("Replace cloud skin")
        expect(page.get_by_text("Cloud skin · Blue")).to_be_visible()
        close()
        click("Cloud cape")
        click("Save to cloud")
        expect(page.get_by_text("Cloud cape · Cape")).to_be_visible()
        close()
        click("Cloud skin")
        click("Restore and equip")
        expect(page.get_by_text("Added to your wardrobe and equipped.")).to_be_visible()
        close()
        state = page.evaluate("JSON.parse(localStorage.getItem('twilight_launcher_web_state_v1'))")
        assert state['accounts'][0]['skin_sha256'] == 'Blue'
        assert len(state['wardrobe']) == 3
        click("Choose Minecraft account")
        click("TestTwo")
        click("Cloud skin")
        expect(button("Continue in browser")).to_be_visible()
        close()
        click("Choose Minecraft account")
        click("Premium")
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
        assert not errors, errors
        print("PASS approval, denial, cancellation, both slots, replacement, restore, unlink and account isolation")
finally:
    service.terminate()
    service.wait(timeout=10)
