#[cfg(target_os = "macos")]
mod probe;

use serde_json::Value;

pub trait Widgets: Send + Sync + 'static {
    fn media(&self) -> Result<Value, String>;
    fn control(&self, action: &str) -> Result<(), String>;
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{Widgets, probe};
    use crate::Mac;
    use serde_json::Value;
    use std::io::{self, BufRead};

    impl Widgets for Mac {
        fn media(&self) -> Result<Value, String> {
            match remote("read")? {
                media @ Value::Object(_) => Ok(media),
                _ => Err("No current player".into()),
            }
        }

        fn control(&self, action: &str) -> Result<(), String> {
            if !matches!(action, "play" | "pause" | "next" | "previous" | "open") {
                return Err("Unknown media action".into());
            }
            if remote(action)? == true {
                Ok(())
            } else {
                Err("The player did not accept the command".into())
            }
        }
    }

    fn remote(action: &str) -> Result<Value, String> {
        let args = [
            "-l",
            "JavaScript",
            "-e",
            include_str!("widgets/media.js"),
            action,
        ];
        let (_, mut output) = probe::start("/usr/bin/osascript", &args, 2)?;
        message(&mut output).map_err(|_| "Now Playing is unavailable".into())
    }

    // Never propagate CLI output (including error payloads) to the UI or logs.
    fn message(reader: &mut dyn BufRead) -> io::Result<Value> {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        serde_json::from_str(&line).map_err(|_| io::ErrorKind::InvalidData.into())
    }
}
