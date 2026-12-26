"""Regression for cached Microsoft capes appearing as extra custom cards."""
from playwright.sync_api import expect
from fixtures.browser import preview

with preview() as (page, url):
    page.goto(url)
    page.wait_for_function("localStorage.getItem('twilight_launcher_web_state_v1')")
    page.evaluate("""() => {
        const key = 'twilight_launcher_web_state_v1', state = JSON.parse(localStorage.getItem(key));
        const cape = {alias:'Builder', id:'builder', url:'https://textures.minecraft.net/texture/'+'a'.repeat(64)};
        const item = {kind:'cape', name:'Builder', sha256:'a'.repeat(64), preview_data_url:'data:image/png;base64,AA=='};
        state.wardrobe = [item, {...item}, {...item, name:'Copper', sha256:'b'.repeat(64), cape_url:'http://textures.minecraft.net/texture/legacy'},
          {...item, name:'Builder', sha256:'c'.repeat(64)}];
        state.accounts = [{id:'owner', username:'Owner', uuid:'owner', active:true, account_type:'microsoft',
          official_cape_id:'builder', official_capes:[cape, cape, {...cape,id:'copper',alias:'Copper',
            url:'https://textures.minecraft.net/texture/legacy'}]}];
        localStorage.setItem(key, JSON.stringify(state));
    }""")
    for mode in ["official", "custom", "offline"]:
        page.evaluate("""mode => {
          const key='twilight_launcher_web_state_v1', state=JSON.parse(localStorage.getItem(key));
          const account=state.accounts[0];
          if(mode==='custom') account.custom_cape_sha256='a'.repeat(64);
          if(mode==='offline') account.account_type='offline';
          localStorage.setItem(key, JSON.stringify(state));
        }""", mode)
        page.reload()
        page.get_by_role("button", name="Wardrobe", exact=True).click()
        expect(page.get_by_text("Builder", exact=True)).to_have_count(2)
        expect(page.get_by_text("Copper", exact=True)).to_have_count(1)
        expect(page.get_by_text("Equipped", exact=True)).to_have_count(1)
        expect(page.get_by_label("Edit Builder", exact=True)).to_have_count(2)
        assert page.evaluate("JSON.parse(localStorage.twilight_launcher_web_state_v1).wardrobe.length") == 4
        page.evaluate("""() => {
          const bridge = window.__TAURI_INTERNALS__, invoke = bridge.invoke;
          bridge.invoke = (cmd, args) => {
            if (!['select_official_cape_cmd','equip_existing_wardrobe_item'].includes(cmd)) return invoke(cmd,args);
            window.selection = {cmd, ...args};
            return Promise.resolve(JSON.parse(localStorage.twilight_launcher_web_state_v1));
          };
        }""")
        page.get_by_text("Copper", exact=True).click()
        selected = page.evaluate("window.selection")
        assert selected["accountId"] == "owner"
        if mode == "offline":
            assert selected["cmd"] == "equip_existing_wardrobe_item" and selected["sha256"] == "b" * 64
        else:
            assert selected["cmd"] == "select_official_cape_cmd" and selected["capeId"] == "copper"
        print("PASS", mode)
