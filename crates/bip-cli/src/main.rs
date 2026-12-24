mod scaffold;

use bip_core::ipc;
use bip_platform::{Mac, processes::LocalSocket};
use serde_json::{Value, json};
use std::{env, process::ExitCode};

const HELP: &str = "Usage: bip --version
       bip run <command> [args...]
       bip search <query>
       bip keep-awake [2h | until HH:MM | extend 30m | stop | toggle | status]
       bip ext new <name> | reload <name>
       bip config check | schema
       bip island push --id ID --title TITLE [--progress 0..1] [--when BUNDLE_ID]
       bip island end --id ID [--title RESULT]
       bip island list
       bip servers list | open ID | stop ID [--force]

Use a server ID from `bip servers list`. Stops require confirmation on the Mac.";

fn request(args: &[&str]) -> Result<Value, String> {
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
        ["config", action @ ("check" | "schema")] => json!({"method":format!("config.{action}")}),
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

fn run(args: &[&str]) -> Result<(), String> {
    match args {
        ["--lid-guard"] => bip_platform::lid::run_guard()?,
        ["ext", "new", name] => scaffold::create(name)?,
        ["--help" | "-h"] => println!("{HELP}"),
        ["--version" | "-V" | "version"] => println!(
            "bip {} (protocol {})",
            env!("CARGO_PKG_VERSION"),
            ipc::VERSION
        ),
        _ => {
            let request = request(args)?;
            let result = ipc::call(&Mac, &Mac.prototype_data()?, &request)?;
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
}
