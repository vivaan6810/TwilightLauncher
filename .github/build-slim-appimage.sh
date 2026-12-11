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
offer_restore() {
    if [ -z "${APPIMAGE:-}" ] || [ ! -f "$APPIMAGE.previous" ]; then return; fi
    printf 'Restore previous version: rename %s to %s.\n' "$APPIMAGE.previous" "$APPIMAGE" >&2
    question='Twilight could not start. Restore the previous AppImage?'
    if command -v zenity >/dev/null 2>&1; then
        zenity --question --title='Twilight Launcher' --text="$question" || return
    elif command -v kdialog >/dev/null 2>&1; then
        kdialog --title 'Twilight Launcher' --yesno "$question" || return
    elif command -v xmessage >/dev/null 2>&1; then
        xmessage -center -buttons 'Restore:0,Cancel:1' "$question" || return
    else
        return
    fi
    if ! command -v flock >/dev/null 2>&1; then
        printf 'Cannot restore automatically without flock. Use the rename above.\n' >&2
        return
    fi
    if ! (flock -n 9 && mv -f -- "$APPIMAGE.previous" "$APPIMAGE") 9>>"$APPIMAGE.update-lock"; then
        printf 'Could not restore the previous AppImage. Close other Twilight windows and retry.\n' >&2
    fi
}
check_only=false
if [ "${1:-}" = "--twilight-check-deps" ]; then check_only=true; fi
dependencies=$(LC_ALL=C ldd "$launcher" 2>&1) || load_error=$dependencies
missing=$(printf '%s\n' "$dependencies" | awk '/=> not found|version .* not found/ {print}')
missing=${load_error:-$missing}
if [ -n "$missing" ]; then
    distro=$(awk -F= '/^ID=/{gsub(/"/,"",$2); print $2; exit}' /etc/os-release 2>/dev/null || :)
    case "$distro" in
        arch|cachyos|endeavouros|manjaro) install_command='sudo pacman -S --needed webkit2gtk-4.1 gtk3' ;;
        debian|ubuntu|linuxmint|pop) install_command='sudo apt install libwebkit2gtk-4.1-0 libgtk-3-0' ;;
        fedora) install_command='sudo dnf install webkit2gtk4.1 gtk3' ;;
        opensuse*) install_command='sudo zypper install libwebkit2gtk-4_1-0 libgtk-3-0' ;;
        *) install_command='Install WebKitGTK 4.1 and GTK 3 through your distro, or use the DEB/RPM.' ;;
    esac
    message=$(printf '%s\n\n%s\n\n%s\n' \
        'Twilight Launcher Slim needs compatible system libraries.' \
        "$missing" \
        "$install_command")
    if ! "$check_only" && [ -n "${APPIMAGE:-}" ] && [ -f "$APPIMAGE.previous" ]; then
        message=$(printf '%s\n\nRestore previous version: rename %s to %s.\n' "$message" "$APPIMAGE.previous" "$APPIMAGE")
    fi
    printf '%s\n' "$message" >&2
    if ! "$check_only"; then
        if command -v zenity >/dev/null 2>&1; then
            zenity --error --no-markup --title='Twilight Launcher' --text="$message" || :
        elif command -v kdialog >/dev/null 2>&1; then
            kdialog --title 'Twilight Launcher' --error "$message" || :
        elif command -v xmessage >/dev/null 2>&1; then
            printf '%s\n' "$message" | xmessage -center -file - || :
        fi
        offer_restore
    fi
    exit 1
fi
if "$check_only"; then exit 0; fi
if [ -n "${APPIMAGE:-}" ] && [ -f "$APPIMAGE.previous" ]; then
    started=$(date +%s)
    "$launcher" "$@" && exit 0
    status=$?
    if [ "$(($(date +%s) - started))" -lt 15 ]; then offer_restore; fi
    exit "$status"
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
