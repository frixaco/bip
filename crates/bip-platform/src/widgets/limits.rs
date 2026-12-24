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
    let windows = match provider {
        "codex" => {
            let (mut input, mut output) = probe::start("codex", &["app-server"], 10)?;
            codex(&mut input, &mut output)
        }
        "antigravity" => {
            let (_, mut output) = probe::start("agy", &["usage", "--json"], 10)?;
            autoreleasepool(|_| antigravity(&mut output))
        }
        _ => return Err("Unknown limits provider".into()),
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

fn antigravity(output: &mut dyn BufRead) -> io::Result<Vec<Value>> {
    let reply = message(output)?;
    let command = &reply["command"];
    if reply["status"] != "SUCCESS" || command["name"] != "usage" {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let groups = command["data"]["groups"]
        .as_array()
        .ok_or(io::ErrorKind::InvalidData)?;
    // The CLI also reports third-party model pools with the same window names.
    let buckets = groups
        .iter()
        .flat_map(|group| group["buckets"].as_array().into_iter().flatten());
    let mut rows = Vec::new();
    for (id, name) in [("gemini-5h", "5h"), ("gemini-weekly", "7d")] {
        let Some(bucket) = buckets.clone().find(|b| b["id"] == id) else {
            continue;
        };
        let Some(left) = bucket["remaining_fraction"]
            .as_f64()
            .filter(|n| (0.0..=1.0).contains(n))
        else {
            continue;
        };
        if left == 1.0 && bucket["reset_time"].is_null() {
            // An unused window has no start or reset yet.
            rows.push(json!({"name":name,"used":0,"reset":null}));
        } else {
            let used = (100.0 - 100.0 * left).round() as u8;
            window(&mut rows, name, &json!(used), &bucket["reset_time"]);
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
    fn antigravity_shows_gemini_usage_in_window_order_not_remaining_quota() {
        let reply = json!({"status":"SUCCESS","command":{"name":"usage","data":{"groups":[
            {"buckets":[{"id":"3p-5h","window":"5h","remaining_fraction":0,"reset_time":"2030-01-01T00:00:00Z"}]},
            {"buckets":[
                {"id":"gemini-weekly","remaining_fraction":0,"reset_time":"2030-01-02T00:00:00Z"},
                {"id":"gemini-5h","remaining_fraction":0.973,"reset_time":"2030-01-01T01:00:00.123+01:00"}
            ]}
        ]}}});
        let rows = antigravity(&mut reply.to_string().as_bytes()).unwrap();
        assert_eq!(
            rows,
            [
                json!({"name":"5h","used":3,"reset":1893456000}),
                json!({"name":"7d","used":100,"reset":1893542400})
            ]
        );
    }

    #[test]
    fn antigravity_distinguishes_unused_windows_from_malformed_data() {
        let reply = json!({"status":"SUCCESS","command":{"name":"usage","data":{"groups":[{"buckets":[
            {"id":"gemini-weekly","remaining_fraction":1.001,"reset_time":"2030-01-02T00:00:00Z"},
            {"id":"gemini-5h","remaining_fraction":1.0}
        ]}]}}});
        assert_eq!(
            antigravity(&mut reply.to_string().as_bytes()).unwrap(),
            [json!({"name":"5h","used":0,"reset":null})]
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
        let fixture = r#"{"status":"ERROR","command":{"name":"usage","data":{"groups":[]}}}"#;
        assert!(antigravity(&mut fixture.as_bytes()).is_err());
    }
}
