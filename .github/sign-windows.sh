#!/usr/bin/env bash
set -euo pipefail
if [[ -z ${TWILIGHT_UPDATE_PRIVATE_KEY:-} || -z ${TWILIGHT_UPDATE_PUBLIC_KEY:-} ]]; then
  echo "::notice::Windows signing is not configured. NSIS updates will require manual installation."
  exit 0
fi
version=$(jq -r .version src-tauri/tauri.conf.json)
umask 077
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
printf '%s\n' "$TWILIGHT_UPDATE_PRIVATE_KEY" > "$work/key"
unset TWILIGHT_UPDATE_PRIVATE_KEY
openssl pkey -in "$work/key" -pubout -outform DER -out "$work/public"
[[ $(tail -c 32 "$work/public" | od -An -v -tx1 | tr -d ' \n') == "$TWILIGHT_UPDATE_PUBLIC_KEY" ]] || { echo "Update key mismatch"; exit 1; }
cd release-assets
shopt -s nullglob
installers=(Twilight*-setup.exe)
(( ${#installers[@]} > 0 )) || exit 1
for file in "${installers[@]}"; do
  hash=$(sha256sum -- "$file" | cut -c1-64)
  printf 'TwilightLauncher\n%s\n%s\n%s\n' "$version" "$file" "$hash" > "$work/message"
  openssl pkeyutl -sign -rawin -inkey "$work/key" -in "$work/message" -out "$file.sig"
  openssl pkeyutl -verify -rawin -pubin -keyform DER -inkey "$work/public" -in "$work/message" -sigfile "$file.sig"
  [[ $(stat -c %s "$file.sig") == 64 ]]
done
