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
    components.register(
        "bip.extension",
        Rc::new(|_| {
            let mtm = MainThreadMarker::new().expect("native components mount on the main thread");
            EMBEDDING.set(true);
            let view = AppView::new(
                mtm,
                AppOptions {
                    transparent: true,
                    ..Default::default()
                },
            );
            EMBEDDING.set(false);
            // The native component host sets this frame itself. AppKit's
            // second resize from the initial zero-sized parent collapses it.
            view.view()
                .setAutoresizingMask(NSAutoresizingMaskOptions::empty());
            // Each engine starts with its own theme, not the containing window's.
            let _ = view.set_theme_overrides(Some(include_str!("../../../../theme.json")));
            Box::new(Surface {
                view,
                mounted: false,
            })
        }),
    );
}

struct Surface {
    view: Rc<AppView>,
    mounted: bool,
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.view.stop();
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
            return self.view.stop();
        };
        let Some(name) = program["name"]
            .as_str()
            .filter(|s| manifest::slug(s) && !status(s).disabled)
        else {
            return self.view.stop();
        };
        let Some(bundle) = runtime::bundle(name, program) else {
            return self.view.stop();
        };
        self.view.stop();
        runtime::connect(&self.view.host(), name);

        // Only AppKit's main thread loads views. No await or JS runs here.
        // Restore the exact sets of this prototype's generated macos-{host,app}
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
        self.view.load(bundle.into());
    }
}
