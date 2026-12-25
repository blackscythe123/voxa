#!/usr/bin/env bash
# Build Voxa's input method ("Type for me") into Voxa.app, unsigned. Runs on macOS; needs only clang.
# usage: build.sh path/to/Voxa.app version bundle-id name [arch...]
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
APP="${1:?path to Voxa.app}"; VERSION="${2:?version}"; HOST_ID="${3:?bundle id}"; HOST_NAME="${4:?name}"; shift 4
ARCHS=(); for a in "${@:-$(uname -m)}"; do ARCHS+=(-arch "$a"); done
OUT="$APP/Contents/Helpers/Voxa Input.app/Contents"
rm -rf "$APP/Contents/Helpers"; mkdir -p "$OUT/MacOS" "$OUT/Resources"
clang -fobjc-arc -O2 -Wall -Werror "${ARCHS[@]}" -mmacosx-version-min=11.0 \
  -framework Carbon -framework Cocoa -framework InputMethodKit -framework Security -lbsm -o "$OUT/MacOS/VoxaInput" "$HERE/main.m"
sed "s/VERSION/$VERSION/g; s/HOST_ID/$HOST_ID/g; s/HOST_NAME/$HOST_NAME/g" "$HERE/Info.plist" > "$OUT/Info.plist"
cp "$APP/Contents/Resources/Voxa.icns" "$OUT/Resources/"
plutil -lint -s "$OUT/Info.plist"
