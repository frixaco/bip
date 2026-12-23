#!/bin/bash
set -euo pipefail
root=$(git rev-parse --show-toplevel)
src=$root/spikes/4-switcher
out=$root/.amp/in/s4
git check-ignore -q "$out/check"
mkdir -p "$out"
export TMPDIR="$out"
revision=$(git rev-parse HEAD)
if [[ -n $(git status --porcelain -- "$src") ]]; then revision+=-dirty; fi
cc=(xcrun clang -mmacosx-version-min=14.0 -Wall -Wextra -Werror)
"${cc[@]}" "$src/check.c" -o "$out/check"
"$out/check"

identity=${1:--}
package() {
    local app="$out/$1.app"
    mkdir -p "$app/Contents/MacOS"
    "${cc[@]}" -fobjc-arc "$src/$2.m" -framework Cocoa -framework Carbon -framework ApplicationServices \
        -framework ScreenCaptureKit -o "$app/Contents/MacOS/$1"
    cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>dev.bip.s4.$3</string>
<key>CFBundleExecutable</key><string>$1</string>
<key>CFBundleName</key><string>$1</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string>
<key>LSMinimumSystemVersion</key><string>14.0</string>
<key>BipCommit</key><string>$revision</string>
$4
</dict></plist>
PLIST
    plutil -lint "$app/Contents/Info.plist"
    codesign --force --options runtime --timestamp=none --sign "$identity" "$app"
    codesign --verify --deep --strict --verbose=2 "$app"
}
package S4Letter Letter letter ''
package BipS4 Probe probe '<key>LSUIElement</key><true/>
<key>NSAccessibilityUsageDescription</key><string>Test Command-Tab interception for up to 60 seconds.</string>
<key>NSScreenCaptureUsageDescription</key><string>Compare one-shot pictures of the four S4Letter windows.</string>'
