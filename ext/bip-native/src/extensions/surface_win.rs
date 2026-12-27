//! Windows extension surface host using `nsh-platform-windows` `AppView` and `NativeComponent`.
//!
//! Mirrors macOS `surface.rs`: guest views receive only `nsh_base::registry()` (never Bip's
//! privileged `bip-native` modules), enforce `runtime::extension_limits()`, and share the same
//! `runtime::connect()` host channel and launcher card action delivery.

use super::{manifest, runtime};
use nsh_core::JsonValue;
use nsh_platform_windows::{
    AppOptions, AppView, Components, NativeComponent, set_ui_sets,
    windows::Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{
            DestroyWindow, GWL_EXSTYLE, GWL_STYLE, GetWindowLongPtrW, IsWindow, SWP_FRAMECHANGED,
            SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos,
            WS_BORDER, WS_CAPTION, WS_DLGFRAME, WS_EX_CLIENTEDGE, WS_EX_DLGMODALFRAME,
            WS_EX_STATICEDGE, WS_EX_WINDOWEDGE, WS_OVERLAPPEDWINDOW, WS_THICKFRAME,
        },
    },
};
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

pub(crate) fn register(components: &Components) {
    // AppView::new runs the shell's component registrar even for embedded views.
    // Never let a guest construct nested AppViews or load arbitrary bundles.
    if EMBEDDING.get() {
        return;
    }
    components.register("bip.extension", Rc::new(|_| Box::new(Surface::new())));
}

fn strip_window_chrome(hwnd: HWND) {
    // AppView::new(None, ...) creates a top-level WS_OVERLAPPEDWINDOW; nsh-platform-windows's
    // adopt() only clears WS_POPUP, leaving WS_CAPTION/WS_THICKFRAME non-client space (~38px)
    // unless we strip frame chrome before embedding as a WS_CHILD.
    let chrome = WS_OVERLAPPEDWINDOW.0 | WS_CAPTION.0 | WS_THICKFRAME.0 | WS_BORDER.0 | WS_DLGFRAME.0;
    let ex_chrome =
        WS_EX_WINDOWEDGE.0 | WS_EX_CLIENTEDGE.0 | WS_EX_DLGMODALFRAME.0 | WS_EX_STATICEDGE.0;
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        SetWindowLongPtrW(hwnd, GWL_STYLE, (style & !chrome) as isize);
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (ex_style & !ex_chrome) as isize);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

fn create_app_view(embedded: bool, theme_json: &str) -> Option<Rc<AppView>> {
    EMBEDDING.set(true);
    let created = AppView::new(
        None,
        AppOptions {
            transparent: true,
            limits: runtime::extension_limits(),
            ..Default::default()
        },
    )
    .ok();
    EMBEDDING.set(false);
    if let Some(ref view) = created {
        if embedded {
            strip_window_chrome(view.hwnd());
        }
        let _ = view.set_theme_overrides(Some(theme_json));
    }
    created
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
    let _ = LIVE_CARDS.try_with(|cell| {
        if let Ok(mut cards) = cell.try_borrow_mut() {
            if let Some(list) = cards.get_mut(widget_route) {
                list.retain(|w| {
                    w.upgrade()
                        .is_some_and(|existing| !Rc::ptr_eq(&existing, app_view))
                });
                if list.is_empty() {
                    cards.remove(widget_route);
                }
            }
        }
    });
}

/// Deliver a contextual card action directly to mounted launcher widget(s).
/// Must be called on the UI thread.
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

/// Dynamic Island is macOS-only (Decision 12), so island cache eviction is a no-op on Windows.
pub(super) fn evict_island_cache(_owner: Option<&str>) {}

pub(super) fn evict_island_cache_later(_owner: Option<String>) {}

pub(super) struct Surface {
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
        // nsh-platform-windows queries NativeComponent::window() immediately after
        // construction, so create the frameless AppView up front before adopt().
        let view = create_app_view(true, &runtime::merged_theme_json());
        Self {
            view,
            mounted: false,
            track_view: true,
            owner: None,
            route: None,
            widget: None,
            program: None,
        }
    }

    pub(super) fn new_task() -> Self {
        let view = create_app_view(false, &runtime::merged_theme_json());
        Self {
            view,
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
            // During nsh-engine thread teardown, nsh-platform-windows's internal TLS
            // registries (e.g. OVERLAYS) may already be destroyed before our SLOTS TLS
            // drops. Catch any AccessError panic so thread exit never aborts the process.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                view.stop();
            }));
        }
        if self.track_view {
            if let Some(prev) = self.owner.take() {
                super::view_stopped(&prev);
            }
        }
        self.route = None;
        self.widget = None;
        self.program = None;
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.stop_view();
        if let Some(view) = self.view.take() {
            let hwnd = view.hwnd();
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                drop(view);
            }));
            // Destroy the adopted child HWND so unmounted surfaces never leak hidden child windows.
            unsafe {
                if IsWindow(Some(hwnd)).as_bool() {
                    let _ = DestroyWindow(hwnd);
                }
            }
        }
    }
}

impl NativeComponent for Surface {
    fn window(&self) -> Option<HWND> {
        self.view.as_ref().map(|v| v.hwnd())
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

        if self.program.as_ref() == Some(program) && self.view.is_some() {
            return;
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
            false,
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
        _is_island: bool,
    ) {
        self.stop_view();
        let theme_json = runtime::merged_theme_json();
        let Some(app_view) = self.view.clone().or_else(|| {
            let created = create_app_view(self.track_view, &theme_json);
            self.view = created.clone();
            created
        }) else {
            return;
        };
        runtime::connect(&app_view.host(), name, access, bundled_trusted, widget_route);
        app_view.set_limits(runtime::extension_limits());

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
