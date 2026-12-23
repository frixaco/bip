use super::{message, probe};
use objc2::{
    class, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::NSObject,
};
use objc2_foundation::NSString;
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};

pub(super) fn read(provider: &str) -> Result<Value, String> {
    let args: &[&str] = match provider {
        "codex" => &["app-server"],
        "claude" => &[
            "-p",
            "--verbose",
            "--safe-mode",
            "--no-session-persistence",
            "--strict-mcp-config",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
        ],
        _ => return Err("Unknown limits provider".into()),
    };
    let (mut input, mut output) = probe::start(provider, args, 10)?;
    let windows = if provider == "codex" {
        codex(&mut input, &mut output)
    } else {
        autoreleasepool(|_| claude(&mut input, &mut output))
    };
    match windows {
        Ok(rows) if !rows.is_empty() => Ok(Value::Array(rows)),
        Err(e) if e.kind() == io::ErrorKind::TimedOut => Err(format!("{provider} timed out")),
        _ => Err(format!(
            "No limits available. Check your {provider} login and plan."
        )),
    }
}

fn window(rows: &mut Vec<Value>, name: &str, used: &Value, at: &Value) {
    if !used.as_f64().is_some_and(|p| (0.0..=100.0).contains(&p)) {
        return;
    }
    if let Some(reset) = at
        .as_i64()
        .or_else(|| iso_time(at.as_str()?))
        .filter(|t| *t > 0)
    {
        rows.push(json!({"name":name,"used":used,"reset":reset}));
    }
}

fn iso_time(s: &str) -> Option<i64> {
    let text = NSString::from_str(s);
    // SAFETY: Foundation's ISO formatter expects NSString and returns nullable
    // NSDate. Its option mask is NSUInteger, and NSTimeInterval is double.
    unsafe {
        let parser: Retained<NSObject> = msg_send![class!(NSISO8601DateFormatter), new];
        if s.contains('.') {
            let options: usize = msg_send![&*parser, formatOptions];
            let _: () = msg_send![&*parser, setFormatOptions: options | (1 << 11)];
        }
        let date: Option<Retained<NSObject>> = msg_send![&*parser, dateFromString: &*text];
        let seconds: f64 = msg_send![&*date?, timeIntervalSince1970];
        Some(seconds as i64)
    }
}

fn codex(input: &mut dyn Write, output: &mut dyn BufRead) -> io::Result<Vec<Value>> {
    let mut request = |id: i32, body: &str| -> io::Result<Value> {
        writeln!(input, "{body}")?;
        loop {
            let mut reply = message(output)?;
            if reply["id"] == id && reply.get("method").is_none() {
                if !reply["result"].is_object() {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                return Ok(reply["result"].take());
            }
        }
    };
    let init = json!({"id": 0, "method": "initialize", "params": {
        "clientInfo": {"name": "bip", "version": env!("CARGO_PKG_VERSION")}
    }});
    request(0, &init.to_string())?;
    let data = request(
        1,
        concat!(
            r#"{"method":"initialized","params":{}}"#,
            "\n",
            r#"{"id":1,"method":"account/rateLimits/read"}"#
        ),
    )?;
    let mut rows = Vec::new();
    let mut bucket = |id: &str, limits: &Value| {
        for key in ["primary", "secondary"] {
            let w = &limits[key];
            let label = match w["windowDurationMins"].as_u64() {
                Some(10080) => "7d".into(),
                Some(n) if n > 0 && n % 60 == 0 => format!("{}h", n / 60),
                Some(n) if n > 0 => format!("{n}m"),
                _ => key.to_string(),
            };
            let name = if id == "codex" {
                label
            } else {
                format!("{} {label}", limits["limitName"].as_str().unwrap_or(id))
            };
            window(&mut rows, &name, &w["usedPercent"], &w["resetsAt"]);
        }
    };
    if let Some(all) = data["rateLimitsByLimitId"]
        .as_object()
        .filter(|m| !m.is_empty())
    {
        for (id, limits) in all {
            bucket(id, limits);
        }
    } else {
        bucket("codex", &data["rateLimits"]);
    }
    Ok(rows)
}

fn claude(input: &mut dyn Write, output: &mut dyn BufRead) -> io::Result<Vec<Value>> {
    // Control traffic only. skip_behaviors suppresses the CLI's transcript scan.
    let query = json!({"type":"control_request", "request_id":"bip",
        "request":{"subtype":"get_usage", "skip_behaviors":true}});
    writeln!(input, "{query}")?;
    let reply = loop {
        let msg = message(output)?;
        if msg["type"] == "control_response" && msg["response"]["request_id"] == "bip" {
            break msg;
        }
    };
    let response = &reply["response"];
    let data = &response["response"];
    if response["subtype"] != "success" || data["rate_limits_available"] == false {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut rows = Vec::new();
    let limits = &data["rate_limits"];
    if let Some(list) = limits["limits"].as_array() {
        for w in list {
            let name = match w["kind"].as_str() {
                Some("session") => "5h",
                Some("weekly_all") => "7d",
                Some("weekly_scoped") => {
                    w["scope"]["model"]["display_name"].as_str().unwrap_or("7d")
                }
                _ => continue,
            };
            window(&mut rows, name, &w["percent"], &w["resets_at"]);
        }
    }
    if rows.is_empty() {
        for (key, name) in [
            ("five_hour", "5h"),
            ("seven_day", "7d"),
            ("seven_day_opus", "Opus"),
            ("seven_day_sonnet", "Sonnet"),
        ] {
            let w = &limits[key];
            window(&mut rows, name, &w["utilization"], &w["resets_at"]);
        }
        if let Some(models) = limits["model_scoped"].as_array() {
            for w in models {
                if let Some(name) = w["display_name"].as_str()
                    && !rows.iter().any(|r| r["name"] == name)
                {
                    window(&mut rows, name, &w["utilization"], &w["resets_at"]);
                }
            }
        }
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_handshake_and_weekly_only_account() {
        let mut sent = Vec::new();
        let fixture = concat!(
            "{\"id\":0,\"result\":{}}\n{\"method\":\"account/updated\"}\n",
            r#"{"id":1,"result":{"rateLimits":{"primary":{"usedPercent":0,"windowDurationMins":10080,"resetsAt":1893456000},"secondary":null}}}"#
        );
        let rows = codex(&mut sent, &mut fixture.as_bytes()).unwrap();
        assert_eq!(rows, [json!({"name":"7d","used":0,"reset":1893456000})]);
        let mut sent = sent.as_slice();
        assert_eq!(message(&mut sent).unwrap()["method"], "initialize");
        assert_eq!(message(&mut sent).unwrap()["method"], "initialized");
        assert_eq!(
            message(&mut sent).unwrap()["method"],
            "account/rateLimits/read"
        );
        assert!(sent.is_empty());
    }

    #[test]
    fn codex_multi_bucket_does_not_repeat_the_legacy_view_or_invent_resets() {
        let limits = json!({"primary":{"usedPercent":24,"windowDurationMins":300,"resetsAt":1893456000},
            "secondary":{"usedPercent":58,"resetsAt":null}});
        let reply = json!({"id":1,"result":{"rateLimits":limits,"rateLimitsByLimitId":{
            "codex":limits,"codex_other":{"limitName":"Other","secondary":{
                "usedPercent":12,"windowDurationMins":60,"resetsAt":1893456200}}
        }}});
        let fixture = format!("{{\"id\":0,\"result\":{{}}}}\n{reply}\n");
        let rows = codex(&mut Vec::new(), &mut fixture.as_bytes()).unwrap();
        assert_eq!(
            rows,
            [
                json!({"name":"5h","used":24,"reset":1893456000}),
                json!({"name":"Other 1h","used":12,"reset":1893456200})
            ]
        );
    }

    #[test]
    fn claude_control_only_preserves_percent_and_converts_iso_resets() {
        let mut sent = Vec::new();
        let reply = json!({"type":"control_response","response":{"request_id":"bip","subtype":"success",
            "response":{"rate_limits":{"five_hour":{"utilization":0.5,"resets_at":"2030-01-01T01:00:00.123+01:00"},
                "seven_day":{"utilization":100,"resets_at":"2030-01-02T00:00:00Z"},
                "seven_day_opus":{"utilization":42,"resets_at":"invalid"}}}}});
        let rows = claude(&mut sent, &mut reply.to_string().as_bytes()).unwrap();
        assert_eq!(
            rows,
            [
                json!({"name":"5h","used":0.5,"reset":1893456000}),
                json!({"name":"7d","used":100,"reset":1893542400})
            ]
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&sent).unwrap(),
            json!({
                "type":"control_request","request_id":"bip","request":{"subtype":"get_usage","skip_behaviors":true}
            })
        );
    }

    #[test]
    fn ignores_unrelated_replies_and_rejects_errors() {
        let fixture = r#"{"id":0,"error":{"code":-32600}}"#;
        let mut sent = Vec::new();
        assert!(codex(&mut sent, &mut fixture.as_bytes()).is_err());
        assert_eq!(
            serde_json::from_slice::<Value>(&sent).unwrap()["method"],
            "initialize"
        );
        let fixture = r#"{"type":"control_response","response":{"request_id":"other","subtype":"success"}}
{"type":"control_response","response":{"request_id":"bip","subtype":"error"}}"#;
        assert!(claude(&mut Vec::new(), &mut fixture.as_bytes()).is_err());
    }
}
