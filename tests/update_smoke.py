"""Exercise the update dialog and notification center without installing a release."""
from playwright.sync_api import expect
from fixtures.browser import browser_page, bundle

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
    if (cmd === 'restart_to_update') { window.restarted = true; return; }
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
script = bundle(fixture)
with browser_page() as page:
    page.set_default_timeout(4000)
    page.route("http://localhost/**", lambda route: route.fulfill(content_type='text/html', body='<div id="root"></div>'))
    page.goto("http://localhost/")
    page.add_script_tag(content=script)

    def click(name):
        page.get_by_role('button', name=name, exact=True).click()

    dialog = page.get_by_role("dialog")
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
    # A stalled GitHub request must not block the launcher.
    page.evaluate("window.slow=true")
    page.add_script_tag(content=script)
    page.wait_for_function("window.finishCheck !== undefined")
    expect(page.get_by_text("Loading launcher")).to_have_count(0)
    expect(page.get_by_role("button", name="Notifications")).to_be_visible()
    expect(dialog).to_have_count(0)
    page.evaluate("finishCheck()")
    expect(dialog).to_be_visible()
    assert page.evaluate("checks === 1 && attempts.length === 0")
    page.evaluate("window.slow=false; window.release.manual_only=true; window.dispatchEvent(new Event('twilight:check-update'))")
    expect(dialog.get_by_role("button", name="Open GitHub")).to_be_visible()
    expect(dialog.get_by_role("button", name="Download update")).to_have_count(0)
    page.evaluate("window.release={...release, signed:true, manual_only:false}; window.dispatchEvent(new Event('twilight:check-update'))")
    click("Download update")
    page.evaluate("attempts[0].resolve('ready')")
    expect(dialog).to_contain_text("Verified and ready")
    click("Restart to update")
    assert page.evaluate("window.restarted")
    for automatic in [False, True]:
        page.reload()
        page.evaluate("window.slow=true")
        page.add_script_tag(content=script)
        page.wait_for_function("window.finishCheck !== undefined")
        page.evaluate("auto => { release.signed=true; release.automatic=auto; finishCheck() }", automatic)
        if automatic:
            page.wait_for_function("attempts.length === 1")
            page.evaluate("attempts[0].resolve('ready')")
            click('Notifications')
            expect(page.get_by_text('is ready.', exact=False)).to_be_visible()
        else:
            click('Notifications')
            expect(page.get_by_text('paused on this connection', exact=False)).to_be_visible()
            assert page.evaluate("attempts.length === 0")
        expect(dialog).to_have_count(0)

    page.reload()
    page.evaluate("window.slow=true")
    page.add_script_tag(content=script)
    page.wait_for_function("window.finishCheck !== undefined")
    page.evaluate("window.slow=false; release.signed=true; release.automatic=true; finishCheck()")
    page.wait_for_function("attempts.length === 1")
    page.evaluate("attempts[0].reject('Release metadata temporarily unavailable')")
    click('Notifications')
    click('Details')
    expect(dialog).to_contain_text("Release metadata temporarily unavailable")
    click('Retry')
    page.wait_for_function("attempts.length === 2")
    page.evaluate("attempts[1].send('signature')")
    expect(dialog).to_contain_text("Checking installer signature")
    page.evaluate("attempts[1].reject('Invalid installer signature')")
    expect(dialog).to_contain_text("Invalid installer signature")
    assert "Invalid installer signature" not in page.evaluate("localStorage.getItem('twilight.alerts.v1')")

with browser_page() as page:
    page.route("http://localhost/**", lambda route: route.fulfill(content_type="text/html", body="<body></body>"))
    page.goto("http://localhost/")
    page.add_script_tag(content=bundle("""
        import './src/components/ToastStack';
        import {notify, notifications} from './src/lib/notifications';
        const stack = document.createElement('twilight-toasts');
        document.body.append(stack);
        notifications.onToast((...args) => stack.push(...args));
        notify('Failed', {label:'Retry',run:()=>{}}, {id:'updater',tone:'error'});
        notify('Ready', undefined, {id:'updater',tone:'success'});
        notify('Restart now', {label:'Restart',run:()=>{}}, {id:'installer',sticky:true});
        notify('Install failed', undefined, {id:'installer',quiet:true,persistent:true});
        notify('Saved');
        notify('Saved');
    """))
    expect(page.locator('.toast-row')).to_have_count(2)
    expect(page.get_by_text('Ready')).to_be_visible()
    expect(page.get_by_role('button', name='Retry')).to_have_count(0)
    expect(page.get_by_role('button', name='Restart')).to_have_count(0)
    expect(page.get_by_text('Install failed')).to_have_count(0)
    assert page.evaluate("JSON.parse(localStorage.getItem('twilight.alerts.v1')).some(n => n.id === 'installer' && n.text === 'Install failed')")
