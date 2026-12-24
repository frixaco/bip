#!/bin/sh
# Use real commands so the test covers focus, native streaming and exit status together.
set -eu
profile=$(mktemp -d "${TMPDIR:-/tmp}/bip-scripts.XXXXXXXX")
trap 'rm -rf "$profile"' EXIT
export BIP_CONFIG_DIR="$profile/config" BIP_DATA_DIR="$profile/data"
mkdir -p "$BIP_CONFIG_DIR/commands"
cat > "$BIP_CONFIG_DIR/commands/review" <<'SH'
#!/bin/sh
# bip.title = Review captions
# bip.mode = output
# bip.argument = Project
# bip.argument = Language
sleep 1
printf '%s/%s' "$1" "$2"
SH
cat > "$BIP_CONFIG_DIR/commands/report" <<'SH'
#!/bin/sh
# bip.title = Caption report
# bip.mode = output
for i in $(seq 1 50); do echo "Missing caption $i" >&2; done
exit 9
SH
chmod +x "$BIP_CONFIG_DIR"/commands/*
scripts/nsh test App.tsx --target macos --headless <<'JS'
await app.waitFor('Suggestions');
await app.type('id:palette', 'Review captions');
await app.keyboard.press('enter');
await app.waitFor('id:arg-0');
await app.type('id:arg-0', 'Night sky');
await app.keyboard.press('enter');
await app.keyboard.press('space');
await app.keyboard.press('enter');
await app.waitFor('Required: Language');
await app.keyboard.press('backspace');
await app.keyboard.press('e');
await app.keyboard.press('n');
await app.keyboard.press('enter');
await app.waitFor('Running…');
await app.waitFor('Night sky/en');
await app.keyboard.press('enter');
await app.waitFor('id:palette');
await app.clear('id:palette');
await app.type('id:palette', 'Caption report');
await app.keyboard.press('enter');
await app.waitFor('Failed');
await app.waitFor('Done');
await app.waitUntil(() => app.texts().some(t => t.includes('exit status: 9') && t.includes('Missing caption 50')));
await app.press('Done');
await app.waitFor('id:palette');
if (app.texts().some(t => t.includes('Missing caption'))) throw new Error('Script error remained in search');
JS
