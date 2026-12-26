"""Launch an isolated smoke-test page and always release its browser and server."""
import os
import shutil
import subprocess
from contextlib import contextmanager
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread

from playwright.sync_api import sync_playwright


def bundle(jsx):
    return subprocess.run(
        ["node_modules/.bin/esbuild", "--bundle", "--loader=jsx", "--jsx=automatic", "--loader:.css=empty"],
        input=jsx, text=True, stdout=subprocess.PIPE, check=True,
    ).stdout


@contextmanager
def browser_page(**options):
    executable = os.getenv("CHROME_BIN") or shutil.which("google-chrome")
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=executable)
        try:
            yield browser.new_page(**options)
        finally:
            browser.close()


@contextmanager
def preview(**options):
    handler = partial(SimpleHTTPRequestHandler, directory="dist")
    with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server, browser_page(**options) as page:
        page.add_init_script(path="tests/fixtures/desktop.js")
        Thread(target=server.serve_forever, daemon=True).start()
        try:
            yield page, f"http://127.0.0.1:{server.server_port}"
        finally:
            server.shutdown()
