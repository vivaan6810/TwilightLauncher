#!/usr/bin/env bash
# Signs the Windows setup executables so an installed NSIS build can update
# itself. Runs in the publish job on Ubuntu, after the bundles are downloaded.
# With TWILIGHT_SIGN_CHECK=1 it only proves the key pair works and signs nothing.
set -euo pipefail

if [[ -z ${TWILIGHT_UPDATE_PRIVATE_KEY:-} || -z ${TWILIGHT_UPDATE_PUBLIC_KEY:-} ]]; then
  if [[ ${TWILIGHT_SIGN_CHECK:-} == 1 ]]; then
    echo "::error::Windows update signing is not configured. Set the TWILIGHT_UPDATE_PUBLIC_KEY variable and the TWILIGHT_UPDATE_PRIVATE_KEY secret, then run this check again."
    exit 1
  fi
  echo "::notice::Windows signing is not configured. NSIS updates will require manual installation."
  exit 0
fi

umask 077
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The secret has to arrive as a PEM, but the ways it usually does not are worth
# handling: one line of PEM with literal "\n" escapes, or the raw PKCS#8 DER
# handed out base64-encoded by a keyring instead of the PEM itself.
printf '%s\n' "$TWILIGHT_UPDATE_PRIVATE_KEY" > "$work/key"
if ! openssl pkey -in "$work/key" -noout 2>/dev/null; then
  printf '%b\n' "$TWILIGHT_UPDATE_PRIVATE_KEY" > "$work/key"
fi
if ! openssl pkey -in "$work/key" -noout 2>/dev/null; then
  if printf '%s' "$TWILIGHT_UPDATE_PRIVATE_KEY" | tr -d '[:space:]' | base64 -d > "$work/key.der" 2>/dev/null; then
    openssl pkey -inform DER -in "$work/key.der" -out "$work/key" 2>/dev/null || true
  fi
fi
unset TWILIGHT_UPDATE_PRIVATE_KEY
if ! openssl pkey -in "$work/key" -pubout -outform DER -out "$work/public" 2>"$work/openssl"; then
  echo "::error::TWILIGHT_UPDATE_PRIVATE_KEY is not a readable Ed25519 private key. Paste the PEM, or its base64 PKCS#8 DER: $(tr '\n' ' ' < "$work/openssl" | cut -c1-160)"
  exit 1
fi

# The public half is not a secret: it ships inside every built launcher, so a
# mismatch can say exactly which value the variable should hold.
derived=$(tail -c 32 "$work/public" | od -An -v -tx1 | tr -d ' \n')
expected=$(printf '%s' "$TWILIGHT_UPDATE_PUBLIC_KEY" | tr -d '[:space:]' | tr 'A-F' 'a-f')
if [[ $derived != "$expected" ]]; then
  echo "::error::TWILIGHT_UPDATE_PUBLIC_KEY does not match TWILIGHT_UPDATE_PRIVATE_KEY."
  echo "::notice::The secret derives the public key ${derived}. Set the variable to exactly that."
  exit 1
fi

if [[ ${TWILIGHT_SIGN_CHECK:-} == 1 ]]; then
  echo "::notice::The update key pair matches. Public key ${derived}. Nothing was signed."
  exit 0
fi

version=$(jq -r .version src-tauri/tauri.conf.json)
cd release-assets
shopt -s nullglob
installers=(Twilight*-setup.exe)
if (( ${#installers[@]} == 0 )); then
  echo "::error::No Twilight*-setup.exe in release-assets, so there is nothing to sign."
  exit 1
fi
for file in "${installers[@]}"; do
  hash=$(sha256sum -- "$file" | cut -c1-64)
  printf 'TwilightLauncher\n%s\n%s\n%s\n' "$version" "$file" "$hash" > "$work/message"
  if ! openssl pkeyutl -sign -rawin -inkey "$work/key" -in "$work/message" -out "$file.sig"; then
    echo "::error::Signing ${file} failed."
    exit 1
  fi
  if ! openssl pkeyutl -verify -rawin -pubin -keyform DER -inkey "$work/public" -in "$work/message" -sigfile "$file.sig"; then
    echo "::error::The signature for ${file} did not verify against the public key."
    exit 1
  fi
  size=$(stat -c %s "$file.sig")
  if [[ $size != 64 ]]; then
    echo "::error::${file}.sig is ${size} bytes, expected 64."
    exit 1
  fi
  echo "::notice::Signed ${file} for ${version}."
done
