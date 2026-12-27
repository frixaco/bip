//! Shared platform-agnostic helpers for macOS and Windows extension surfaces.

use super::manifest;
use nsh_core::JsonValue;
#[cfg(target_os = "macos")]
use nsh_platform_macos::{AppView, set_ui_sets};
#[cfg(target_os = "windows")]
use nsh_platform_windows::{AppView, set_ui_sets};
use serde_json::json;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::{Rc, Weak},
};

thread_local! {
    static EMBEDDING: Cell<bool> = const { Cell::new(false) };
    static LIVE_CARDS: RefCell<BTreeMap<String, Vec<Weak<AppView>>>> = const { RefCell::new(BTreeMap::new()) };
}

/// Returns true while creating a nested guest `AppView`, preventing recursive registration.
pub(super) fn is_embedding() -> bool {
    EMBEDDING.try_with(Cell::get).unwrap_or(false)
}

/// Panic-safe RAII guard that marks `EMBEDDING = true` while `AppView::new` runs.
pub(super) struct EmbeddingGuard {
    prev: bool,
}

impl EmbeddingGuard {
    pub(super) fn enter() -> Self {
        let prev = EMBEDDING.try_with(|c| c.replace(true)).unwrap_or(false);
        Self { prev }
    }
}

impl Drop for EmbeddingGuard {
    fn drop(&mut self) {
        let _ = EMBEDDING.try_with(|c| c.set(self.prev));
    }
}

/// Restores Bip's full UI module sets after loading a sandboxed guest bundle,
/// including on panic unwind.
pub(super) struct RestoreShell;

impl Drop for RestoreShell {
    fn drop(&mut self) {
        set_ui_sets(vec![nsh_base::registry(), crate::registry()]);
    }
}

/// Temporarily restricts NSH's UI registry to `nsh_base::registry()` while a guest
/// `AppView` snapshots its modules.
pub(super) fn enter_guest_ui_sets() -> RestoreShell {
    set_ui_sets(vec![nsh_base::registry()]);
    RestoreShell
}

pub(super) fn register_live_card(widget_route: &str, app_view: &Rc<AppView>) {
    let _ = LIVE_CARDS.try_with(|cell| {
        if let Ok(mut cards) = cell.try_borrow_mut() {
            let list = cards.entry(widget_route.to_owned()).or_default();
            list.retain(|w| w.upgrade().is_some());
            if !list
                .iter()
                .any(|w| w.upgrade().is_some_and(|existing| Rc::ptr_eq(&existing, app_view)))
            {
                list.push(Rc::downgrade(app_view));
            }
        }
    });
}

pub(super) fn unregister_live_card(widget_route: &str, app_view: &Rc<AppView>) {
    let _ = LIVE_CARDS.try_with(|cell| {
        if let Ok(mut cards) = cell.try_borrow_mut()
            && let Some(list) = cards.get_mut(widget_route)
        {
            list.retain(|w| {
                w.upgrade()
                    .is_some_and(|existing| !Rc::ptr_eq(&existing, app_view))
            });
            if list.is_empty() {
                cards.remove(widget_route);
            }
        }
    });
}

/// Deliver a contextual ⌘K card action directly to the mounted launcher widget(s).
/// Must be called on the UI / main thread.
pub(super) fn send_card_action(widget_route: &str, action_id: &str) -> Result<(), String> {
    // Collect live Rc clones before sending so a re-entrant callback cannot panic the RefCell.
    let targets: Vec<Rc<AppView>> = LIVE_CARDS
        .try_with(|cell| {
            let Ok(mut cards) = cell.try_borrow_mut() else {
                return Vec::new();
            };
            let mut live = Vec::new();
            if let Some(list) = cards.get_mut(widget_route) {
                list.retain(|weak| match weak.upgrade() {
                    Some(av) => {
                        live.push(av);
                        true
                    }
                    None => false,
                });
                if list.is_empty() {
                    cards.remove(widget_route);
                }
            }
            live
        })
        .unwrap_or_default();

    let mut sent = 0usize;
    for av in targets {
        if av
            .host()
            .send("bip.card_action", json!({ "id": action_id }))
            .is_ok()
        {
            sent += 1;
        }
    }
    if sent == 0 {
        return Err("Launcher widget is not mounted".into());
    }
    Ok(())
}

/// Forward launcher Return activation to a mounted surface after its initial mount.
pub(super) fn dispatch_activation(mounted: &mut bool, view: Option<&Rc<AppView>>) {
    if *mounted
        && let Some(view) = view
    {
        let _ = view.host().send("bip.press", JsonValue::Null);
    }
    *mounted = true;
}

/// Validated metadata extracted from a `program` prop before loading an `AppView`.
pub(super) struct ParsedProgram<'a> {
    pub(super) program: &'a JsonValue,
    pub(super) name: &'a str,
    pub(super) route: Option<&'a str>,
    pub(super) widget: Option<&'a str>,
    pub(super) bundled_trusted: bool,
    #[cfg_attr(target_os = "windows", allow(dead_code))]
    pub(super) is_island: bool,
}

pub(super) fn parse_program(value: Option<&JsonValue>) -> Option<ParsedProgram<'_>> {
    let program = value?;
    let name = program["name"]
        .as_str()
        .filter(|s| manifest::slug(s) && !super::is_session_disabled(s))?;
    let route = program["route"].as_str();
    let widget = program["widget"].as_str();
    let bundled_trusted = program["bundled"].as_bool().unwrap_or(false);
    let is_island = route.is_some_and(|r| r.starts_with("island:"))
        || program["surface"]["kind"].as_str() == Some("island");
    Some(ParsedProgram {
        program,
        name,
        route,
        widget,
        bundled_trusted,
        is_island,
    })
}
