//! Standalone driver for the HAL adapter, without the kernel, NSH or any UI.
use bip_platform::{Mac, audio::Audio};
use std::{env, thread, time::Duration};

fn main() -> Result<(), String> {
    // Never intercept the app's audio unless the owner explicitly starts a trial.
    let percent = match env::args().nth(1).as_deref() {
        Some("0") => 0,
        Some("50") => 50,
        Some("100") => 100,
        Some("200") => 200,
        _ => return Err("Expected one of 0, 50, 100, 200".into()),
    };
    Mac.recording_allowed()?;
    let output = Mac
        .outputs()?
        .current()
        .cloned()
        .ok_or("No default output")?;
    let process = Mac
        .processes()?
        .into_iter()
        .find(|p| p.bundle == "com.apple.QuickTimePlayerX" && p.playing)
        .ok_or("Play the quiet test track in QuickTime Player first")?;

    // Unlike the kernel this probe deliberately exercises 100% and Bluetooth.
    let mut stream = Mac.start(&process, &output, percent)?;
    eprintln!(
        "Started {percent}% trial, {} Hz, Bluetooth: {}",
        output.rate, output.bluetooth
    );
    for _ in 0..125 {
        thread::sleep(Duration::from_millis(200));
        Mac.recording_allowed()?;
        if !stream.healthy()
            || Mac.outputs()?.current() != Some(&output)
            || !Mac.processes()?.contains(&process)
        {
            return Err("Trial stopped: stream, source or output changed".into());
        }
    }
    drop(stream);
    eprintln!("Trial finished. Check direct playback in the independent recording.");
    Ok(())
}
