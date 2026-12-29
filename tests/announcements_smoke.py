"""One-time launcher announcements against the preview fixture.

The fixture serves the "latest announcement" from localStorage
(`twilight_test_announcement`) and filters opt-out/seen/expiry the way the
native command does, counting every check so opt-out (no requests) is
observable.
"""
from playwright.sync_api import expect
from fixtures.browser import preview

STATE = "twilight_launcher_web_state_v1"
ANNOUNCEMENT = "twilight_test_announcement"
CHECKS = "twilight_test_announcement_checks"


def notice(page, **overrides):
    value = {
        "id": "ann-1",
        "title": "Maintenance tonight",
        "body": "Servers restart at 18:00 UTC.",
        "level": "warning",
        "created_at": "2026-12-28T10:00:00Z",
        "updated_at": "2026-12-28T11:00:00Z",
        "expires_at": None,
        "url": None,
    }
    value.update(overrides)
    page.evaluate(
        "([key, value]) => localStorage.setItem(key, JSON.stringify(value))",
        [ANNOUNCEMENT, value],
    )
    return value


def seen_keys(page):
    return page.evaluate(
        f"() => JSON.parse(localStorage.getItem('{STATE}'))?.settings?.seen_announcements ?? []"
    )


def check_count(page):
    return page.evaluate(f"() => Number(localStorage.getItem('{CHECKS}') ?? 0)")


with preview() as (page, base_url):
    page.goto(base_url)
    page.wait_for_function(f"localStorage.getItem('{STATE}')")
    # Seed one offline account so the main UI (and Settings) is reachable.
    # The seeded settings carry no announcements_enabled at all: the
    # feature must default to on for state written before it existed.
    page.evaluate(f"""() => {{
        const key = '{STATE}', s = JSON.parse(localStorage.getItem(key));
        s.accounts = [{{ id: 'TestOne', username: 'TestOne', uuid: 'TestOne', active: true,
            account_type: 'offline', official_capes: [] }}];
        s.profiles = [];
        localStorage.setItem(key, JSON.stringify(s));
        localStorage.setItem('{CHECKS}', '0');
    }}""")

    # Fresh launch with an unseen announcement: dialog, once.
    notice(page)
    page.reload()
    dialog = page.get_by_role("dialog", name="Maintenance tonight")
    expect(dialog).to_be_visible()
    expect(dialog).to_contain_text("Servers restart at 18:00 UTC.")
    assert check_count(page) >= 1
    dialog.get_by_role("button", name="Got it", exact=True).click()
    expect(dialog).to_have_count(0)
    assert "ann-1\u001f2026-12-28T11:00:00Z" in seen_keys(page)

    # Relaunch must not repeat it.
    page.reload()
    page.wait_for_timeout(1600)
    expect(page.get_by_role("dialog", name="Maintenance tonight")).to_have_count(0)

    # An edited announcement (new updated_at) is a new version and shows
    # again; its action button opens the link and completes the flow.
    notice(page, title="Event this weekend", updated_at="2026-12-28T12:00:00Z",
           url="https://example.com/event")
    page.reload()
    dialog = page.get_by_role("dialog", name="Event this weekend")
    expect(dialog).to_be_visible()
    dialog.get_by_role("button", name="Learn more", exact=True).click()
    expect(dialog).to_have_count(0)
    assert page.evaluate("window.lastProjectLink") == "https://example.com/event"
    assert "ann-1\u001f2026-12-28T12:00:00Z" in seen_keys(page)

    # While a game is "running" (the root carries data-game-mode), a new
    # announcement is a banner, not a modal; Read opens it, and opening
    # already completes the one-time flow.
    notice(page, id="ann-5", title="Double XP all weekend", level="info",
           updated_at="2026-12-28T13:00:00Z")
    page.reload()
    page.evaluate("""() => {
        const hold = () => document.documentElement.setAttribute("data-game-mode", "");
        hold();
        window.__holdGameMode = setInterval(hold, 50);
    }""")
    banner = page.get_by_role("region", name="Announcement")
    expect(banner).to_be_visible()
    expect(banner).to_contain_text("Double XP all weekend")
    expect(page.get_by_role("dialog", name="Double XP all weekend")).to_have_count(0)
    banner.get_by_role("button", name="Read", exact=True).click()
    dialog = page.get_by_role("dialog", name="Double XP all weekend")
    expect(dialog).to_be_visible()
    assert "ann-5\u001f2026-12-28T13:00:00Z" in seen_keys(page), "opening the banner completes it"
    dialog.get_by_role("button", name="Got it", exact=True).click()
    expect(dialog).to_have_count(0)
    page.evaluate("() => clearInterval(window.__holdGameMode)")
    page.reload()
    page.wait_for_timeout(1600)
    expect(page.get_by_role("region", name="Announcement")).to_have_count(0)
    expect(page.get_by_role("dialog", name="Double XP all weekend")).to_have_count(0)

    # Opting out stops polling entirely and shows nothing new, offline too
    # (the toggle is a plain saved setting).
    page.get_by_role("button", name="Settings", exact=True).click()
    toggle = page.get_by_role("switch", name="Show announcements")
    expect(toggle).to_be_visible()
    expect(toggle).to_have_attribute("aria-checked", "true")
    toggle.click()
    page.wait_for_function(
        f"JSON.parse(localStorage.getItem('{STATE}')).settings.announcements_enabled === false"
    )
    expect(toggle).to_have_attribute("aria-checked", "false")
    notice(page, id="ann-3", title="While you were out", updated_at="2026-12-28T14:00:00Z")
    checks = check_count(page)
    page.wait_for_timeout(1800)
    expect(page.get_by_role("dialog", name="While you were out")).to_have_count(0)
    assert check_count(page) == checks, "no announcement requests while opted out"

    # Turning it back on resumes checking and shows the unseen latest.
    toggle.click()
    page.wait_for_function(
        f"JSON.parse(localStorage.getItem('{STATE}')).settings.announcements_enabled === true"
    )
    dialog = page.get_by_role("dialog", name="While you were out")
    expect(dialog).to_be_visible()
    dialog.get_by_role("button", name="Got it", exact=True).click()
    assert "ann-3\u001f2026-12-28T14:00:00Z" in seen_keys(page)

    # Expired announcements are never shown.
    notice(page, id="ann-4", title="Long gone", expires_at="2020-01-01T00:00:00Z",
           updated_at="2026-12-28T15:00:00Z")
    page.reload()
    page.wait_for_timeout(1600)
    expect(page.get_by_role("dialog", name="Long gone")).to_have_count(0)

    # A failing backend check leaves the launcher fully usable.
    page.evaluate(f"() => localStorage.setItem('{ANNOUNCEMENT}', '\"network-failure\"')")
    page.reload()
    expect(page.get_by_role("button", name="Home", exact=True)).to_be_visible()
    page.wait_for_timeout(1600)
    expect(page.get_by_role("dialog")).to_have_count(0)
    print("PASS announcements: default-on once-only dialog, banner while playing, opt-out stops checks, re-enable resumes, expiry and failures ignored")
