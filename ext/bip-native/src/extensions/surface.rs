//! NSH 0.11's macOS AppView does not take per-view UI sets. It snapshots
//! the process registry synchronously in AppView::load, including the shell's
//! privileged Rust modules unless we exclude them.

use super::{
    runtime,
    surface_common::{
        self, EmbeddingGuard, dispatch_activation, enter_guest_ui_sets, is_embedding,
        parse_program, register_live_card, unregister_live_card,
    },
};
use nsh_core::{JsonValue, prelude::*};
use nsh_platform_macos::{
    AppOptions, AppView, Components, NativeComponent,
    objc2::{MainThreadMarker, rc::Retained},
    objc2_app_kit::{NSAutoresizingMaskOptions, NSView},
};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    sync::atomic::{AtomicU64, AtomicUsize, Ordering},
};

/// Maximum warm island `AppView`s retained in memory (each engine caps at 256 MiB).
const MAX_ISLAND_CACHE: usize = 4;

struct CachedIsland {
    program: JsonValue,
    view: Rc<AppView>,
    owner: String,
    parked_seq: u64,
}

static ISLAND_CACHE_COUNT: AtomicUsize = AtomicUsize::new(0);
static PARK_SEQ: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static ISLAND_CACHE: RefCell<BTreeMap<String, CachedIsland>> = const { RefCell::new(BTreeMap::new()) };
}

pub(crate) fn register(components: &Components) {
    // AppView::new calls the shell's registrar even for embedded views. Do
    // not let a guest construct more AppViews or provide their programs.
    if is_embedding() {
        return;
    }
    components.register("bip.extension", Rc::new(|_| Box::new(Surface::new())));
}

pub(super) fn send_card_action(widget_route: &str, action_id: &str) -> Result<(), String> {
    surface_common::send_card_action(widget_route, action_id)
}

fn create_app_view(mtm: MainThreadMarker, theme_json: &str) -> Rc<AppView> {
    let _embedding = EmbeddingGuard::enter();
    let view = AppView::new(
        mtm,
        AppOptions {
            transparent: true,
            limits: runtime::extension_limits(),
            ..Default::default()
        },
    );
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

fn stop_cached_island(entry: CachedIsland) {
    entry.view.view().removeFromSuperview();
    entry.view.stop();
    super::view_stopped(&entry.owner);
}

/// Stop and drop warm cached island AppViews for `owner` (or all when `None`).
/// Must be called on the main thread.
pub(super) fn evict_island_cache(owner: Option<&str>) {
    let evicted: Vec<CachedIsland> = ISLAND_CACHE
        .try_with(|cell| {
            let Ok(mut cache) = cell.try_borrow_mut() else {
                return Vec::new();
            };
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
        })
        .unwrap_or_default();
    for entry in evicted {
        stop_cached_island(entry);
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
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        spawn(async move {
            let _ = run_on_main_thread(move || evict_island_cache(owner.as_deref())).await;
        });
    }));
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
        let container = MainThreadMarker::new().map(|mtm| {
            let container = NSView::new(mtm);
            // The native component host sets this frame itself. AppKit's second
            // resize from the initial zero-sized parent collapses it.
            container.setAutoresizingMask(NSAutoresizingMaskOptions::empty());
            container.setAutoresizesSubviews(true);
            container
        });
        Self {
            container,
            view: None,
            mounted: false,
            track_view: true,
            owner: None,
            route: None,
            widget: None,
            program: None,
        }
    }

    pub(super) fn new_task() -> Result<Self, String> {
        let mtm = MainThreadMarker::new()
            .ok_or_else(|| "Task surfaces require the main thread".to_string())?;
        let view = create_app_view(mtm, &runtime::merged_theme_json());
        Ok(Self {
            container: None,
            view: Some(view),
            mounted: false,
            track_view: false,
            owner: None,
            route: None,
            widget: None,
            program: None,
        })
    }

    pub(super) fn host(&self) -> Option<nsh_engine::HostChannel> {
        self.view.as_ref().map(|view| view.host())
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
        let parked_seq = PARK_SEQ.fetch_add(1, Ordering::Relaxed);
        let evicted: Vec<CachedIsland> = ISLAND_CACHE
            .try_with(|cell| {
                let Ok(mut cache) = cell.try_borrow_mut() else {
                    return vec![CachedIsland {
                        program,
                        view,
                        owner,
                        parked_seq,
                    }];
                };
                let mut to_stop = Vec::new();
                if let Some(old) = cache.insert(
                    route.clone(),
                    CachedIsland {
                        program,
                        view,
                        owner,
                        parked_seq,
                    },
                ) {
                    to_stop.push(old);
                }
                while cache.len() > MAX_ISLAND_CACHE {
                    let oldest_key = cache
                        .iter()
                        .min_by_key(|(_, entry)| entry.parked_seq)
                        .map(|(k, _)| k.clone());
                    let Some(oldest_key) = oldest_key else {
                        break;
                    };
                    if let Some(oldest) = cache.remove(&oldest_key) {
                        to_stop.push(oldest);
                    }
                }
                ISLAND_CACHE_COUNT.store(cache.len(), Ordering::Release);
                to_stop
            })
            .unwrap_or_default();
        for old in evicted {
            stop_cached_island(old);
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
            dispatch_activation(&mut self.mounted, self.view.as_ref());
            return;
        }
        if key != "program" {
            return;
        }
        let Some(parsed) = parse_program(value) else {
            return self.stop_view();
        };

        // Skip redundant reload if this surface is already showing the exact program.
        if self.program.as_ref() == Some(parsed.program) && self.view.is_some() {
            return;
        }

        // Warm Island AppView Cache: reuse an already-booted AppView with zero QuickJS boot.
        if parsed.is_island
            && let Some(route_key) = parsed.route
        {
            let mut stale_to_stop: Option<CachedIsland> = None;
            let cached = ISLAND_CACHE
                .try_with(|cell| {
                    let Ok(mut cache) = cell.try_borrow_mut() else {
                        return None;
                    };
                    let matches = cache
                        .get(route_key)
                        .is_some_and(|entry| entry.program == *parsed.program);
                    let item = if matches {
                        cache.remove(route_key)
                    } else {
                        stale_to_stop = cache.remove(route_key);
                        None
                    };
                    ISLAND_CACHE_COUNT.store(cache.len(), Ordering::Release);
                    item
                })
                .ok()
                .flatten();
            // Stop any stale cached view OUTSIDE the RefCell borrow to prevent re-entrancy panics.
            if let Some(stale) = stale_to_stop {
                stop_cached_island(stale);
            }
            if let Some(cached) = cached {
                self.stop_view();
                if let Some(ref container) = self.container {
                    attach_subview(container, &cached.view);
                }
                self.view = Some(cached.view);
                self.owner = Some(cached.owner);
                self.route = Some(route_key.to_owned());
                self.widget = parsed.widget.map(str::to_owned);
                self.program = Some(cached.program);
                return;
            }
        }

        let Some(bundle) = runtime::bundle(parsed.name, parsed.program) else {
            return self.stop_view();
        };
        self.load(
            parsed.name,
            runtime::access_of(parsed.program),
            parsed.bundled_trusted,
            parsed.widget.map(str::to_owned),
            bundle,
            parsed.is_island,
        );
        self.route = parsed.route.map(str::to_owned);
        self.widget = parsed.widget.map(str::to_owned);
        self.program = Some(parsed.program.clone());
        if parsed.route.is_some_and(|r| r.starts_with("launcher:"))
            && let (Some(w), Some(av)) = (parsed.widget, &self.view)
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
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let theme_json = if is_island {
            runtime::island_theme_json()
        } else {
            runtime::merged_theme_json()
        };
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
        let _restore = enter_guest_ui_sets();
        let _ = app_view.set_theme_overrides(Some(&theme_json));
        app_view.load(bundle.into());
        if self.track_view {
            self.owner = Some(name.to_owned());
            super::view_started(name);
        }
    }
}
