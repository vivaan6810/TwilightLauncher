"""Exercise the update dialog and notification center without installing a release."""
import os
import shutil
import subprocess
from playwright.sync_api import expect, sync_playwright

fixture = """
import React from 'react';
import {createRoot} from 'react-dom/client';
import {LauncherStartup} from './src/components/UpdatePrompt';
import {NotificationCenter} from './src/components/NotificationCenter';
const total = 100 * 1024 * 1024;
window.release = {version:'1.4.0', package:'TwilightLauncher-x86_64.AppImage', size:total, changelog:'Changes'};
window.attempts = [];
window.checks = 0;
window.__TAURI_INTERNALS__ = {
  transformCallback: () => 1,
  invoke: async (cmd,args) => {
    if (cmd === 'check_update') {
      window.checks++;
      if (window.slow) await new Promise(resolve => window.finishCheck = resolve);
      return structuredClone(window.release);
    }
    if (cmd === 'download_windows_updater') { window.manual = true; return; }
    if (cmd === 'can_restore_appimage') return false;
    if (cmd === 'install_update') return new Promise((resolve,reject) => {
      const send = (stage, percent=25) => args.progress.onmessage({stage,total,downloaded:percent*total/100,speed:total/20});
      attempts.push({ resolve, reject, send, id:args.requestId, version:args.version });
      send('downloading');
    });
    if (cmd === 'cancel_update') {
      const current = attempts.at(-1);
      if (!current.id || args.requestId !== current.id) throw Error('Wrong transfer');
      current.resolve('cancelled');
      return;
    }
    throw Error(cmd);
  }
};
createRoot(document.querySelector('#root')).render(<React.StrictMode><LauncherStartup>{starting => starting ? "Loading launcher" : <NotificationCenter/>}</LauncherStartup></React.StrictMode>);
"""
script = subprocess.run(["node_modules/.bin/esbuild", "--bundle", "--loader=jsx", "--jsx=automatic"],
    input=fixture, text=True, capture_output=True, check=True).stdout
with sync_playwright() as pw:
    browser = pw.chromium.launch(executable_path=os.environ.get("CHROME_BIN") or shutil.which("google-chrome"))
    page = browser.new_page()
    page.set_default_timeout(4000)
    page.route("http://localhost/**", lambda route: route.fulfill(content_type='text/html', body='<div id="root"></div>'))
    page.goto("http://localhost/")
    page.add_script_tag(content=script)

    def click(name):
        page.get_by_role('button', name=name, exact=True).click()

    dialog = page.get_by_role("dialog")
    expect(page.get_by_text("Loading launcher")).to_be_visible()
    expect(dialog).to_have_count(0)
    expect(dialog).to_be_visible()
    assert page.evaluate("checks === 1 && attempts.length === 0")
    click("Download update")
    expect(dialog).to_contain_text("25.0 MiB / 100.0 MiB")
    expect(dialog).to_contain_text("5.0 MiB/s")
    expect(dialog).to_contain_text("≈ 15s left")
    expect(dialog).to_contain_text("Waiting for data", timeout=8500)
    expect(dialog).not_to_contain_text("15s left")
    click("Run in background")
    page.evaluate("attempts[0].send('downloading', 50)")
    click("Notifications")
    expect(page.get_by_role('progressbar')).to_have_attribute('aria-valuenow', '50')
    click("Details")
    click("Cancel download")
    expect(dialog).to_contain_text("Download cancelled")
    click("Download update")
    page.evaluate("attempts[0].send('downloading', 90)")
    expect(dialog).to_contain_text("25%")
    page.evaluate("attempts[1].reject('Network error')")
    expect(dialog).to_contain_text("Network error")
    assert "Update failed" in page.evaluate("localStorage.getItem('twilight.alerts.v1')")
    assert "Network error" not in page.evaluate("localStorage.getItem('twilight.alerts.v1')")
    page.evaluate("release.version='1.4.1'")
    click("Retry")
    expect(dialog).to_contain_text("1.4.1")
    assert page.evaluate("attempts.length") == 2
    click("Download update")
    page.wait_for_function("attempts.length === 3")
    assert page.evaluate("attempts.map(a => a.version)") == ["1.4.0", "1.4.0", "1.4.1"]
    page.evaluate("attempts[2].send('verifying',100)")
    expect(dialog).to_contain_text("Verifying SHA-256")
    expect(page.get_by_role('button', name='Cancel download')).to_have_count(0)
    click("Run in background")
    page.evaluate("attempts[2].resolve('appimage')")
    click("Notifications")
    expect(page.get_by_text("AppImage updated.", exact=False)).to_be_visible()
    click("Clear all")
    expect(page.get_by_text("No notifications yet.")).to_be_visible()
    click("Close notifications")
    page.evaluate("window.release=null; window.dispatchEvent(new Event('twilight:check-update'))")
    expect(dialog).to_contain_text("No newer compatible release")
    page.evaluate("""window.release = {native:true,version:'1.7.5',package:'TwilightLauncher-portable-x64.exe',size:1024};
        window.dispatchEvent(new Event('twilight:check-update'))""")
    expect(dialog).to_contain_text("restart automatically")
    click("Download update")
    page.wait_for_function("attempts.length === 4")
    page.evaluate("attempts[3].reject('Missing updater SHA-256 checksum.')")
    expect(dialog).to_contain_text("Updater unavailable")
    assert not page.evaluate("window.manual")
    click("Download Updater")
    assert page.evaluate("window.manual")
    click("Later")
    expect(dialog).to_have_count(0)
    page.evaluate("release.previous_failure=true; window.dispatchEvent(new Event('twilight:check-update'))")
    expect(dialog).to_contain_text("The last update")
    click("Retry")
    page.wait_for_function("attempts.length === 5")
    expect(dialog.get_by_role("button", name="Download Updater")).to_have_count(0)
    page.evaluate("attempts[4].resolve('restarting')")
    expect(dialog).to_contain_text("Restarting Twilight")
    page.reload()
    # Freeze time before React schedules the startup timers. Otherwise real time
    # between assertions also counts toward the 1,200 ms minimum.
    page.clock.install(time=1700000000)
    page.clock.pause_at(1700000060)
    page.evaluate("window.slow=true")
    page.add_script_tag(content=script)
    expect(page.get_by_text("Loading launcher")).to_be_visible()
    expect(dialog).to_have_count(0)
    # Just before the 1.2s startup minimum the check is still pending, so the
    # loading screen must remain and no dialog may appear.
    page.clock.fast_forward(1199)
    expect(page.get_by_text("Loading launcher")).to_be_visible()
    expect(dialog).to_have_count(0)
    # Finishing the check early must not dismiss loading before 1.2s elapses.
    page.evaluate("finishCheck()")
    expect(dialog).to_have_count(0)
    page.clock.fast_forward(1)
    expect(dialog).to_be_visible()
    assert page.evaluate("checks === 1 && attempts.length === 0")
    browser.close()
