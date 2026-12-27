mod scaffold;

use bip_core::{config, ipc};
use bip_platform::{Desktop, Native, processes::LocalSocket};
use serde_json::{Value, json};
use std::{
    env,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

const HELP: &str = "Usage: bip --version
       bip run <command> [args...]
       bip search <query>
       bip events [--count N]
       bip keep-awake [2h | until HH:MM | extend 30m | stop | toggle | status]
       bip ext new <name> | reload <name>
       bip config check | schema
       bip island push --id ID --title TITLE [--progress 0..1] [--when BUNDLE_ID] [--sound done|attention]
       bip island end --id ID [--title RESULT] [--sound done|attention]
       bip island list
       bip servers list | open ID | stop ID [--force]

Use a server ID from `bip servers list`. Stops require confirmation in Bip.";

fn is_help_request(args: &[&str]) -> bool {
    match args {
        ["--help" | "-h"] => true,
        [_, "--help" | "-h", ..] => true,
        [sub, rest @ ..] if *sub != "run" => rest.iter().any(|&a| a == "--help" || a == "-h"),
        _ => false,
    }
}

fn request(args: &[&str]) -> Result<Value, String> {
    if is_help_request(args) {
        return Err(HELP.into());
    }
    Ok(match args {
        ["run", id, args @ ..] if !id.trim().is_empty() => {
            json!({"method":"run","id":id,"args":args})
        }
        ["search", query @ ..] if !query.is_empty() => {
            json!({"method":"search","query":query.join(" ")})
        }
        ["keep-awake", action @ ("stop" | "toggle" | "status")] => {
            json!({"method":format!("power.{action}")})
        }
        ["keep-awake", "extend", value] => json!({"method":"power.extend", "value":value}),
        ["keep-awake", "until", time] => {
            json!({"method":"power.start", "value":format!("until {time}")})
        }
        ["keep-awake"] | ["keep-awake", _] => {
            json!({"method":"power.start", "value":args.get(1).unwrap_or(&"")})
        }
        ["ext", "reload", name] => json!({"method":"ext.reload", "name":name}),
        ["servers", "list"] => json!({"method":"servers.list"}),
        ["servers", "open", id] => json!({"method":"servers.open","id":id}),
        ["servers", "stop", id] | ["servers", "stop", id, "--force"] => {
            json!({"method":"servers.stop","id":id,"force":args.len()==4})
        }
        ["island", "list"] => json!({"method":"island.list"}),
        ["island", action @ ("push" | "end"), flags @ ..] => {
            let mut req = json!({"method":format!("island.{action}")});
            for pair in flags.chunks(2) {
                let [flag, value] = pair else {
                    return Err("Missing option value".into());
                };
                let key = flag.strip_prefix("--").ok_or(HELP)?;
                if req.get(key).is_some() || value.trim().is_empty() {
                    return Err(HELP.into());
                }
                req[key] = match key {
                    "id" | "title" => json!(value),
                    "sound" if matches!(*value, "done" | "attention") => json!(value),
                    "sound" => {
                        return Err("Sound must be \"done\" or \"attention\"".into());
                    }
                    "when" if *action == "push" => json!(value),
                    "progress" if *action == "push" => json!(
                        value
                            .parse::<f64>()
                            .ok()
                            .filter(|p| (0.0..=1.0).contains(p))
                            .ok_or("Progress must be between 0 and 1")?
                    ),
                    _ => return Err(HELP.into()),
                };
            }
            if req["id"].is_null() || (*action == "push" && req["title"].is_null()) {
                return Err(HELP.into());
            }
            req
        }
        _ => return Err(HELP.into()),
    })
}

fn config_dir() -> Result<PathBuf, String> {
    Native.config_dir()
}

fn config_check() -> Result<(), String> {
    let dir = config_dir()?;
    let host = Native.hostname();
    let loaded = config::Config::load(&dir.join("config.toml"), &host)?;
    loaded.settings()?;
    config::load_theme(&dir)?;
    Ok(())
}

fn config_schema() -> Result<(), String> {
    let schema = serde_json::to_string_pretty(&config::schema()).map_err(|e| e.to_string())?;
    println!("{schema}");
    Ok(())
}

fn parse_events_count(args: &[&str]) -> Result<Option<usize>, String> {
    match args {
        [] => Ok(None),
        ["--count", raw] => raw
            .parse::<usize>()
            .ok()
            .filter(|&n| n > 0)
            .map(Some)
            .ok_or_else(|| "Count must be a positive integer".to_string()),
        _ => Err(HELP.into()),
    }
}

fn events(args: &[&str]) -> Result<(), String> {
    let count = parse_events_count(args)?;
    let mut out = io::stdout().lock();
    let mut seen = 0usize;
    ipc::subscribe(&Native, &Native.data_dir()?, |event| {
        if writeln!(out, "{event}").is_err() || out.flush().is_err() {
            return false;
        }
        if let Some(limit) = count {
            seen += 1;
            if seen >= limit {
                return false;
            }
        }
        true
    })
}

fn run(args: &[&str]) -> Result<(), String> {
    if is_help_request(args) {
        println!("{HELP}");
        return Ok(());
    }
    match args {
        ["--lid-guard"] => bip_platform::lid::run_guard()?,
        ["ext", "new", name] => scaffold::create(name)?,
        ["config", "check"] => config_check()?,
        ["config", "schema"] => config_schema()?,
        ["events", rest @ ..] => events(rest)?,
        ["--version" | "-V" | "version"] => println!(
            "bip {} (protocol {})",
            env!("CARGO_PKG_VERSION"),
            ipc::VERSION
        ),
        _ => {
            let request = request(args)?;
            let result = ipc::call(&Native, &Native.data_dir()?, &request)?;
            if !result.is_null() {
                println!("{result}");
            }
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    match run(&args.iter().map(String::as_str).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("bip: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_remain_data() {
        assert_eq!(
            request(&["run", "cmd:demo", "a b", "$(example)"]).unwrap(),
            json!({"method":"run", "id":"cmd:demo", "args":["a b", "$(example)"]})
        );
        assert_eq!(
            request(&["servers", "stop", "row", "--force"]).unwrap(),
            json!({"method":"servers.stop","id":"row","force":true})
        );
        assert!(request(&["servers", "stop", "row", "--yes"]).is_err());
    }

    #[test]
    fn island_options() {
        let mut args = vec![
            "island",
            "push",
            "--id",
            "build",
            "--title",
            "Building",
            "--when",
            "org.example",
            "--progress",
        ];
        assert!(request(&args).is_err());
        for value in ["NaN", "-1", "1.1", "inf"] {
            args.push(value);
            assert!(request(&args).is_err());
            args.pop();
        }
        args.push("0.4");
        assert_eq!(
            request(&args).unwrap(),
            json!({"method":"island.push", "id":"build", "title":"Building", "when":"org.example", "progress":0.4})
        );
        assert_eq!(
            request(&["island", "end", "--id", "build", "--title", "Build passed"]).unwrap(),
            json!({"method":"island.end", "id":"build", "title":"Build passed"})
        );
        assert!(request(&["island", "end", "--id", "a", "--id", "b"]).is_err());
    }

    #[test]
    fn events_options() {
        assert_eq!(parse_events_count(&[]).unwrap(), None);
        assert_eq!(parse_events_count(&["--count", "3"]).unwrap(), Some(3));
        assert!(parse_events_count(&["--count", "0"]).is_err());
        assert!(parse_events_count(&["--count", "-1"]).is_err());
        assert!(parse_events_count(&["--count"]).is_err());
        assert!(parse_events_count(&["--extra", "1"]).is_err());
    }

    #[test]
    fn subcommand_parsing_and_help_interception() {
        assert_eq!(
            request(&["search", "hello", "world"]).unwrap(),
            json!({"method":"search","query":"hello world"})
        );
        assert_eq!(
            request(&["keep-awake"]).unwrap(),
            json!({"method":"power.start","value":""})
        );
        assert_eq!(
            request(&["keep-awake", "2h"]).unwrap(),
            json!({"method":"power.start","value":"2h"})
        );
        assert_eq!(
            request(&["keep-awake", "until", "18:00"]).unwrap(),
            json!({"method":"power.start","value":"until 18:00"})
        );
        assert_eq!(
            request(&["keep-awake", "extend", "30m"]).unwrap(),
            json!({"method":"power.extend","value":"30m"})
        );
        assert_eq!(
            request(&["keep-awake", "stop"]).unwrap(),
            json!({"method":"power.stop"})
        );
        assert_eq!(
            request(&["ext", "reload", "amp"]).unwrap(),
            json!({"method":"ext.reload","name":"amp"})
        );
        assert_eq!(
            request(&["servers", "list"]).unwrap(),
            json!({"method":"servers.list"})
        );
        assert_eq!(
            request(&["servers", "open", "srv-1"]).unwrap(),
            json!({"method":"servers.open","id":"srv-1"})
        );
        assert_eq!(
            request(&["island", "list"]).unwrap(),
            json!({"method":"island.list"})
        );

        // --sound flag on island push and end
        assert_eq!(
            request(&[
                "island", "push", "--id", "t1", "--title", "Approval", "--sound", "attention"
            ])
            .unwrap(),
            json!({"method":"island.push","id":"t1","title":"Approval","sound":"attention"})
        );
        assert_eq!(
            request(&["island", "end", "--id", "t1", "--sound", "done"]).unwrap(),
            json!({"method":"island.end","id":"t1","sound":"done"})
        );
        assert!(request(&["island", "end", "--id", "t1", "--sound", "beep"]).is_err());

        // --help / -h must be intercepted and never sent as RPC payloads.
        for help_args in [
            vec!["--help"],
            vec!["-h"],
            vec!["run", "--help"],
            vec!["search", "--help"],
            vec!["keep-awake", "--help"],
            vec!["keep-awake", "-h"],
            vec!["island", "push", "--help"],
            vec!["ext", "reload", "--help"],
            vec!["servers", "--help"],
        ] {
            assert!(is_help_request(&help_args), "{help_args:?}");
            assert!(request(&help_args).is_err(), "{help_args:?}");
            assert!(run(&help_args).is_ok(), "{help_args:?}");
        }

        // `bip run <id> --help` forwards `--help` as an argument to the target command.
        assert!(!is_help_request(&["run", "cmd:demo", "--help"]));
        assert_eq!(
            request(&["run", "cmd:demo", "--help"]).unwrap(),
            json!({"method":"run","id":"cmd:demo","args":["--help"]})
        );
    }
}
