"""Run the browser-simulation flow in CI and check it stays out of production.

The native cloud client is production code (the IPC names it uses belong in
the bundle), so this check rejects only simulation-specific markers: copy
that exists solely behind the preview build flag, and the browser fixture's
storage key. Real cloud UI stays hidden at runtime while no API endpoint is
configured in settings.
"""
from pathlib import Path
from runpy import run_path

assets = list(Path("dist/assets").glob("*.js"))
assert assets, "Run npm run build first"
for asset in assets:
    bundle = asset.read_bytes()
    for marker in (b"Local simulation", b"No online account or files will change",
                   b"Linked for this preview", b"twilight_launcher_web_state_v1"):
        assert marker not in bundle, f"Simulation marker {marker!r} in {asset}"
print("PASS cloud simulation excluded from production JavaScript")
run_path("tests/cloud_preview.py", run_name="__main__")
