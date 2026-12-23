//! Keep resolution closed: compile strings, not a filesystem project. Even
//! import-time reads by a package resolver would bypass NSH's runtime policy.

use nsh_core::{JsonValue, access::Capabilities};
use nsh_engine::{Bundle, Chunk, HostChannel, HostSender, Policy};
use oxc::{allocator::Allocator, parser::Parser, span::SourceType};
use serde_json::json;
use std::{
    collections::BTreeMap,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

const API: &str = include_str!("../../../../packages/api/index.ts");

pub(super) fn compile(entry: &str, source: &str) -> Result<JsonValue, String> {
    let arena = Allocator::default();
    let parsed = Parser::new(&arena, source, SourceType::tsx()).parse();
    let line_at = |offset: u32| {
        source
            .bytes()
            .take(offset as usize)
            .filter(|b| *b == b'\n')
            .count()
            + 1
    };
    if let Some(error) = parsed.diagnostics.first() {
        let line = error
            .labels
            .first()
            .map_or(1, |span| line_at(span.offset()));
        return Err(format!("{entry}:{line}: {}", error.message));
    }
    let record = parsed.module_record;
    let forbidden = record
        .requested_modules
        .iter()
        .find(|(name, _)| name.as_str() != "@bip/api")
        .map(|(_, requests)| requests[0].span)
        .or_else(|| record.dynamic_imports.first().map(|request| request.span));
    if let Some(span) = forbidden {
        let line = line_at(span.start);
        return Err(format!(
            "{entry}:{line}: only static imports from @bip/api are supported"
        ));
    }
    let code =
        nsh_bundler::compile_module(entry, source, &[]).map_err(|e| format!("{entry}: {e}"))?;
    static API_CODE: OnceLock<Result<String, String>> = OnceLock::new();
    let api = API_CODE.get_or_init(|| nsh_bundler::compile_module("index.ts", API, &[]));
    Ok(json!({ "code": code, "api": api.as_ref().map_err(Clone::clone)? }))
}

pub(super) fn bundle(name: &str, program: &JsonValue) -> Option<Bundle> {
    let mut grants = Capabilities::default();
    grants.host = vec!["bip.subscribe".into(), "bip.set".into()];
    Some(
        Bundle::source(program["code"].as_str()?.into())
            .with_chunks([Chunk::source("@bip/api", program["api"].as_str()?.into())])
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

pub(super) fn connect(channel: &HostChannel, name: &str) {
    let scope = name.to_owned();
    let subscribed = AtomicBool::new(false);
    channel.handle("bip.subscribe", move |call| {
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
