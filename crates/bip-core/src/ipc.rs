//! JSON lines, protocol 1. Exchange {"version":1} before sending a request.
//! Each request gets one {"result":...} or {"error":"..."} response, in order.
pub use bip_platform::processes::SocketServer;
use bip_platform::processes::{LocalSocket, Processes};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    path::Path,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

pub const VERSION: u32 = 1;
const LIMIT: usize = 1024 * 1024;
const MISMATCH: &str = "Incompatible Bip protocol version";

fn read(stream: &mut impl BufRead) -> Result<Value, String> {
    let mut line = Vec::new();
    stream
        .take(LIMIT as u64 + 1)
        .read_until(b'\n', &mut line)
        .map_err(|e| e.to_string())?;
    if line.last() != Some(&b'\n') {
        return Err("Incomplete or oversized Bip message".into());
    }
    serde_json::from_slice(&line).map_err(|_| "Invalid Bip message".into())
}

fn write(stream: &mut impl Write, value: &Value) -> Result<(), String> {
    let mut line = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    if line.len() > LIMIT {
        return Err("Bip message exceeds 1 MiB".into());
    }
    line.push(b'\n');
    stream.write_all(&line).map_err(|e| e.to_string())
}

fn session(stream: impl Read + Write, dispatch: impl Fn(Value) -> Result<Value, String>) {
    let mut reader = BufReader::new(stream);
    let hello = json!({"version":VERSION});
    if read(&mut reader).as_ref() != Ok(&hello) {
        let _ = write(reader.get_mut(), &json!({"error":MISMATCH}));
        return;
    }
    if write(reader.get_mut(), &hello).is_err() {
        return;
    }
    loop {
        let request = match read(&mut reader) {
            Ok(value) => value,
            Err(error) => {
                let _ = write(reader.get_mut(), &json!({"error":error}));
                return;
            }
        };
        let response = match dispatch(request) {
            Ok(result) => json!({"result":result}),
            Err(error) => json!({"error":error}),
        };
        if write(reader.get_mut(), &response).is_err() {
            return;
        }
    }
}

/// Retain the returned guard in the kernel, not the UI. A slow command or a
/// confirmation dialog must not block other clients or the accept thread.
pub fn serve(
    platform: &impl LocalSocket,
    data: &Path,
    dispatch: impl Fn(Value) -> Result<Value, String> + Send + Sync + 'static,
) -> Result<SocketServer, String> {
    let dispatch = Arc::new(dispatch);
    platform
        .listen(data, move |stream| {
            // One reference per live session plus this accept loop's reference.
            if Arc::strong_count(&dispatch) > 16 {
                return;
            }
            let handler = dispatch.clone();
            let _ = thread::Builder::new()
                .name("bip request".into())
                .spawn(move || session(stream, |request| handler(request)));
        })
        .map_err(|e| e.to_string())
}

pub fn call(platform: &impl LocalSocket, data: &Path, request: &Value) -> Result<Value, String> {
    let stream = platform.connect(data).map_err(|e| match e.kind() {
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => "Bip is not running".to_string(),
        _ => e.to_string(),
    })?;
    let mut reader = BufReader::new(stream);
    let hello = json!({"version":VERSION});
    write(reader.get_mut(), &hello)?;
    if read(&mut reader)? != hello {
        return Err(MISMATCH.into());
    }
    write(reader.get_mut(), request)?;
    let mut reply = read(&mut reader)?;
    if let Some(error) = reply["error"].as_str() {
        return Err(error.to_owned());
    }
    reply
        .get_mut("result")
        .map(Value::take)
        .ok_or_else(|| "Invalid Bip reply".into())
}

#[derive(Clone, Debug, Serialize)]
pub struct Activity {
    pub id: String,
    pub title: String,
    pub progress: Option<f64>,
    pub when: Option<String>,
    pub finished: bool,
    #[serde(skip)]
    expires: Option<Instant>,
}

#[derive(Default)]
pub struct Island(Mutex<Vec<Activity>>);

#[derive(Deserialize)]
#[serde(tag = "method", deny_unknown_fields)]
enum Update {
    #[serde(rename = "island.push")]
    Push {
        id: String,
        title: String,
        progress: Option<f64>,
        when: Option<String>,
    },
    #[serde(rename = "island.end")]
    End { id: String, title: Option<String> },
    #[serde(rename = "island.list")]
    List {},
}

impl Island {
    /// The kernel supplies the frontmost bundle id, never the posting script.
    pub fn dispatch(&self, request: &Value, frontmost: Option<&str>) -> Result<Value, String> {
        self.at(request, frontmost, Instant::now())
    }

    fn at(&self, request: &Value, frontmost: Option<&str>, now: Instant) -> Result<Value, String> {
        let update = Update::deserialize(request).map_err(|e| e.to_string())?;
        let mut rows = self.0.lock().map_err(|_| "Island unavailable")?;
        rows.retain(|row| row.expires.is_none_or(|t| t > now));
        let valid =
            |s: &str| !s.trim().is_empty() && s.len() <= 1024 && !s.contains(char::is_control);
        match update {
            Update::Push {
                id,
                title,
                progress,
                when,
            } => {
                if !valid(&id) || !valid(&title) || !when.as_deref().is_none_or(valid) {
                    return Err("Invalid island id, title or bundle id".into());
                }
                if progress.is_some_and(|p| !(0.0..=1.0).contains(&p)) {
                    return Err("Progress must be between 0 and 1".into());
                }
                let previous = rows.iter().position(|r| r.id == id).map(|i| rows.remove(i));
                if rows.len() >= 128 {
                    return Err("Too many island activities".into());
                }
                let when = when.or_else(|| previous.filter(|r| !r.finished).and_then(|r| r.when));
                rows.insert(
                    0,
                    Activity {
                        id,
                        title,
                        progress,
                        when,
                        finished: false,
                        expires: None,
                    },
                );
            }
            Update::End { id, title } => {
                if !title.as_deref().is_none_or(valid) {
                    return Err("Invalid result title".into());
                }
                let i = rows
                    .iter()
                    .position(|r| r.id == id && !r.finished)
                    .ok_or("No such active island item")?;
                let mut row = rows.remove(i);
                if let Some(title) = title {
                    row.title = title;
                    row.progress = None;
                    row.finished = true;
                    row.expires = Some(now + Duration::from_secs(5));
                    rows.insert(0, row);
                }
            }
            Update::List {} => {
                let mut items: Vec<_> = rows.iter().collect();
                items.sort_by_key(|r| {
                    (
                        r.when.is_none() || r.when.as_deref() != frontmost,
                        r.progress.is_none(),
                    )
                });
                return Ok(json!(items));
            }
        }
        Ok(Value::Null)
    }
}

/// `names` comes from [island].processes, never from a socket request. Both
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
        Request::List {} => return Ok(Value::Array(
            platform
                .processes(names)?
                .into_iter()
                .map(|p| {
                    json!({
                        "id":p.id, "pid":p.pid, "name":p.name, "port":p.address.map(|a| a.port()),
                        "url":p.address.map(|a| format!("http://{a}")),
                    })
                })
                .collect(),
        )),
        Request::Open { id } => platform.open_server(names, &id)?,
        Request::Stop { id, force } => platform.stop_server(names, &id, force)?,
    }
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bip_platform::{Mac, processes::Process};
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };
    use tempfile::tempdir;

    #[test]
    fn private_versioned_socket_and_kernel_errors() {
        let temp = tempdir().unwrap();
        let data = temp.path();
        let path = data.join("run/bip.sock");
        let cmd = json!({"method":"run", "id":"demo", "args":["a\nb"]});
        assert_eq!(call(&Mac, data, &cmd).unwrap_err(), "Bip is not running");
        let (tx, rx) = std::sync::mpsc::channel();
        let server = serve(&Mac, data, move |req| {
            tx.send(req.clone()).unwrap();
            if req["method"] == "run" {
                Ok(req["args"].clone())
            } else {
                Err("Unknown method".into())
            }
        })
        .unwrap();
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(
            data.join("run").metadata().unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert!(serve(&Mac, data, Ok).is_err());
        let mut wrong = BufReader::new(Mac.connect(data).unwrap());
        write(wrong.get_mut(), &json!({"version":VERSION + 1})).unwrap();
        assert_eq!(read(&mut wrong).unwrap()["error"], MISMATCH);
        assert_eq!(call(&Mac, data, &cmd).unwrap(), cmd["args"]);
        assert_eq!(rx.try_recv().unwrap(), cmd);
        assert_eq!(
            call(&Mac, data, &json!({"method":"unknown"})).unwrap_err(),
            "Unknown method"
        );
        drop(server);
        assert!(!path.exists());
        assert!(serve(&Mac, data, Ok).is_ok());
    }

    #[test]
    fn refuses_non_private_or_substituted_paths() {
        let data = tempdir().unwrap();
        let dir = data.path().join("run");
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(serve(&Mac, data.path(), Ok).is_err());
        assert_eq!(
            Mac.connect(data.path()).unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        let file = dir.join("unrelated");
        fs::write(&file, b"keep").unwrap();
        let socket = dir.join("bip.sock");
        symlink(&file, &socket).unwrap();
        assert!(serve(&Mac, data.path(), Ok).is_err());
        assert!(socket.is_symlink());
        assert_eq!(fs::read(file).unwrap(), b"keep");
    }

    #[test]
    fn island_upserts_prioritizes_and_expires() {
        let island = Island::default();
        let now = Instant::now();
        let send = |request| island.at(&request, None, now);
        let list = |app, seconds| {
            island
                .at(
                    &json!({"method":"island.list"}),
                    app,
                    now + Duration::from_secs(seconds),
                )
                .unwrap()
        };
        send(json!({"method":"island.push", "id":"a", "title":"Build", "progress":0.1, "when":"demo"})).unwrap();
        send(json!({"method":"island.push", "id":"a", "title":"Build", "progress":0.4})).unwrap();
        assert!(
            send(json!({"method":"island.push", "id":"a", "title":"Bad", "progress":1.1})).is_err()
        );
        send(json!({"method":"island.push", "id":"b", "title":"Tests", "progress":0.2})).unwrap();
        assert_eq!(list(None, 0)[0]["id"], "b");
        assert_eq!(list(Some("demo"), 0)[0]["progress"], 0.4);
        send(json!({"method":"island.end", "id":"b"})).unwrap();
        send(json!({"method":"island.end", "id":"a", "title":"Passed"})).unwrap();
        assert_eq!(
            list(None, 4),
            json!([{"id":"a","title":"Passed","progress":null,"when":"demo","finished":true}])
        );
        assert_eq!(list(None, 5), json!([]));
    }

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
