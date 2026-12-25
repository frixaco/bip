//! Native file drag-out wrapper component for shelf chips and multi-file drag handles.
//!
//! Keeps all platform drag-session logic inside `bip_platform::island::drag` so
//! this crate stays free of OS-specific imports.

use nsh_core::prelude::*;
use std::{cell::Cell, rc::Rc};

/// Props for `<FileDragSource>`.
#[derive(Debug, Clone, PartialEq, Props)]
pub struct FileDragSourceProps {
    /// Local file paths to attach to the native drag session.
    pub paths: Prop<Vec<String>>,
    /// When true, pointer drags will not start a native drag session.
    #[prop(default)]
    pub disabled: Prop<bool>,
    /// Visual element (chip or drag handle) rendered inside this drag source.
    pub children: Children,
}

/// Wraps a file chip or multi-file drag handle so dragging past the pointer
/// threshold starts a native OS file drag session without interfering with
/// normal clicks or right-click context menus.
#[component]
pub fn FileDragSource(props: FileDragSourceProps) -> impl IntoElement {
    let paths = props.paths;
    let disabled = props.disabled;
    let origin = Rc::new(Cell::new(None::<(f64, f64)>));
    let started = Rc::new(Cell::new(false));

    let move_origin = Rc::clone(&origin);
    let move_started = Rc::clone(&started);
    let up_origin = Rc::clone(&origin);
    let up_started = Rc::clone(&started);
    let leave_origin = Rc::clone(&origin);
    let leave_started = Rc::clone(&started);

    view()
        .on_mouse_move(move |event: &MouseEvent| {
            if disabled.get() || event.pressed_button != Some(MouseButton::Left) {
                move_origin.set(None);
                move_started.set(false);
                return;
            }
            let current = (
                f64::from(event.page_position.x.0),
                f64::from(event.page_position.y.0),
            );
            let Some(start) = move_origin.get() else {
                move_origin.set(Some(current));
                return;
            };
            if move_started.get()
                || !bip_platform::island::drag::drag_threshold_exceeded(start, current)
            {
                return;
            }
            let list = paths.get();
            if list.is_empty() {
                return;
            }
            move_started.set(true);
            spawn(async move {
                let _ = run_on_main_thread(move || {
                    let _ = bip_platform::island::drag::begin_file_drag(&list);
                })
                .await;
            });
        })
        .on_mouse_up(move |_: &MouseEvent| {
            up_origin.set(None);
            up_started.set(false);
        })
        .on_mouse_leave(move |_: &MouseEvent| {
            leave_origin.set(None);
            leave_started.set(false);
        })
        .child(props.children)
}
