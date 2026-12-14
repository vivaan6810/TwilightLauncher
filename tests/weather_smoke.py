"""Check the built launcher's sweep against the CSS blade, including its random start phase."""
import base64
import os
import shutil
import threading
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer

from playwright.sync_api import expect, sync_playwright


def check_tool(page):
    bot = page.locator(".weather-sweeper")
    bot.evaluate("""bot => {
        const sweep = bot.getAnimations().find(a => a.animationName === "sweep");
        sweep.pause();
        const timing = sweep.effect.getTiming();
        sweep.currentTime = 230000 + timing.delay + timing.duration;
    }""")
    box = bot.bounding_box()
    head = bot.locator(".tool .head")
    rest = head.bounding_box()["y"]
    page.mouse.move(box["x"] + 15, box["y"] + 12)
    page.wait_for_function("""y =>
        document.querySelector('.weather-sweeper .head').getBoundingClientRect().y < y - 3
    """, arg=rest, timeout=2000)
    page.mouse.move(0, 0)
    page.wait_for_function("""y =>
        Math.abs(document.querySelector('.weather-sweeper .head').getBoundingClientRect().y - y) < .1
    """, arg=rest, timeout=2000)


server = ThreadingHTTPServer(("127.0.0.1", 0), partial(SimpleHTTPRequestHandler, directory="dist"))
threading.Thread(target=server.serve_forever, daemon=True).start()
with sync_playwright() as pw:
    browser = pw.chromium.launch(executable_path=os.getenv("CHROME_BIN") or shutil.which("google-chrome"))
    page = browser.new_page(viewport={"width": 1100, "height": 700})
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    url = f"http://127.0.0.1:{server.server_port}/?weather="
    canvas = page.locator(".weather-sweep-ground")
    for kind in ("petals", "leaves", "rain"):
        page.goto(url + kind)
        page.wait_for_function("localStorage.getItem('twilight_launcher_web_state_v1')")
        expect(page.get_by_role("heading", name="Welcome to Twilight Launcher")).to_be_visible()
        expect(canvas).to_be_visible()
        # Freeze the robot at two points in its pass and read the painted strip.
        for seconds in (222, 237):
            page.evaluate("""seconds => {
                const bot = document.querySelector('.weather-sweeper');
                const sweep = bot.getAnimations().find(a => a.animationName === 'sweep');
                sweep.pause();
                const timing = sweep.effect.getTiming();
                sweep.currentTime = seconds * 1000 + timing.delay + timing.duration;
            }""", seconds)
            page.wait_for_function("""() => {
                const canvas = document.querySelector('.weather-sweep-ground');
                const edge = Math.round(document.querySelector('.weather-sweeper').getBoundingClientRect().right);
                const ctx = canvas.getContext('2d');
                const painted = (x, y, w, h) => ctx.getImageData(x,y,w,h).data.some(v => v);
                return edge > 50 && !painted(0,0,edge-24,64) &&
                    painted(edge,40,48,24) && !painted(edge,0,80,32);
            }""", timeout=4000)
        check_tool(page)
        page.emulate_media(reduced_motion="reduce")
        expect(canvas).to_be_hidden()
        page.emulate_media(reduced_motion="no-preference")
        expect(canvas).to_be_visible()
        page.evaluate("document.documentElement.dataset.gameMode = ''")
        expect(canvas).to_be_hidden()
        page.evaluate("delete document.documentElement.dataset.gameMode")
        expect(canvas).to_be_visible()
    page.goto(url + "snow")
    expect(page.get_by_role("heading", name="Welcome to Twilight Launcher")).to_be_visible()
    expect(page.locator(".ploughed-snow")).to_have_count(1)
    # Isolate the ground so flakes, scenery and the blade cannot count as snow.
    style = page.add_style_tag(content="""
        .launcher-shell > :not(.weather), .weather > :not(.weather-cycle),
        .weather-cycle > :not(.weather-pile) { visibility: hidden !important }
        .weather-cycle { background: black !important }
    """)
    depths = []
    for seconds in (80, 202, 230, 254):
        page.locator(".weather-pile").evaluate("""(pile, seconds) => {
            const animation = pile.getAnimations().find(a => a.animationName === 'gather-and-clear');
            animation.pause();
            const {duration, delay} = animation.effect.getTiming();
            animation.currentTime = duration + delay + seconds * 1000;
        }""", seconds)
        frame = page.locator(".weather-cycle").screenshot()
        # Decode the actual screenshot in Chromium without an extra image dependency.
        depths.append(page.evaluate("""async png => {
            const image = new Image();
            image.src = 'data:image/png;base64,' + png;
            await image.decode();
            const {width, height} = image;
            const canvas = document.createElement('canvas');
            canvas.width = width;
            canvas.height = height;
            const ctx = canvas.getContext('2d');
            ctx.drawImage(image, 0, 0);
            const pixels = ctx.getImageData(0, 0, width, height).data;
            return Array.from({length: 40}, (_, i) => {
                const x = Math.floor((i + 0.5) * width / 40);
                for (let y = 0; y < height; y++) {
                    if (pixels[4 * (y * width + x) + 2] > 100) return height - y;
                }
                return 0;
            });
        }""", base64.b64encode(frame).decode("ascii")))
    style.evaluate("node => node.remove()")
    early, full, sweeping, cleared = depths
    assert 0 < max(early) < max(full)
    assert max(full) - min(full) >= 3
    assert not any(sweeping[:12]) and any(sweeping[-12:])
    assert not any(cleared)
    expect(canvas).to_have_count(0)
    check_tool(page)
    assert not errors, errors
    browser.close()
server.shutdown()
print("PASS tool lifts, low sweep profile, reduced motion, game mode and snow")
