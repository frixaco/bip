//! Dev server and watched-process listing and control for the Dynamic Island and palette.

use bip_platform::processes::Processes;
use serde::Deserialize;
use serde_json::{Value, json};

/// `names` comes from `[island].processes`, never from a socket request. Both
/// actions resolve the opaque id against a fresh list on the platform.
pub fn servers(
    platform: &impl Processes,
    names: &[String],
    request: &Value,
) -> Result<Value, String> {
    #[derive(Deserialize)]
    #[serde(tag = "method", deny_unknown_fields)]
    enum Request {
        #[serde(rename = "servers.list")]
        List {},
        #[serde(rename = "servers.open")]
        Open { id: String },
        #[serde(rename = "servers.stop")]
        Stop {
            id: String,
            #[serde(default)]
            force: bool,
        },
    }
    match Request::deserialize(request).map_err(|e| e.to_string())? {
        Request::List {} => {
            return Ok(Value::Array(
                platform
                    .processes(names)?
                    .into_iter()
                    .map(|p| {
                        json!({
                            "id": p.id,
                            "pid": p.pid,
                            "name": p.name,
                            "port": p.address.map(|a| a.port()),
                            "url": p.address.map(|a| format!("http://{a}")),
                        })
                    })
                    .collect(),
            ));
        }
        Request::Open { id } => platform.open_server(names, &id)?,
        Request::Stop { id, force } => platform.stop_server(names, &id, force)?,
    }
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bip_platform::processes::Process;

    #[test]
    fn server_actions_use_configured_names_and_no_consent_from_the_wire() {
        struct Fake;
        impl Processes for Fake {
            fn processes(&self, names: &[String]) -> Result<Vec<Process>, String> {
                assert_eq!(names, &["example"]);
                Ok(vec![Process {
                    id: "row".into(),
                    name: "demo".into(),
                    pid: 42,
                    address: Some("[::1]:8123".parse().unwrap()),
                }])
            }
            fn open_server(&self, _: &[String], id: &str) -> Result<(), String> {
                assert_eq!(id, "row");
                Ok(())
            }
            fn stop_server(&self, _: &[String], id: &str, force: bool) -> Result<(), String> {
                assert_eq!(id, "row");
                assert!(force);
                Err("Stop cancelled".into())
            }
        }
        let send = |request| servers(&Fake, &["example".into()], &request);
        let rows = send(json!({"method":"servers.list"})).unwrap();
        assert_eq!(rows[0]["url"], "http://[::1]:8123");
        assert!(send(json!({"method":"servers.list","names":["extra"]})).is_err());
        send(json!({"method":"servers.open","id":rows[0]["id"]})).unwrap();
        assert!(send(json!({"method":"servers.stop","id":"row","confirmed":true})).is_err());
        assert_eq!(
            send(json!({"method":"servers.stop","id":"row","force":true})).unwrap_err(),
            "Stop cancelled"
        );
    }
}
