use super::{
    Process,
    hal::{DEFAULT, SYSTEM, global, output},
};
use objc2::rc::Retained;
use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication};
use std::{collections::HashMap, mem::MaybeUninit};

fn info(pid: i32) -> Option<libc::proc_bsdinfo> {
    let mut value = MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    let size = size_of::<libc::proc_bsdinfo>() as i32;
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            value.as_mut_ptr().cast(),
            size,
        )
    };
    (n == size).then(|| unsafe { value.assume_init() })
}

pub fn identity(pid: i32) -> Option<String> {
    let p = info(pid)?;
    Some(format!(
        "{pid}:{}:{}",
        p.pbi_start_tvsec, p.pbi_start_tvusec
    ))
}

fn regular(pid: i32) -> Option<Retained<NSRunningApplication>> {
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .filter(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular)
}

fn owner(mut pid: i32) -> Option<Retained<NSRunningApplication>> {
    if let Some(app) = regular(pid) {
        return Some(app);
    }
    // XPC helpers may be children of launchd. Fall back to ordinary parentage
    // when the optional responsibility API is missing or has no regular owner.
    let symbol = unsafe {
        libc::dlsym(
            libc::RTLD_DEFAULT,
            c"responsibility_get_pid_responsible_for_pid".as_ptr(),
        )
    };
    if !symbol.is_null() {
        let responsible: unsafe extern "C" fn(i32) -> i32 = unsafe { std::mem::transmute(symbol) };
        if let Some(app) = regular(unsafe { responsible(pid) }) {
            return Some(app);
        }
    }
    for _ in 0..6 {
        pid = info(pid)?.pbi_ppid as i32;
        if pid <= 1 {
            break;
        }
        if let Some(app) = regular(pid) {
            return Some(app);
        }
    }
    None
}

// Never intercept pro audio DAWs, non-opt-in call/meeting apps, or unrelated child processes.
// Discord and Teams are default-excluded with opt-in enforced by `bip-core::audio::Mixer`.
fn excluded(app: &str) -> bool {
    app.is_empty()
        || matches!(
            app,
            "com.apple.logic10"
                | "com.apple.garageband10"
                | "com.apple.mainstage3"
                | "com.ableton.live"
                | "com.avid.ProTools"
                | "com.cockos.reaper"
                | "com.steinberg.cubase"
                | "com.image-line.flstudio"
                | "com.presonus.studioone2"
                | "com.bitwig.studio"
                | "us.zoom.xos"
                | "com.apple.FaceTime"
                | "com.cisco.webexmeetingsapp"
                | "com.tinyspeck.slackmacgap"
        )
}

fn supported(app: &str, client: &str) -> bool {
    !excluded(app)
        && (client == app
            || client
                .strip_prefix(app)
                .is_some_and(|suffix| suffix.starts_with('.'))
            || app == "com.apple.Safari" && client.starts_with("com.apple.WebKit."))
}

pub fn list() -> Result<Vec<Process>, String> {
    let mut groups = HashMap::new();
    // SAFETY: CoreAudio default-output, pid and running-output selectors return u32/i32.
    let default = unsafe { DEFAULT.read::<u32>(SYSTEM) }.ok();
    for object in global(b"prs#").ids(SYSTEM)? {
        let Ok(pid) = (unsafe { global(b"ppid").read::<i32>(object) }) else {
            continue;
        };
        if pid <= 1 || pid as u32 == std::process::id() {
            continue;
        }
        let playing = unsafe { global(b"piro").read::<u32>(object) }.unwrap_or(0) != 0;
        let outputs = output(b"pdv#").ids(object).unwrap_or_default();
        let app = owner(pid);
        let owner_pid = app.as_ref().map_or(0, |a| a.processIdentifier());
        let row = groups.entry(owner_pid).or_insert_with(|| Process {
            id: identity(owner_pid).unwrap_or_else(|| format!("readonly:{owner_pid}")),
            pid: owner_pid,
            name: app
                .as_ref()
                .and_then(|a| a.localizedName())
                .map(|s| s.to_string())
                .unwrap_or_else(|| "Other audio".into()),
            bundle: app
                .as_ref()
                .and_then(|a| a.bundleIdentifier())
                .map(|s| s.to_string())
                .unwrap_or_default(),
            playing: false,
            objects: Vec::new(),
            mixable: app.is_some(),
        });
        // The HAL process list itself establishes a connection. Keep idle
        // owners visible, but never add input-only helpers to a player's tap.
        if !playing && outputs.is_empty() {
            continue;
        }
        let client = global(b"pbid").string(object).unwrap_or_default();
        row.mixable &= !row.id.starts_with("readonly:")
            && supported(&row.bundle, &client)
            && outputs.len() == 1
            && default == Some(outputs[0]);
        row.playing |= playing;
        row.objects.push(object);
    }
    let mut rows: Vec<_> = groups.into_values().collect();
    for row in &mut rows {
        row.mixable &= !row.objects.is_empty();
        row.objects.sort_unstable();
    }
    rows.sort_by(|a, b| {
        b.playing
            .cmp(&a.playing)
            .then(a.name.cmp(&b.name))
            .then(a.pid.cmp(&b.pid))
    });
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_taps_for_calls_daws_or_unrelated_helpers() {
        for id in [
            "com.apple.logic10",
            "com.ableton.live",
            "us.zoom.xos",
            "com.apple.FaceTime",
            "",
        ] {
            assert!(!supported(id, id));
            assert!(!supported("com.apple.Music", id));
        }
        // Discord & Teams pass platform HAL filter so `bip-core::audio::Mixer`
        // can enforce default-exclude with explicit `[mixer].allow_excluded` opt-in.
        assert!(supported("com.hnc.Discord", "com.hnc.Discord"));
        assert!(supported("com.microsoft.teams2", "com.microsoft.teams2"));
        assert!(!supported("com.apple.Music", "com.apple.MusicSomething"));
        assert!(supported(
            "com.apple.QuickTimePlayerX",
            "com.apple.QuickTimePlayerX"
        ));
        assert!(supported("com.google.Chrome", "com.google.Chrome.helper"));
        assert!(supported("net.imput.helium", "net.imput.helium.helper"));
        assert!(supported("com.colliderli.iina", "com.colliderli.iina"));
    }
}
