# S4 — can a session tap own ⌘Tab without changing macOS?

**Prototype verdict on macOS 27.3.1: session event tap and ScreenCaptureKit.** The owner saw only the probe on 10/10 physical presses and the native switcher on the first press after a forced exit. The shortcut stayed enabled throughout. Secure Input suspended interception and the same tap resumed for 12 presses. Both capture routes showed the correct normal, minimized, hidden and other-Space letters, so neither private takeover nor private capture is needed. The uncut recordings, visual confirmation during Secure Input and long-term prompt frequency remain unverified.

This is a disposable AppKit probe, not the switcher. **It never changes a symbolic shortcut.** Its only private hotkey query reads ID 1. The two picture buttons target the bundled test letters, not arbitrary windows. No screenshots are saved by the probe.

## Build only (repository root, macOS 27.3 SDK or newer)

```sh
spikes/4-switcher/build.sh
```

This runs the pure routing checks, compiles, ad-hoc signs with Hardened Runtime and verifies both bundles under `.amp/in/s4/`. No app starts. To retain grants across rebuilds, pass your signing identity as the one argument. For closing evidence rebuild on the clean behavior commit: `BipCommit` in Info.plist and the startup log must match HEAD without `-dirty`. Use `scripts/prove` (G-2) for uncut hotkey videos with keys, clock and commit. If unavailable, collect preliminary observations only. Keep raw logs, videos and shots private in the thread; publish counts, not listings.

## Owner only: baseline and grants

Work alone on this Mac. Note whether FinderTab is running and how to reopen it (`open -a FinderTab` for a registered copy); **quit FinderTab first**. Leave the system shortcut alone. Ensure no other switcher is intercepting it. Keep test data and empty fields only in the recording. In one shell:

```sh
d="$PWD/.amp/in/s4"
bin="$d/BipS4.app/Contents/MacOS/BipS4"
launch() { log=$(mktemp "$d/run.XXXXXXXX") && open --stdout "$log" "$d/BipS4.app" && echo "$log"; }
sw_vers -productVersion
"$bin" --shortcut | tee "$d/before"
```

`--shortcut` exits before AppKit or permission checks. Stop if it doesn't say `systemCmdTab=on`. With the probe quit, press Tab once with ⌘ held long enough to see the native switcher; cancel with Esc. **Control:** it must appear. Then run `launch` (only once per process; always use `open` for permissions). Check `cat "$log"`. Launch must show `tap=off` and no prompts. Record original AX and Screen Recording states; if you change a grant for the test, restore that entry in Privacy & Security afterward and recheck with a fresh launch. Only the owner uses the two **Request** buttons. Note exactly which prompts appear, including none or a restart. If required, quit and `launch` again.

## S4-1–3: one uncut take per test

1. With AX missing or limited, **Arm** must refuse. Request AX and choose **entire Mac** (System & App Protection Override on 27.3). Refresh: require `AX(all)=1 FinderTab=0 secure=0 systemCmdTab=on`. Arm for 60 s. Press ⌘Tab ten separate times, holding ⌘ until each numbered S4 panel appears, then releasing both keys. The video must show 10 panels, **zero** native overlays; the log must show `systemCmdTab=on` at each hit. Check `grep -c 'S4 .*#' "$log"` for a fresh run. Stop and check the native switcher. Also re-arm, let the lease expire and check it again. Only plain ⌘Tab is probed, not ⇧⌘Tab. No app is activated by the panel.
2. Prepare the exact process below; match the PID to the title bar. In one recording arm, show one S4 hit, release, run `crash_probe` **before expiry**, and immediately hold ⌘Tab again. Expect the native switcher before any relaunch. Check `"$bin" --shortcut`. A timeout or wrong process invalidates this take.

   ```sh
   p=$(awk -F'[ =]' 'NR==1 {print $3}' "$log")
   ps -o pid=,comm= -p "$p"
   crash_probe() { [[ $(ps -o comm= -p "$p") == "$bin" ]] && kill -9 "$p"; }
   ```

3. `launch`, arm, then click an **empty** password field in another app; type nothing. Wait for `secure=1` (`IsSecureEventInputEnabled`, sampled four times/s while armed). Press ⌘Tab and verify native handling. Cancel, leave the field, wait for `secure=0`, repeat and expect S4 without re-arming. If there is no transition or the tap stopped, the test is inconclusive. Stop. Capture `cat "$log"` for each run before relaunching.

**S4-4 is deliberately absent.** Permission refusal, an unknown/off shortcut, conflicting switchers or no Secure Input transition do not disprove the tap. If a valid controlled run disproves it, stop here for shortcut work. A separate guarded experiment would need a recorded restore command before any change.

## S4-5: foreign window pictures

With the tap stopped, test denial first if ungranted (no images), then request Screen Recording. After any required relaunch, run:

```sh
for letter in N M H S; do open -n "$d/S4Letter.app" --args "$letter"; done
```

Arrange all four on this Space. **Pin visible letters** must report 4/4. This binds each window number to its sibling app process *before* any are moved. As a control capture both rows with all four visible. Wait for four results per method or note missing/error/timeout; take a shot. Pin again to clear both rows. Leave N visible, minimize M with the yellow button, use H's **Hide**, move S to another existing Space in Mission Control and return. **Do not re-pin.** Click **Capture SCK** (ScreenCaptureKit), then **Capture CGS** (`CGSHWCaptureWindowList`) separately, noting prompts for each. The second route does not rely on SCK discovery. Take a shot of the full grid. A returned size alone is not success: check the actual letter, blank/partial images and wrong-window results. One run cannot establish monthly re-prompts. Bring back and quit all four letters via **Quit letter**.

## S4-6: finish even after a failed run

Stop and quit the probe. Restore any changed test grants as above. Check native ⌘Tab again with the probe quit, compare the read-only states, then restart FinderTab if originally running, even if a check failed.

```sh
"$bin" --shortcut | tee "$d/after"
diff -u "$d/before" "$d/after"
open -a FinderTab  # only if previously running
```

In the private log record OS, commit, prompts by step, native baseline/stop/expiry/kill results, S4 hits / 10, native leaks / 10, Secure Input on/off results, shortcut before/during/after and this table. Prefer a proven tap and public capture when sufficient. Without a working capture or Screen Recording, retain icons/titles; do not infer a private shortcut verdict.

| Method | N normal | M minimized | H hidden | S other Space |
| --- | --- | --- | --- | --- |
| ScreenCaptureKit | pending | pending | pending | pending |
| Private CGS | pending | pending | pending | pending |
