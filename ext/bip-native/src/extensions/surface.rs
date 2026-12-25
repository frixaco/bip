//! NSH 0.11's macOS AppView does not take per-view UI sets. It snapshots
//! the process registry synchronously in AppView::load, including the shell's
//! privileged Rust modules unless we exclude them.

use super::{manifest, runtime};
use nsh_core::{JsonValue, prelude::*};
use nsh_platform_macos::{
    AppOptions, AppView, Components, NativeComponent,
    objc2::{MainThreadMarker, rc::Retained},
    objc2_app_kit::{NSAutoresizingMaskOptions, NSView},
    set_ui_sets,
};
use serde_json::json;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::{Rc, Weak},
    sync::atomic::{AtomicUsize, Ordering},
};

struct CachedIsland {
    program: JsonValue,
    view: Rc<AppView>,
    owner: String,
}

static ISLAND_CACHE_COUNT: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static EMBEDDING: Cell<bool> = const { Cell::new(false) };
    static ISLAND_CACHE: RefCell<BTreeMap<String, CachedIsland>> = const { RefCell::new(BTreeMap::new()) };
    static LIVE_CARDS: RefCell<BTreeMap<String, Vec<Weak<AppView>>>> = const { RefCell::new(BTreeMap::new()) };
}

pub(crate) fn register(components: &Components) {
    // AppView::new calls the shell's registrar even for embedded views. Do
    // not let a guest construct more AppViews or provide their programs.
    if EMBEDDING.get() {
        return;
    }
    components.register("bip.extension", Rc::new(|_| Box::new(Surface::new())));
}

fn create_app_view(mtm: MainThreadMarker, theme_json: &str) -> Rc<AppView> {
    EMBEDDING.set(true);
    let view = AppView::new(
        mtm,
        AppOptions {
            transparent: true,
            limits: runtime::extension_limits(),
            ..Default::default()
        },
    );
    EMBEDDING.set(false);
    view.view()
        .setAutoresizingMask(NSAutoresizingMaskOptions::empty());
    let _ = view.set_theme_overrides(Some(theme_json));
    view
}

fn attach_subview(container: &NSView, app_view: &AppView) {
    let child = app_view.view();
    child.removeFromSuperview();
    child.setFrame(container.bounds());
    child.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    container.addSubview(&child);
}

fn register_live_card(widget_route: &str, app_view: &Rc<AppView>) {
    LIVE_CARDS.with_borrow_mut(|cards| {
        let list = cards.entry(widget_route.to_owned()).or_default();
        list.retain(|w| w.upgrade().is_some());
        if !list
            .iter()
            .any(|w| w.upgrade().is_some_and(|existing| Rc::ptr_eq(&existing, app_view)))
        {
            list.push(Rc::downgrade(app_view));
        }
    });
}

fn unregister_live_card(widget_route: &str, app_view: &Rc<AppView>) {
    LIVE_CARDS.with_borrow_mut(|cards| {
        if let Some(list) = cards.get_mut(widget_route) {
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
/// Must be called on the main thread.
pub(super) fn send_card_action(widget_route: &str, action_id: &str) -> Result<(), String> {
    let mut sent = 0usize;
    LIVE_CARDS.with_borrow_mut(|cards| {
        if let Some(list) = cards.get_mut(widget_route) {
            list.retain(|weak| match weak.upgrade() {
                Some(av) => {
                    if av
                        .host()
                        .send("bip.card_action", json!({ "id": action_id }))
                        .is_ok()
                    {
                        sent += 1;
                    }
                    true
                }
                None => false,
            });
            if list.is_empty() {
                cards.remove(widget_route);
            }
        }
    });
    if sent == 0 {
        return Err("Launcher widget is not mounted".into());
    }
    Ok(())
}

/// Stop and drop warm cached island AppViews for `owner` (or all when `None`).
/// Must be called on the main thread.
pub(super) fn evict_island_cache(owner: Option<&str>) {
    let evicted: Vec<CachedIsland> = ISLAND_CACHE.with_borrow_mut(|cache| {
        let keys: Vec<String> = cache
            .iter()
            .filter(|(_, entry)| owner.is_none_or(|o| entry.owner == o))
            .map(|(k, _)| k.clone())
            .collect();
        let mut removed = Vec::with_capacity(keys.len());
        for key in keys {
            if let Some(entry) = cache.remove(&key) {
                removed.push(entry);
            }
        }
        ISLAND_CACHE_COUNT.store(cache.len(), Ordering::Release);
        removed
    });
    for entry in evicted {
        entry.view.view().removeFromSuperview();
        entry.view.stop();
        super::view_stopped(&entry.owner);
    }
}

/// Evict cached island AppViews from synchronous callers without requiring an
/// active async runtime when the cache is empty (e.g. during headless unit tests).
pub(super) fn evict_island_cache_later(owner: Option<String>) {
    if ISLAND_CACHE_COUNT.load(Ordering::Acquire) == 0 {
        return;
    }
    if MainThreadMarker::new().is_some() {
        evict_island_cache(owner.as_deref());
        return;
    }
    spawn(async move {
        let _ = run_on_main_thread(move || evict_island_cache(owner.as_deref())).await;
    });
}

pub(super) struct Surface {
    container: Option<Retained<NSView>>,
    pub(super) view: Option<Rc<AppView>>,
    mounted: bool,
    track_view: bool,
    owner: Option<String>,
    route: Option<String>,
    widget: Option<String>,
    program: Option<JsonValue>,
}

impl Surface {
    pub(super) fn new() -> Self {
        let mtm = MainThreadMarker::new().expect("AppViews are created on the main thread");
        let container = NSView::new(mtm);
        // The native component host sets this frame itself. AppKit's second
        // resize from the initial zero-sized parent collapses it.
        container.setAutoresizingMask(NSAutoresizingMaskOptions::empty());
        container.setAutoresizesSubviews(true);
        Self {
            container: Some(container),
            view: None,
            mounted: false,
            track_view: true,
            owner: None,
            route: None,
            widget: None,
            program: None,
        }
    }

    pub(super) fn new_task() -> Self {
        let mtm = MainThreadMarker::new().expect("AppViews are created on the main thread");
        let view = create_app_view(mtm, &runtime::merged_theme_json());
        Self {
            container: None,
            view: Some(view),
            mounted: false,
            track_view: false,
            owner: None,
            route: None,
            widget: None,
            program: None,
        }
    }

    pub(super) fn host(&self) -> nsh_engine::HostChannel {
        self.view
            .as_ref()
            .expect("task surface always holds an AppView")
            .host()
    }

    fn stop_view(&mut self) {
        if let Some(ref view) = self.view {
            if let Some(ref widget) = self.widget {
                unregister_live_card(widget, view);
            }
            if self.container.is_some() {
                view.view().removeFromSuperview();
            }
            view.stop();
        }
        if self.track_view {
            self.view = None;
            if let Some(prev) = self.owner.take() {
                super::view_stopped(&prev);
            }
        }
        self.route = None;
        self.widget = None;
        self.program = None;
    }

    fn try_park_island(&mut self) -> bool {
        if !self.track_view {
            return false;
        }
        let Some(ref route) = self.route else {
            return false;
        };
        if !route.starts_with("island:") {
            return false;
        }
        let Some(ref owner) = self.owner else {
            return false;
        };
        if super::is_session_disabled(owner) {
            return false;
        }
        let (Some(view), Some(program)) = (self.view.take(), self.program.take()) else {
            return false;
        };
        let route = self.route.take().unwrap();
        let owner = self.owner.take().unwrap();
        self.widget = None;

        view.view().removeFromSuperview();
        let replaced = ISLAND_CACHE.with_borrow_mut(|cache| {
            let old = cache.insert(
                route,
                CachedIsland {
                    program,
                    view,
                    owner,
                },
            );
            ISLAND_CACHE_COUNT.store(cache.len(), Ordering::Release);
            old
        });
        if let Some(old) = replaced {
            old.view.view().removeFromSuperview();
            old.view.stop();
            super::view_stopped(&old.owner);
        }
        true
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        if !self.try_park_island() {
            self.stop_view();
        }
    }
}

impl NativeComponent for Surface {
    fn view(&self) -> Retained<NSView> {
        self.container
            .as_ref()
            .expect("mounted surface always has a container NSView")
            .clone()
    }

    fn set_prop(&mut self, key: &str, value: Option<&JsonValue>) {
        if key == "activation" {
            if self.mounted
                && let Some(ref view) = self.view
            {
                let _ = view.host().send("bip.press", JsonValue::Null);
            }
            self.mounted = true;
            return;
        }
        if key != "program" {
            return;
        }
        let Some(program) = value else {
            return self.stop_view();
        };
        let Some(name) = program["name"]
            .as_str()
            .filter(|s| manifest::slug(s) && !super::is_session_disabled(s))
        else {
            return self.stop_view();
        };
        let route = program["route"].as_str();
        let widget = program["widget"].as_str();
        let bundled_trusted = program["bundled"].as_bool().unwrap_or(false);
        let is_island = route.is_some_and(|r| r.starts_with("island:"))
            || program["surface"]["kind"].as_str() == Some("island");

        // Skip redundant reload if this surface is already showing the exact program.
        if self.program.as_ref() == Some(program) && self.view.is_some() {
            return;
        }

        // Warm Island AppView Cache: reuse an already-booted AppView with zero QuickJS boot.
        if is_island
            && let Some(route_key) = route
        {
            let cached = ISLAND_CACHE.with_borrow_mut(|cache| {
                let matches = cache
                    .get(route_key)
                    .is_some_and(|entry| entry.program == *program);
                let item = if matches {
                    cache.remove(route_key)
                } else {
                    // Evict stale cached entry for this route before loading fresh.
                    if let Some(stale) = cache.remove(route_key) {
                        stale.view.view().removeFromSuperview();
                        stale.view.stop();
                        super::view_stopped(&stale.owner);
                    }
                    None
                };
                ISLAND_CACHE_COUNT.store(cache.len(), Ordering::Release);
                item
            });
            if let Some(cached) = cached {
                self.stop_view();
                if let Some(ref container) = self.container {
                    attach_subview(container, &cached.view);
                }
                self.view = Some(cached.view);
                self.owner = Some(cached.owner);
                self.route = Some(route_key.to_owned());
                self.widget = widget.map(str::to_owned);
                self.program = Some(cached.program);
                return;
            }
        }

        let Some(bundle) = runtime::bundle(name, program) else {
            return self.stop_view();
        };
        self.load(
            name,
            runtime::access_of(program),
            bundled_trusted,
            widget.map(str::to_owned),
            bundle,
            is_island,
        );
        self.route = route.map(str::to_owned);
        self.widget = widget.map(str::to_owned);
        self.program = Some(program.clone());
        if route.is_some_and(|r| r.starts_with("launcher:"))
            && let (Some(w), Some(av)) = (widget, &self.view)
        {
            register_live_card(w, av);
        }
    }
}

impl Surface {
    pub(super) fn load(
        &mut self,
        name: &str,
        access: bip_core::extensions::Access,
        bundled_trusted: bool,
        widget_route: Option<String>,
        bundle: nsh_engine::Bundle,
        is_island: bool,
    ) {
        self.stop_view();
        let theme_json = if is_island {
            runtime::island_theme_json()
        } else {
            runtime::merged_theme_json()
        };
        let mtm = MainThreadMarker::new().expect("AppViews are loaded on the main thread");
        let app_view = match self.view.clone() {
            Some(existing) => existing,
            None => {
                let created = create_app_view(mtm, &theme_json);
                self.view = Some(created.clone());
                created
            }
        };
        if let Some(ref container) = self.container {
            attach_subview(container, &app_view);
        }
        runtime::connect(&app_view.host(), name, access, bundled_trusted, widget_route);
        app_view.set_limits(runtime::extension_limits());

        // Only AppKit's main thread loads views. No await or JS runs here.
        // Restore the exact sets of Bip's generated macos-{host,app}
        // immediately after the snapshot, including on unwinding. Capabilities
        // alone do NOT restrict imports of an app's own Rust modules.
        struct RestoreShell;
        impl Drop for RestoreShell {
            fn drop(&mut self) {
                set_ui_sets(vec![nsh_base::registry(), crate::registry()]);
            }
        }
        let _restore = RestoreShell;
        set_ui_sets(vec![nsh_base::registry()]);
        let _ = app_view.set_theme_overrides(Some(&theme_json));
        app_view.load(bundle.into());
        if self.track_view {
            self.owner = Some(name.to_owned());
            super::view_started(name);
        }
    }
}
