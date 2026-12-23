# Spike 5: one player, one private tap

This standalone program exercises the Mac adapter without starting the kernel
or the UI. It never requests a permission, changes the default output or
writes master volume/mute. It targets only an already playing QuickTime Player
and releases its reader after about 25 seconds, or earlier on failure. It
rejects duplex and non-stereo endpoints rather than risk opening a mic or
guessing a channel map. Only the probe allows Bluetooth trials.

Build from the repository root. `SIGN_IDENTITY` must name the owner's Apple
development signing identity. Building alone doesn't run the probe.

```sh
dir="$PWD/.amp/in/audio/trial"
app="$dir/Bip Audio Probe.app"
cargo build --manifest-path spikes/5-audio/Cargo.toml --target-dir "$dir/build"
mkdir -p "$app/Contents/MacOS"
cp spikes/5-audio/Info.plist "$app/Contents/"
cp "$dir/build/debug/bip-audio-probe" "$app/Contents/MacOS/"
codesign --sign "${SIGN_IDENTITY:?}" --options runtime "$app"
codesign --verify --strict "$app"
```

**Owner-only live trial**

1. Quit Vorssaint and any other mixer. Note the initial output, volume, mute,
   sample rate and permission settings; prepare their restoration before any
   change. Use a disposable quiet track (below −24 dBFS), not personal audio.
   Keep speakers at a safe level. Capture an untapped reference with a separate
   recorder and play a distinct control tone in a second app.
2. In Privacy & Security → Screen & System Audio Recording, grant **System Audio
   Recording Only** to the signed probe. If adding it is unavailable, or if
   the private audio preflight cannot confirm the grant, stop. Do not use a
   microphone or screen-capture grant as a substitute. Start only via `open`:

   ```sh
   open -W --stderr "$dir/trial.log" "$app" --args 50
   ```

3. Compare separate recordings at `0`, `50`, `100` and `200` to the direct
   reference: silence, −12, 0 and +12 dB (±1 dB). Check the second tone stays
   unchanged and direct playback returns after every run. Stop after two
   failures. Confirm silence acoustically at zero.
4. Separately check input devices for running I/O with the headset connected:
   none during replay, one with a voice recorder, no headset rate change. For
   latency use 20 once-per-second clicks, measure the direct versus replayed
   offsets in an independent microphone recording at `100`, and report median
   and p95 separately for built-in and Bluetooth. The owner decides whether
   to allow Bluetooth controls. An unsupported headset is not a passing trial.
5. Restore and verify settings and restart Vorssaint even on failure. Keep
   recordings and logs private. The Music/browser pause trial is separate;
   this program does not send transport commands.
