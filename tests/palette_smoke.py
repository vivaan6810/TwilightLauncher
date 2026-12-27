"""Exercise the Ctrl+K command palette in the built preview."""
from playwright.sync_api import expect
from fixtures.browser import preview

with preview() as (page, base_url):
    page.goto(base_url)
    page.wait_for_function("localStorage.getItem('twilight_launcher_web_state_v1')")
    page.evaluate("""() => {
      const key = 'twilight_launcher_web_state_v1', s = JSON.parse(localStorage.getItem(key));
      s.accounts = [{id: 'Solo', username: 'Solo', uuid: 'Solo', active: true, account_type: 'offline', official_capes: []}];
      s.profiles = [{id: 'Fresh', name: 'Fresh', mc_version: '1.21.4', loader: 'none', icon: 'cube',
        last_played: null, custom_jvm_args: [], allocated_ram_mb: 4096}];
      localStorage.setItem(key, JSON.stringify(s));
    }""")
    page.reload()

    # The sidebar control is the mouse route; Ctrl+K is the keyboard one.
    trigger = page.get_by_role("button", name="Search", exact=False).first
    expect(trigger).to_be_visible()
    # A keyboard user opens the palette from wherever they already were, so the
    # trigger has to be what gets the keyboard back.
    trigger.focus()
    assert trigger.get_attribute("aria-keyshortcuts") == "Control+K Meta+K"

    # Opening lands in the search field, and the field owns the highlight.
    page.keyboard.press("Control+k")
    dialog = page.get_by_role("dialog", name="Command palette")
    expect(dialog).to_be_visible()
    search = page.get_by_role("combobox", name="Search commands")
    expect(search).to_be_focused()
    expect(page.locator("body")).to_have_css("overflow", "hidden")

    items = page.get_by_role("option")
    assert items.count() > 3, "commands are listed"
    # A visible mask span can still be blank when its SVG fails to load.
    for menu, role in [(page.locator("nav"), "button"), (dialog, "option")]:
        profiles = menu.get_by_role(role, name="Profiles")
        expect(profiles.locator("svg.lucide-box")).to_be_visible()
        if role == "button":
            expect(menu.get_by_text("Statistics")).to_have_count(0)
            continue
        chart = menu.get_by_role(role, name="Statistics").locator('[style*="chart-column-big.svg"]')
        expect(chart).to_be_visible()
        assert chart.evaluate("""async icon => {
            const image = new Image();
            image.src = "/launcher-icons/chart-column-big.svg";
            if (getComputedStyle(icon).maskImage !== `url("${image.src}")`) return false;
            await image.decode();
            const ctx = document.createElement("canvas").getContext("2d");
            ctx.drawImage(image, 0, 0, 16, 16);
            return ctx.getImageData(0, 0, 16, 16).data.some(value => value !== 0);
        }"""), "Statistics must use a drawable chart mask"
    first = items.first
    assert first.get_attribute("aria-selected") == "true"
    assert search.get_attribute("aria-activedescendant") == first.get_attribute("id"), \
        "the field points at the highlighted command"

    # Arrow down moves the highlight and wraps at the end.
    page.keyboard.press("ArrowDown")
    assert items.nth(1).get_attribute("aria-selected") == "true"
    assert items.first.get_attribute("aria-selected") == "false"
    assert search.get_attribute("aria-activedescendant") == items.nth(1).get_attribute("id"), \
        "the field follows the highlight down"
    page.keyboard.press("ArrowUp")
    page.keyboard.press("ArrowUp")
    assert items.last.get_attribute("aria-selected") == "true", "arrow up wraps to the end"
    assert search.get_attribute("aria-activedescendant") == items.last.get_attribute("id"), \
        "the field follows the highlight round the end"

    # Tab stays in the palette: the overlay covers the window but not its focus
    # order, so walking out of it would land on controls hidden behind it.
    page.keyboard.press("Tab")
    expect(search).to_be_focused()

    # Filtering resets the highlight to the first match.
    search.fill("setings")
    expect(page.get_by_role("option", name="Settings Preferences")).to_be_visible()
    search.fill("Saves")
    expect(page.get_by_role("option")).to_have_count(1)
    assert page.get_by_role("option").first.get_attribute("aria-selected") == "true"

    # Enter runs the command, closes the palette and gives the keyboard back.
    page.keyboard.press("Enter")
    expect(dialog).to_be_hidden()
    expect(page.get_by_role("heading", name="Saves", exact=True).first).to_be_visible()
    expect(trigger).to_be_focused()
    assert page.evaluate("document.body.style.overflow === ''"), "page scrolling is restored"

    # Escape closes without running anything.
    page.keyboard.press("Control+k")
    expect(dialog).to_be_visible()
    page.keyboard.press("Escape")
    expect(dialog).to_be_hidden()
    # Escape closes; it does not run whatever was highlighted.
    expect(page.get_by_role("heading", name="Saves", exact=True).first).to_be_visible()

    # A palette opened over a native modal dialog would sit under the top layer and
    # eat the keys invisibly, so the shortcut stands down while one is open.
    page.evaluate("""() => {
      const dialog = document.createElement('dialog');
      dialog.id = 'smoke-modal';
      dialog.textContent = 'modal';
      document.body.appendChild(dialog);
      dialog.showModal();
    }""")
    page.keyboard.press("Control+k")
    expect(dialog).to_be_hidden()
    page.evaluate("document.getElementById('smoke-modal').close()")
    page.keyboard.press("Control+k")
    expect(dialog).to_be_visible()
    page.keyboard.press("Escape")

    print("PASS command palette: focus, highlight, wrap, tab trap, filter, run, close and the modal guard")
