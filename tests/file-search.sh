#!/bin/sh
# Run from the repository root. NSH's test VM has no filesystem fixture API.
set -eu
profile=$(mktemp -d "${TMPDIR:-/tmp}/bip-files.XXXXXXXX")
trap 'rm -rf "$profile"' EXIT
export BIP_CONFIG_DIR="$profile/config" BIP_DATA_DIR="$profile/data"
mkdir "$BIP_CONFIG_DIR" "$profile/Documents" "$profile/Studio"
printf '[files]\nroots = ["%s/Documents", "%s/Studio"]\n' "$profile" "$profile" > "$BIP_CONFIG_DIR/config.toml"
touch "$profile/Documents/.xylophora.md" "$profile/Studio/.safari.txt"
printf 'Notes\n' > "$profile/Documents/Aurora notes.md"
printf 'Palette\n' > "$profile/Studio/Aurora palette.txt"
printf 'x' > "$profile/Documents/Quartz.md"
printf '%01500d' 0 > "$profile/Studio/Quartz.md"

scripts/nsh test App.tsx --target macos --headless <<'JS'
await app.waitFor('Suggestions');
await app.type('id:palette', 'xylophora');
await app.waitFor('No results');
await app.keyboard.press('shift+mod+.');
await app.waitFor('.xylophora.md');
await app.keyboard.press('mod+k');
await app.press('Hide Hidden Files');
await app.waitFor('No results');
await app.clear('id:palette');
await app.type('id:palette', 'safari');
await app.waitFor('Safari');
await app.keyboard.press('shift+mod+.');
await app.waitFor('.safari.txt');
await app.keyboard.press('mod+k');
await app.waitFor('Copy Bundle ID');
await app.keyboard.press('escape');
await app.keyboard.press('shift+mod+.');
await app.waitUntil(() => !app.texts().includes('.safari.txt'));
await app.clear('id:palette');
await app.type('id:palette', 'search files');
await app.keyboard.press('enter');
await app.waitFor('id:files-search-icon');
await app.type('id:palette', 'aurra');
await app.waitFor('Aurora notes.md');
await app.waitFor('Aurora palette.txt');
await app.waitFor('6 bytes');
await app.keyboard.press('down');
await app.waitFor('8 bytes');
await app.press('id:clear-search');
await app.type('id:palette', 'quartz');
await app.waitFor('Documents');
await app.waitFor('Studio');
await app.waitFor('MD file');
await app.waitFor('1 byte');
await app.keyboard.press('down');
await app.waitFor('1.5 KB');
await app.clear('id:palette');
await app.type('id:palette', 'xylophora');
await app.waitFor('No matching files or folders');
await app.press('id:toggle-hidden');
await app.waitFor('.xylophora.md');
await app.waitFor('0 bytes');
JS
