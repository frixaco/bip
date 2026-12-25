//! NSH 0.10.1's macOS AppView does not take per-view UI sets. It snapshots
//! the process registry synchronously in AppView::load (app.rs:495–511),
//! including the shell's privileged Rust modules unless we exclude them.

use super::{manifest, runtime, status};
use nsh_core::JsonValue;
use nsh_platform_macos::{
    AppOptions, AppView, Components, NativeComponent,
    objc2::{MainThreadMarker, rc::Retained},
    objc2_app_kit::{NSAutoresizingMaskOptions, NSView},
    set_ui_sets,
};
use std::{cell::Cell, rc::Rc};

thread_local! { static EMBEDDING: Cell<bool> = const { Cell::new(false) }; }

pub(crate) fn register(components: &Components) {
    // AppView::new calls the shell's registrar even for embedded views. Do
    // not let a guest construct more AppViews or provide their programs.
    if EMBEDDING.get() {
        return;
    }
    components.register("bip.extension", Rc::new(|_| Box::new(Surface::new())));
}

pub(super) struct Surface {
    pub(super) view: Rc<AppView>,
    mounted: bool,
    track_view: bool,
    owner: Option<String>,
}

impl Surface {
    pub(super) fn new() -> Self {
        Self::create(true)
    }

    pub(super) fn new_task() -> Self {
        Self::create(false)
    }

    fn create(track_view: bool) -> Self {
        let mtm = MainThreadMarker::new().expect("AppViews are created on the main thread");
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
        // The native component host sets this frame itself. AppKit's second
        // resize from the initial zero-sized parent collapses it.
        view.view()
            .setAutoresizingMask(NSAutoresizingMaskOptions::empty());
        let _ = view.set_theme_overrides(Some(&runtime::merged_theme_json()));
        Self {
            view,
            mounted: false,
            track_view,
            owner: None,
        }
    }

    fn stop_view(&mut self) {
        self.view.stop();
        if self.track_view
            && let Some(prev) = self.owner.take()
        {
            super::view_stopped(&prev);
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.stop_view();
    }
}

impl NativeComponent for Surface {
    fn view(&self) -> Retained<NSView> {
        self.view.view()
    }

    fn set_prop(&mut self, key: &str, value: Option<&JsonValue>) {
        if key == "activation" {
            if self.mounted {
                let _ = self.view.host().send("bip.press", JsonValue::Null);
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
            .filter(|s| manifest::slug(s) && !status(s).disabled)
        else {
            return self.stop_view();
        };
        let Some(bundle) = runtime::bundle(name, program) else {
            return self.stop_view();
        };
        self.load(name, runtime::access_of(program), bundle);
    }
}

impl Surface {
    pub(super) fn load(
        &mut self,
        name: &str,
        access: bip_core::extensions::Access,
        bundle: nsh_engine::Bundle,
    ) {
        self.stop_view();
        runtime::connect(&self.view.host(), name, access);
        self.view.set_limits(runtime::extension_limits());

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
        let _ = self
            .view
            .set_theme_overrides(Some(&runtime::merged_theme_json()));
        self.view.load(bundle.into());
        if self.track_view {
            self.owner = Some(name.to_owned());
            super::view_started(name);
        }
    }
}
