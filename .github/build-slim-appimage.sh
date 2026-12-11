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
launcher="$appdir/usr/bin/twilight-launcher"
if ! dependencies=$(LC_ALL=C ldd "$launcher" 2>&1); then
    printf '%s\n' "$dependencies" >&2
    exit 1
fi
missing=$(printf '%s\n' "$dependencies" | awk '/=> not found|version .* not found/ {print}')
if [ -n "$missing" ]; then
    message=$(printf '%s\n\n%s\n\n%s\n' \
        'Twilight Launcher Slim needs compatible system libraries.' \
        "$missing" \
        'Install WebKitGTK 4.1 and GTK 3 with your Linux package manager, or use the DEB/RPM to resolve dependencies.')
    printf '%s\n' "$message" >&2
    if command -v zenity >/dev/null 2>&1; then
        zenity --error --no-markup --title='Twilight Launcher' --text="$message" || :
    fi
    exit 1
fi
exec "$launcher" "$@"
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
dependencies=$(LC_ALL=C ldd squashfs-root/usr/bin/twilight-launcher)
if [[ "$dependencies" == *"not found"* ]]; then
    printf '%s\n' "$dependencies" >&2
    exit 1
fi
echo "AppImage size: $size bytes"
