#!/usr/bin/env bash
set -euo pipefail

input=$(realpath "$1")
appimagetool=$(realpath "$2")
output=$(realpath -m "$3")
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
cd "$work"

"$input" --appimage-extract >/dev/null
head -c "$("$input" --appimage-offset)" "$input" > runtime-x86_64

appdir="$work/TwilightLauncher.AppDir"
mkdir -p "$appdir/usr/bin"
install -m 755 squashfs-root/usr/bin/twilight-launcher "$appdir/usr/bin/twilight-launcher"
strip --strip-unneeded "$appdir/usr/bin/twilight-launcher"
cp squashfs-root/TwilightLauncher.desktop "$appdir/twilight-launcher.desktop"
cp squashfs-root/twilight-launcher.png "$appdir/twilight-launcher.png"

cat > "$appdir/AppRun" <<'EOF'
#!/bin/sh
set -eu
appdir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
exec "$appdir/usr/bin/twilight-launcher" "$@"
EOF
chmod +x "$appdir/AppRun"

ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$appimagetool" --runtime-file runtime-x86_64 "$appdir" "$output"
size=$(stat -c %s "$output")
if (( size > 30000000 )); then
    echo "AppImage is $size bytes, exceeding the 30 MB limit." >&2
    exit 1
fi

rm -rf -- squashfs-root
"$output" --appimage-extract >/dev/null
test -x squashfs-root/AppRun
test -x squashfs-root/usr/bin/twilight-launcher
echo "AppImage size: $size bytes"
