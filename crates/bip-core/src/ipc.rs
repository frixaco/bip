//! JSON lines, protocol 1. Exchange {"version":1} before sending a request.
//! Each request gets one {"result":...} or {"error":"..."} response, in order.
//! Sending {"method":"events.subscribe"} replies {"result":{"subscribed":true}}
//! and switches the connection to push {"event":...} lines until disconnect.
use crate::api::Event;
pub use bip_platform::processes::SocketServer;
use bip_platform::processes::{LocalSocket, Processes};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    os::unix::net::UnixStream,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

pub const VERSION: u32 = 1;
const LIMIT: usize = 1024 * 1024;
const MISMATCH: &str = "Incompatible Bip protocol version";
const SUBSCRIBER_QUEUE: usize = 256;
const MAX_SUBSCRIBERS: usize = 32;
const SUBSCRIBE_POLL: Duration = Duration::from_millis(200);

fn read_optional(stream: &mut impl BufRead) -> Result<Option<Value>, String> {
    let mut line = Vec::new();
    let n = stream
        .take(LIMIT as u64 + 1)
        .read_until(b'\n', &mut line)
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Ok(None);
    }
    if line.last() != Some(&b'\n') {
        return Err("Incomplete or oversized Bip message".into());
    }
    serde_json::from_slice(&line)
        .map(Some)
        .map_err(|_| "Invalid Bip message".into())
}

fn read(stream: &mut impl BufRead) -> Result<Value, String> {
    read_optional(stream)?.ok_or_else(|| "Incomplete or oversized Bip message".into())
}

fn write(stream: &mut impl Write, value: &Value) -> Result<(), String> {
    let mut line = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    if line.len() > LIMIT {
        return Err("Bip message exceeds 1 MiB".into());
    }
    line.push(b'\n');
    stream.write_all(&line).map_err(|e| e.to_string())
}

struct Subscriber {
    id: u64,
    tx: SyncSender<Value>,
    stopped: Arc<AtomicBool>,
    evicted: Arc<AtomicBool>,
}

#[derive(Default)]
struct EventHubState {
    next_id: u64,
    subscribers: Vec<Subscriber>,
}

/// Non-blocking fanout hub for socket event subscribers.
/// Slow or disconnected subscribers are evicted immediately without blocking publishers.
#[derive(Clone, Default)]
pub struct EventHub {
    state: Arc<Mutex<EventHubState>>,
}

struct EventSubscription {
    id: u64,
    rx: Receiver<Value>,
    evicted: Arc<AtomicBool>,
    hub: EventHub,
}

impl Drop for EventSubscription {
    fn drop(&mut self) {
        self.hub.unsubscribe(self.id);
    }
}

impl EventHub {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn publish(&self, event: &Event) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if state.subscribers.is_empty() {
            return;
        }
        let Ok(value) = serde_json::to_value(event) else {
            return;
        };
        Self::fanout(&mut state.subscribers, &value);
    }

    pub fn publish_value(&self, event: Value) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if state.subscribers.is_empty() {
            return;
        }
        Self::fanout(&mut state.subscribers, &event);
    }

    pub fn subscriber_count(&self) -> usize {
        self.state
            .lock()
            .map(|state| state.subscribers.len())
            .unwrap_or(0)
    }

    fn fanout(subscribers: &mut Vec<Subscriber>, value: &Value) {
        subscribers.retain(|sub| {
            if sub.stopped.load(Ordering::Acquire) {
                return false;
            }
            if sub.tx.try_send(value.clone()).is_ok() {
                true
            } else {
                sub.evicted.store(true, Ordering::Release);
                false
            }
        });
    }

    fn subscribe(&self, stopped: &Arc<AtomicBool>) -> Result<EventSubscription, String> {
        let mut state = self.state.lock().map_err(|_| "Event hub unavailable")?;
        if stopped.load(Ordering::Acquire) {
            return Err("Bip is shutting down".into());
        }
        state
            .subscribers
            .retain(|sub| !sub.stopped.load(Ordering::Acquire));
        if state.subscribers.len() >= MAX_SUBSCRIBERS {
            return Err("Too many event subscribers".into());
        }
        state.next_id += 1;
        let id = state.next_id;
        let (tx, rx) = mpsc::sync_channel(SUBSCRIBER_QUEUE);
        let evicted = Arc::new(AtomicBool::new(false));
        state.subscribers.push(Subscriber {
            id,
            tx,
            stopped: stopped.clone(),
            evicted: evicted.clone(),
        });
        Ok(EventSubscription {
            id,
            rx,
            evicted,
            hub: self.clone(),
        })
    }

    fn unsubscribe(&self, id: u64) {
        if let Ok(mut state) = self.state.lock() {
            state.subscribers.retain(|sub| sub.id != id);
        }
    }

    fn prune_stopped(&self) {
        if let Ok(mut state) = self.state.lock() {
            state
                .subscribers
                .retain(|sub| !sub.stopped.load(Ordering::Acquire));
        }
    }
}

struct ServerGuard {
    hub: Option<EventHub>,
    stopped: Arc<AtomicBool>,
}

impl Drop for ServerGuard {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if let Some(hub) = &self.hub {
            hub.prune_stopped();
        }
    }
}

fn peer_closed(stream: &mut UnixStream) -> bool {
    if stream.set_nonblocking(true).is_err() {
        return true;
    }
    let mut buf = [0u8; 256];
    let mut closed = false;
    for _ in 0..64 {
        match stream.read(&mut buf) {
            Ok(0) => {
                closed = true;
                break;
            }
            Ok(_) => continue,
            Err(e) if e.kind() == ErrorKind::WouldBlock => break,
            Err(_) => {
                closed = true;
                break;
            }
        }
    }
    if stream.set_nonblocking(false).is_err() {
        return true;
    }
    closed
}

fn session(
    stream: UnixStream,
    dispatch: Arc<dyn Fn(Value) -> Result<Value, String> + Send + Sync>,
    events: Option<EventHub>,
    stopped: Arc<AtomicBool>,
) {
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
        let request = match read_optional(&mut reader) {
            Ok(Some(value)) => value,
            Ok(None) => return,
            Err(error) => {
                let _ = write(reader.get_mut(), &json!({"error":error}));
                return;
            }
        };
        if request["method"] == "events.subscribe" {
            if !request.as_object().is_some_and(|map| map.len() == 1) {
                if write(
                    reader.get_mut(),
                    &json!({"error":"Unexpected field in events.subscribe"}),
                )
                .is_err()
                {
                    return;
                }
                continue;
            }
            let Some(hub) = events.as_ref() else {
                if write(
                    reader.get_mut(),
                    &json!({"error":"Event subscriptions unavailable"}),
                )
                .is_err()
                {
                    return;
                }
                continue;
            };
            let subscription = match hub.subscribe(&stopped) {
                Ok(sub) => sub,
                Err(error) => {
                    if write(reader.get_mut(), &json!({"error":error})).is_err() {
                        return;
                    }
                    continue;
                }
            };
            // Release the RPC concurrency slot before entering long-lived push mode.
            drop(dispatch);
            if write(reader.get_mut(), &json!({"result":{"subscribed":true}})).is_err() {
                return;
            }
            let mut stream = reader.into_inner();
            loop {
                if stopped.load(Ordering::Acquire) || subscription.evicted.load(Ordering::Acquire) {
                    return;
                }
                match subscription.rx.recv_timeout(SUBSCRIBE_POLL) {
                    Ok(event) => {
                        if stopped.load(Ordering::Acquire)
                            || subscription.evicted.load(Ordering::Acquire)
                        {
                            return;
                        }
                        if write(&mut stream, &json!({"event":event})).is_err() {
                            return;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        if stopped.load(Ordering::Acquire) || peer_closed(&mut stream) {
                            return;
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        }
        let response = match dispatch(request) {
            Ok(result) => json!({"result":result}),
            Err(error) => json!({"error":error}),
        };
        if write(reader.get_mut(), &response).is_err() {
            return;
        }
    }
}

fn serve_inner(
    platform: &impl LocalSocket,
    data: &Path,
    dispatch: impl Fn(Value) -> Result<Value, String> + Send + Sync + 'static,
    events: Option<EventHub>,
) -> Result<SocketServer, String> {
    let dispatch: Arc<dyn Fn(Value) -> Result<Value, String> + Send + Sync> = Arc::new(dispatch);
    let guard = ServerGuard {
        hub: events,
        stopped: Arc::new(AtomicBool::new(false)),
    };
    platform
        .listen(data, move |stream| {
            if guard.stopped.load(Ordering::Acquire) {
                return;
            }
            // One reference per live RPC session plus this accept loop's reference.
            if Arc::strong_count(&dispatch) > 16 {
                return;
            }
            let handler = dispatch.clone();
            let hub = guard.hub.clone();
            let stopped = guard.stopped.clone();
            let _ = thread::Builder::new()
                .name("bip request".into())
                .spawn(move || session(stream, handler, hub, stopped));
        })
        .map_err(|e| e.to_string())
}

/// Retain the returned guard in the kernel, not the UI. A slow command or a
/// confirmation dialog must not block other clients or the accept thread.
pub fn serve(
    platform: &impl LocalSocket,
    data: &Path,
    dispatch: impl Fn(Value) -> Result<Value, String> + Send + Sync + 'static,
) -> Result<SocketServer, String> {
    serve_inner(platform, data, dispatch, None)
}

/// Serve both request/response RPC calls and `events.subscribe` push streams.
pub fn serve_with_events(
    platform: &impl LocalSocket,
    data: &Path,
    dispatch: impl Fn(Value) -> Result<Value, String> + Send + Sync + 'static,
    events: EventHub,
) -> Result<SocketServer, String> {
    serve_inner(platform, data, dispatch, Some(events))
}

fn connect_handshake(
    platform: &impl LocalSocket,
    data: &Path,
) -> Result<BufReader<UnixStream>, String> {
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
    Ok(reader)
}

pub fn call(platform: &impl LocalSocket, data: &Path, request: &Value) -> Result<Value, String> {
    let mut reader = connect_handshake(platform, data)?;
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

/// Subscribe to live kernel events over the local socket.
/// Invokes `on_event` for each pushed event JSON until it returns `false` or the server stops.
pub fn subscribe(
    platform: &impl LocalSocket,
    data: &Path,
    mut on_event: impl FnMut(Value) -> bool,
) -> Result<(), String> {
    let mut reader = connect_handshake(platform, data)?;
    write(reader.get_mut(), &json!({"method":"events.subscribe"}))?;
    let reply = read(&mut reader)?;
    if let Some(error) = reply["error"].as_str() {
        return Err(error.to_owned());
    }
    if reply["result"]["subscribed"] != json!(true) {
        return Err("Invalid Bip subscription reply".into());
    }
    // Subscriptions stay open indefinitely across idle periods.
    reader
        .get_mut()
        .set_read_timeout(None)
        .map_err(|e| e.to_string())?;
    while let Some(mut message) = read_optional(&mut reader)? {
        if let Some(error) = message["error"].as_str() {
            return Err(error.to_owned());
        }
        let event = message
            .get_mut("event")
            .map(Value::take)
            .ok_or_else(|| "Invalid Bip event".to_string())?;
        if !on_event(event) {
            break;
        }
    }
    Ok(())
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

    fn wait_for_subscribers(hub: &EventHub, expected: usize) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while hub.subscriber_count() != expected {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {expected} subscribers (got {})",
                hub.subscriber_count()
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn event_subscriptions_fanout_and_allow_concurrent_rpc() {
        let temp = tempdir().unwrap();
        let data = temp.path().to_path_buf();
        let hub = EventHub::new();
        let server = serve_with_events(
            &Mac,
            &data,
            |req| {
                if req["method"] == "ping" {
                    Ok(json!("pong"))
                } else {
                    Err("Unknown method".into())
                }
            },
            hub.clone(),
        )
        .unwrap();

        let mut handles = Vec::new();
        for _ in 0..3 {
            let dir = data.clone();
            handles.push(thread::spawn(move || {
                let mut seen = Vec::new();
                subscribe(&Mac, &dir, |event| {
                    seen.push(event);
                    seen.len() < 3
                })
                .unwrap();
                seen
            }));
        }
        wait_for_subscribers(&hub, 3);

        // Normal RPC works concurrently while subscribers are active.
        assert_eq!(call(&Mac, &data, &json!({"method":"ping"})).unwrap(), json!("pong"));

        hub.publish(&Event::Apps);
        hub.publish(&Event::Reload {
            name: "ai-usage".into(),
        });
        hub.publish(&Event::Level {
            channel: "volume".into(),
            percent: 42,
            muted: false,
        });

        let expected = vec![
            json!({"kind":"apps"}),
            json!({"kind":"reload","name":"ai-usage"}),
            json!({"kind":"level","channel":"volume","percent":42,"muted":false}),
        ];
        for handle in handles {
            assert_eq!(handle.join().unwrap(), expected);
        }
        wait_for_subscribers(&hub, 0);
        drop(server);
    }

    #[test]
    fn slow_and_disconnected_subscribers_never_block_publishers() {
        let temp = tempdir().unwrap();
        let data = temp.path().to_path_buf();
        let hub = EventHub::new();
        let server = serve_with_events(&Mac, &data, |_| Ok(Value::Null), hub.clone()).unwrap();

        // Connect a raw subscriber that acknowledges subscription but never reads events.
        let mut slow = BufReader::new(Mac.connect(&data).unwrap());
        let hello = json!({"version":VERSION});
        write(slow.get_mut(), &hello).unwrap();
        assert_eq!(read(&mut slow).unwrap(), hello);
        write(slow.get_mut(), &json!({"method":"events.subscribe"})).unwrap();
        assert_eq!(
            read(&mut slow).unwrap(),
            json!({"result":{"subscribed":true}})
        );
        wait_for_subscribers(&hub, 1);

        // Connect a healthy subscriber alongside the slow one.
        let dir = data.clone();
        let healthy = thread::spawn(move || {
            let mut count = 0usize;
            subscribe(&Mac, &dir, |_| {
                count += 1;
                count < 2
            })
            .unwrap();
            count
        });
        wait_for_subscribers(&hub, 2);

        // Fill the slow subscriber's bounded queue without blocking; use a large payload
        // so both the kernel socket buffer and channel fill quickly.
        let started = Instant::now();
        let payload = "x".repeat(4096);
        for i in 0..(SUBSCRIBER_QUEUE + 64) {
            hub.publish(&Event::Hotkey {
                id: format!("{i}:{payload}"),
            });
        }
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "publish blocked on slow subscriber"
        );
        assert_eq!(healthy.join().unwrap(), 2);

        // Dropping the slow client cleans up its subscriber entry even when idle.
        drop(slow);
        wait_for_subscribers(&hub, 0);
        drop(server);
    }

    #[test]
    fn server_stop_closes_active_subscribers_cleanly() {
        let temp = tempdir().unwrap();
        let data = temp.path().to_path_buf();
        let hub = EventHub::new();
        let server = serve_with_events(&Mac, &data, |_| Ok(Value::Null), hub.clone()).unwrap();

        let dir = data.clone();
        let sub = thread::spawn(move || {
            let mut seen = Vec::new();
            let result = subscribe(&Mac, &dir, |event| {
                seen.push(event);
                true
            });
            (result, seen)
        });
        wait_for_subscribers(&hub, 1);
        hub.publish(&Event::Island);

        // Give the subscriber a moment to read the first event, then stop the server.
        thread::sleep(Duration::from_millis(50));
        drop(server);

        let (result, seen) = sub.join().unwrap();
        assert_eq!(result, Ok(()));
        assert_eq!(seen, vec![json!({"kind":"island"})]);
        assert_eq!(hub.subscriber_count(), 0);
    }

    #[test]
    fn subscribe_rejects_unavailable_hub_and_unknown_fields() {
        let temp = tempdir().unwrap();
        let data = temp.path();
        let _server = serve(&Mac, data, |_| Ok(Value::Null)).unwrap();
        assert_eq!(
            subscribe(&Mac, data, |_| true).unwrap_err(),
            "Event subscriptions unavailable"
        );
        assert_eq!(
            call(&Mac, data, &json!({"method":"events.subscribe","extra":1})).unwrap_err(),
            "Unexpected field in events.subscribe"
        );
    }

    #[test]
    fn abrupt_eof_with_trailing_bytes_and_oversized_messages() {
        let temp = tempdir().unwrap();
        let data = temp.path().to_path_buf();
        let hub = EventHub::new();
        let server = serve_with_events(
            &Mac,
            &data,
            |req| {
                if req["method"] == "ping" {
                    Ok(json!("pong"))
                } else {
                    Err("Unknown method".into())
                }
            },
            hub.clone(),
        )
        .unwrap();

        // Client subscribes, sends trailing bytes, and abruptly closes without reading.
        {
            let mut raw = BufReader::new(Mac.connect(&data).unwrap());
            let hello = json!({"version":VERSION});
            write(raw.get_mut(), &hello).unwrap();
            assert_eq!(read(&mut raw).unwrap(), hello);
            write(raw.get_mut(), &json!({"method":"events.subscribe"})).unwrap();
            assert_eq!(
                read(&mut raw).unwrap(),
                json!({"result":{"subscribed":true}})
            );
            wait_for_subscribers(&hub, 1);
            raw.get_mut().write_all(b"trailing-bytes-before-eof\n").unwrap();
        }
        let started = Instant::now();
        wait_for_subscribers(&hub, 0);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "abrupt EOF subscriber cleanup took too long: {:?}",
            started.elapsed()
        );

        // Oversized message (> 1 MiB) is rejected by client helper AND by raw server read.
        let huge = json!({"method": "ping", "pad": "x".repeat(LIMIT + 64)});
        assert!(call(&Mac, &data, &huge).unwrap_err().contains("1 MiB"));

        let mut raw = BufReader::new(Mac.connect(&data).unwrap());
        let hello = json!({"version":VERSION});
        write(raw.get_mut(), &hello).unwrap();
        assert_eq!(read(&mut raw).unwrap(), hello);
        let mut oversized = vec![b'a'; LIMIT + 16];
        oversized.push(b'\n');
        let _ = raw.get_mut().write_all(&oversized);
        let err_reply = read(&mut raw).unwrap();
        assert!(
            err_reply["error"]
                .as_str()
                .is_some_and(|e| e.contains("oversized"))
        );

        // Server stays healthy for subsequent RPCs.
        assert_eq!(
            call(&Mac, &data, &json!({"method":"ping"})).unwrap(),
            json!("pong")
        );
        drop(server);
    }

    #[test]
    fn concurrent_subscribers_and_rpc_stress() {
        let temp = tempdir().unwrap();
        let data = temp.path().to_path_buf();
        let hub = EventHub::new();
        let server = serve_with_events(
            &Mac,
            &data,
            |req| Ok(req["n"].clone()),
            hub.clone(),
        )
        .unwrap();

        let mut subs = Vec::new();
        for _ in 0..8 {
            let dir = data.clone();
            subs.push(thread::spawn(move || {
                let mut count = 0usize;
                subscribe(&Mac, &dir, |_| {
                    count += 1;
                    count < 5
                })
                .unwrap();
                count
            }));
        }
        wait_for_subscribers(&hub, 8);

        let mut rpcs = Vec::new();
        for i in 0..16 {
            let dir = data.clone();
            rpcs.push(thread::spawn(move || {
                assert_eq!(
                    call(&Mac, &dir, &json!({"method":"echo","n":i})).unwrap(),
                    json!(i)
                );
            }));
        }
        for i in 0..5 {
            hub.publish(&Event::Hotkey {
                id: format!("stress-{i}"),
            });
        }
        for h in rpcs {
            h.join().unwrap();
        }
        for h in subs {
            assert_eq!(h.join().unwrap(), 5);
        }
        wait_for_subscribers(&hub, 0);
        drop(server);
    }
}
