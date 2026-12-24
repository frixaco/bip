//! Compile only the checked in-memory graph. No filesystem loader runs in JS.

use super::modules::Module;
use bip_core::{extensions, kernel::kernel};
use nsh_core::{JsonValue, access::Capabilities};
use nsh_engine::{Bundle, Chunk, HostCall, HostChannel, HostSender, Policy};
use serde_json::json;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{SyncSender, TrySendError, sync_channel},
    },
};

const API: &str = include_str!("../../../../packages/api/index.ts");

pub(super) fn compile(sources: &[Module]) -> Result<JsonValue, String> {
    let mut chunks = Vec::with_capacity(sources.len());
    for Module { path, source } in sources {
        let js =
            nsh_bundler::compile_module(path, source, &[]).map_err(|e| format!("{path}: {e}"))?;
        chunks.push(js);
    }
    static API_CODE: OnceLock<Result<String, String>> = OnceLock::new();
    let api = API_CODE.get_or_init(|| nsh_bundler::compile_module("index.ts", API, &[]));
    Ok(json!({ "chunks": chunks, "api": api.as_ref().map_err(Clone::clone)? }))
}

pub(super) fn bundle(name: &str, program: &JsonValue) -> Option<Bundle> {
    let mut grants = Capabilities::default();
    grants.host = vec!["bip.subscribe".into(), "bip.set".into()];
    if program["task"] == true {
        grants.host.push("bip.answer".into());
    }
    grants
        .host
        .extend(extensions::METHODS.iter().map(|s| (*s).into()));
    let mut chunks = vec![Chunk::source("@bip/api", program["api"].as_str()?.into())];
    for (id, code) in program["chunks"].as_array()?.iter().enumerate() {
        chunks.push(Chunk::source(
            format!("@bip/module/{id}"),
            code.as_str()?.into(),
        ));
    }
    Some(
        Bundle::source("import '@bip/module/0';".into())
            .with_chunks(chunks)
            .with_app_id(Some(&format!("com.frixaco.bip.prototype.ext.{name}")))
            .with_policy(Policy {
                harden: true,
                declared: Some(grants.clone()),
                granted: Some(grants),
            }),
    )
}

#[derive(Default)]
struct State {
    values: serde_json::Map<String, JsonValue>,
    listeners: Vec<HostSender>,
}

static STATES: Mutex<BTreeMap<String, State>> = Mutex::new(BTreeMap::new());

// AppView reuses a channel across loads. A late call from the outgoing VM
// must not run against the next guest's newly installed handlers.
fn available(scope: &str, call: &HostCall) -> bool {
    !call.sender().is_closed() && super::manifest::slug(scope) && !super::status(scope).disabled
}

type GuestCall = fn(&str, &str, JsonValue) -> Result<JsonValue, String>;

// NSH delivers calls on the engine thread. Start one bounded FIFO on first
// use; replacing the handlers drops its senders and retires the worker.
fn worker(scope: String, run: GuestCall) -> Result<SyncSender<HostCall>, String> {
    let (tx, rx) = sync_channel::<HostCall>(16);
    std::thread::Builder::new()
        .name("bip-extension".into())
        .spawn(move || {
            for mut call in rx {
                if !available(&scope, &call) {
                    call.reject("Extension unavailable");
                    continue;
                }
                let args = call.take_data();
                let result = run(&scope, call.name(), args);
                call.reply(result);
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(tx)
}

pub(super) fn connect(channel: &HostChannel, name: &str) {
    connect_with(channel, name, |owner, method, args| {
        extensions::call(kernel()?, owner, method, args)
    });
}

pub(super) fn connect_with(channel: &HostChannel, name: &str, run: GuestCall) {
    let queue = Arc::new(OnceLock::new());
    for &method in extensions::METHODS {
        let queue = queue.clone();
        let scope = name.to_owned();
        channel.handle(method, move |call| {
            if call.is_post() || !available(&scope, &call) {
                return call.reject("Extension unavailable");
            }
            let tx = match queue.get_or_init(|| worker(scope.clone(), run)) {
                Ok(tx) => tx,
                Err(error) => return call.reject(error),
            };
            match tx.try_send(call) {
                Ok(()) => (),
                Err(TrySendError::Full(call)) => call.reject("Too many pending extension requests"),
                Err(TrySendError::Disconnected(call)) => {
                    call.reject("Extension worker unavailable")
                }
            }
        });
    }
    let scope = name.to_owned();
    let subscribed = AtomicBool::new(false);
    channel.handle("bip.subscribe", move |call| {
        if !available(&scope, &call) {
            return call.reject("Extension unavailable");
        }
        if !subscribed.swap(true, Ordering::Relaxed) {
            let mut states = STATES.lock().unwrap();
            let state = states.entry(scope.clone()).or_default();
            state.listeners.retain(|listener| !listener.is_closed());
            let sender = call.sender();
            if sender.send("bip.state", JsonValue::Object(state.values.clone())) == Ok(true) {
                state.listeners.push(sender);
            }
        }
        call.resolve(JsonValue::Null);
    });
    let scope = name.to_owned();
    channel.handle("bip.set", move |call| {
        if !available(&scope, &call) {
            return call.reject("Extension unavailable");
        }
        let Some(key) = call.data()["key"]
            .as_str()
            .filter(|key| super::manifest::slug(key))
        else {
            return call.reject("Invalid state key");
        };
        let value = &call.data()["value"];
        if !(value.is_number()
            || value.is_boolean()
            || value.as_str().is_some_and(|s| s.len() <= 1024))
        {
            return call.reject("Expected a scalar of at most 1 KiB");
        }
        let mut states = STATES.lock().unwrap();
        let state = states.entry(scope.clone()).or_default();
        if state.values.len() >= 64 && !state.values.contains_key(key) {
            return call.reject("Too many state keys");
        }
        state.values.insert(key.into(), value.clone());
        state.listeners.retain(|sender| {
            sender.send("bip.state", JsonValue::Object(state.values.clone())) == Ok(true)
        });
        call.resolve(JsonValue::Null);
    });
}
