#!/usr/bin/env bash
# Write the updater signature next to a package, the same .sig Tauri's signer writes
# (base64 of a minisign signature). No key: leave the package unsigned.
#   TAURI_SIGNING_PRIVATE_KEY=... TAURI_SIGNING_PRIVATE_KEY_PASSWORD=... scripts/sign-updater.sh <file> <version>
set -euo pipefail
file=${1:?package}
version=${2:?version}
if [ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" ]; then
  echo "unsigned: $file"
  exit 0
fi
npx --yes @tauri-apps/cli@2 signer sign --app-version "$version" "$file"
