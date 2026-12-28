"""Run the local preview flow in CI and check that the production build excludes it."""
from pathlib import Path
from runpy import run_path

assets = list(Path("dist/assets").glob("*.js"))
assert assets, "Run npm run build first"
for asset in assets:
    bundle = asset.read_bytes()
    for marker in (b"linked_account", b"save_cloud_item", b"Local simulation"):
        assert marker not in bundle, f"Preview marker {marker!r} in {asset}"
print("PASS cloud preview excluded from production JavaScript")
run_path("tests/cloud_preview.py", run_name="__main__")
