from pathlib import Path
from playwright.sync_api import expect
from fixtures.browser import browser_page, bundle

script = bundle("""
import React from "react";
import {createRoot} from "react-dom/client";
import {ProfileArtwork} from "./src/components/ProfileArtwork";
import {profileBanner} from "./src/lib/profileBanner";
window.art = mc_version => profileBanner({mc_version});
function Fixture(){
 const [profile, save] = React.useState({icon:"cube", mc_version:"1.21.10"});
 window.change = mc_version => save(p=>({...p, mc_version}));
 return <ProfileArtwork profile={profile} onSave={async next=>save(next)}/>;
}
createRoot(document.body).render(<Fixture/>);
""")
with browser_page() as page:
    page.set_content("<body></body>")
    page.add_script_tag(content=script)
    for file in Path("public/profile-banners").glob("*.webp"):
        assert page.evaluate("v=>art(v)", file.stem) == "/" + str(file.relative_to("public"))
    for version, expected in [("1.18.2","1.17"),("1.21.1","1.21"),("1.21.7","1.21.6"),
                              ("1.21.8","1.21.6"),("26.2.1","26.2"),("1.20.4","default")]:
        assert page.evaluate("v=>art(v)", version) == f"/profile-banners/{expected}.webp"
    reset = page.get_by_role("button", name="Reset to default")
    image = page.get_by_alt_text("Current profile banner")
    expect(image).to_have_attribute("src", "/profile-banners/1.21.9.webp")
    expect(reset).to_have_count(0)
    page.locator("input[type=file]").last.set_input_files("public/grass-block.png")
    expect(reset.locator("svg")).to_have_count(1)
    custom = image.get_attribute("src")
    assert custom.startswith("data:image/")
    page.evaluate("change('1.21.11')")
    expect(image).to_have_attribute("src", custom)
    reset.click()
    expect(image).to_have_attribute("src", "/profile-banners/1.21.11.webp")
    expect(reset).to_have_count(0)
    print("PASS version artwork, custom priority and reset")
