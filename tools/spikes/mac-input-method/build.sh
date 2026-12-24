#!/bin/bash
# Builds the spike into $1 (default: a temporary folder). Installs nothing.
set -e; cd "$(dirname "$0")"; O="${1:-$(mktemp -d)}"; A="$O/VoxaSpike.app/Contents"; mkdir -p "$A/MacOS"
clang -fobjc-arc -framework Cocoa -framework InputMethodKit -o "$A/MacOS/VoxaSpike" ime.m; cp Info.plist "$A/"
clang -fobjc-arc -framework Carbon -framework Foundation -o "$O/source" source.m
clang -fobjc-arc -framework Cocoa -framework WebKit -o "$O/field" field.m
codesign -f -s - "$O/VoxaSpike.app" 2>/dev/null; echo "$O"
