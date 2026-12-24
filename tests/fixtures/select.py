"""Drive the launcher's custom dropdowns.

The launcher renders its own listbox (a button plus a portalled `role="listbox"`)
instead of a native <select>, so Playwright's select_option cannot be used: open
the trigger, then click the option that carries the wanted data-value.
"""
from playwright.sync_api import expect


def choose(page, label, value):
    page.get_by_label(label).click()
    listbox = page.get_by_role("listbox", name=label)
    expect(listbox).to_be_visible()
    listbox.locator(f'[data-value="{value}"]').click()
    expect(listbox).to_have_count(0)
