//! Windows extension surface host using `nsh-platform-windows` `AppView` and `NativeComponent`.
//!
//! Mirrors macOS `surface.rs`: guest views receive only `nsh_base::registry()` (never Bip's
//! privileged `bip-native` modules), enforce `runtime::extension_limits()`, and share the same
//! `runtime::connect()` host channel and launcher card action delivery.

use super::{
    runtime,
    surface_common::{
        self, EmbeddingGuard, dispatch_activation, enter_guest_ui_sets, is_embedding,
        parse_program, register_live_card, unregister_live_card,
    },
};
use nsh_core::JsonValue;
use nsh_platform_windows::{
    AppOptions, AppView, Components, NativeComponent,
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
use std::rc::Rc;

pub(crate) fn register(components: &Components) {
    // AppView::new runs the shell's component registrar even for embedded views.
    // Never let a guest construct nested AppViews or load arbitrary bundles.
    if is_embedding() {
        return;
    }
    components.register("bip.extension", Rc::new(|_| Box::new(Surface::new())));
}

pub(super) fn send_card_action(widget_route: &str, action_id: &str) -> Result<(), String> {
    surface_common::send_card_action(widget_route, action_id)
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
    let _embedding = EmbeddingGuard::enter();
    let created = AppView::new(
        None,
        AppOptions {
            transparent: true,
            limits: runtime::extension_limits(),
            ..Default::default()
        },
    )
    .ok();
    if let Some(ref view) = created {
        if embedded {
            strip_window_chrome(view.hwnd());
        }
        let _ = view.set_theme_overrides(Some(theme_json));
    }
    created
}

fn destroy_app_view(view: Rc<AppView>) {
    let is_last_owner = Rc::strong_count(&view) == 1;
    let hwnd = view.hwnd();
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        drop(view);
    }));
    // Only destroy the adopted child HWND if we dropped the final owner and the window is still live.
    if is_last_owner && !hwnd.0.is_null() {
        unsafe {
            if IsWindow(Some(hwnd)).as_bool() {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

/// Dynamic Island is macOS-only (Decision 12), so island cache eviction is a no-op on Windows.
pub(super) fn evict_island_cache(_owner: Option<&str>) {}

pub(super) fn evict_island_cache_later(_owner: Option<String>) {}

pub(super) struct Surface {
    pub(super) view: Option<Rc<AppView>>,
    mounted: bool,
    track_view: bool,
    owner: Option<String>,
    last_owner: Option<String>,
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
            last_owner: None,
            route: None,
            widget: None,
            program: None,
        }
    }

    pub(super) fn new_task() -> Result<Self, String> {
        let view = create_app_view(false, &runtime::merged_theme_json())
            .ok_or_else(|| "Unable to create Windows task AppView".to_string())?;
        Ok(Self {
            view: Some(view),
            mounted: false,
            track_view: false,
            owner: None,
            last_owner: None,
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
            // During nsh-engine thread teardown, nsh-platform-windows's internal TLS
            // registries (e.g. OVERLAYS) may already be destroyed before our SLOTS TLS
            // drops. Catch any AccessError panic so thread exit never aborts the process.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                view.stop();
            }));
        }
        if self.track_view
            && let Some(prev) = self.owner.take()
        {
            super::view_stopped(&prev);
        }
        self.route = None;
        self.widget = None;
        self.program = None;
    }

    fn reset_view(&mut self) {
        self.stop_view();
        self.last_owner = None;
        if let Some(view) = self.view.take() {
            destroy_app_view(view);
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.reset_view();
    }
}

impl NativeComponent for Surface {
    fn window(&self) -> Option<HWND> {
        self.view.as_ref().map(|v| v.hwnd())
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

        if self.program.as_ref() == Some(parsed.program) && self.view.is_some() {
            return;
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
            false,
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
        _is_island: bool,
    ) {
        // Never reuse an AppView across different extension owners.
        if self
            .last_owner
            .as_deref()
            .is_some_and(|previous| previous != name)
        {
            self.reset_view();
        } else {
            self.stop_view();
        }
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

        let _restore = enter_guest_ui_sets();
        let _ = app_view.set_theme_overrides(Some(&theme_json));
        app_view.load(bundle.into());
        self.last_owner = Some(name.to_owned());
        if self.track_view {
            self.owner = Some(name.to_owned());
            super::view_started(name);
        }
    }
}
