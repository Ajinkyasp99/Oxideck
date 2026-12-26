#!/usr/bin/env bash
# Prints the version of OxiDeck. Fails when the laptop app, the Android app and the website disagree.
set -euo pipefail
cd "$(dirname "$0")/.."

hub=$(sed -n 's/^version = "\(.*\)"$/\1/p' hub/Cargo.toml | head -n 1)
android=$(sed -n 's/^ *versionName = "\(.*\)"$/\1/p' android/app/build.gradle.kts)
website=$(sed -n 's/.*"softwareVersion": "\([^"]*\)".*/\1/p' marketing-website/index.html)

if [[ -z $hub || $hub != "$android" || $hub != "$website" ]]; then
  echo "The versions differ: hub '$hub', android '$android', website '$website'." >&2
  exit 1
fi
echo "$hub"
