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

/// Tracks pointer press/move/leave transitions so drags past the threshold
/// start once without hijacking external drags or breaking normal clicks.
#[derive(Default, Debug, Clone, Copy, PartialEq)]
struct DragGesture {
    last_unpressed: Option<(f64, f64)>,
    origin: Option<(f64, f64)>,
    entered_pressed: bool,
    started: bool,
}

impl DragGesture {
    fn on_enter(&mut self, pos: (f64, f64), left_pressed: bool, disabled: bool) {
        self.origin = None;
        self.started = false;
        if disabled {
            self.last_unpressed = None;
            self.entered_pressed = false;
        } else if left_pressed {
            self.last_unpressed = None;
            self.entered_pressed = true;
        } else {
            self.last_unpressed = Some(pos);
            self.entered_pressed = false;
        }
    }

    fn on_press_down(&mut self, pos: (f64, f64), clicks: u32, disabled: bool) {
        if disabled {
            *self = Self::default();
            return;
        }
        if clicks == 0 {
            return;
        }
        self.origin = Some(pos);
        self.started = false;
        self.entered_pressed = false;
    }

    fn on_move(&mut self, pos: (f64, f64), left_pressed: bool, disabled: bool) -> bool {
        if disabled {
            *self = Self::default();
            return false;
        }
        if !left_pressed {
            self.origin = None;
            self.started = false;
            self.entered_pressed = false;
            self.last_unpressed = Some(pos);
            return false;
        }
        if self.entered_pressed || self.started {
            return false;
        }
        let start = match self.origin {
            Some(origin) => origin,
            None => {
                let seeded = self.last_unpressed.unwrap_or(pos);
                self.origin = Some(seeded);
                seeded
            }
        };
        if bip_platform::island::drag::drag_threshold_exceeded(start, pos) {
            self.started = true;
            true
        } else {
            false
        }
    }

    fn on_up(&mut self, pos: (f64, f64)) {
        self.origin = None;
        self.started = false;
        self.entered_pressed = false;
        self.last_unpressed = Some(pos);
    }

    fn on_leave(&mut self, pos: (f64, f64), left_pressed: bool, disabled: bool) -> bool {
        let should_start = if !disabled && left_pressed && !self.entered_pressed && !self.started {
            self.origin
                .or(self.last_unpressed)
                .is_some_and(|start| bip_platform::island::drag::drag_threshold_exceeded(start, pos))
        } else {
            false
        };
        *self = Self::default();
        should_start
    }
}

fn event_point(event: &MouseEvent) -> (f64, f64) {
    (
        f64::from(event.page_position.x.0),
        f64::from(event.page_position.y.0),
    )
}

fn press_point(event: &PressEvent) -> (f64, f64) {
    (
        f64::from(event.page_position.x.0),
        f64::from(event.page_position.y.0),
    )
}

fn launch_drag(paths: &Prop<Vec<String>>) {
    let list = paths.get();
    if list.is_empty() {
        return;
    }
    spawn(async move {
        match run_on_main_thread(move || bip_platform::island::drag::begin_file_drag(&list)).await {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => eprintln!("bip: file drag failed: {error}"),
            Err(error) => eprintln!("bip: file drag dispatch failed: {error}"),
        }
    });
}

/// Wraps a file chip or multi-file drag handle so dragging past the pointer
/// threshold starts a native OS file drag session without interfering with
/// normal clicks or right-click context menus.
#[component]
pub fn FileDragSource(props: FileDragSourceProps) -> impl IntoElement {
    let paths = props.paths;
    let disabled = props.disabled;
    let gesture = Rc::new(Cell::new(DragGesture::default()));

    let enter_gesture = Rc::clone(&gesture);
    let enter_disabled = disabled;
    let down_gesture = Rc::clone(&gesture);
    let down_disabled = disabled;
    let move_gesture = Rc::clone(&gesture);
    let move_paths = paths;
    let move_disabled = disabled;
    let up_gesture = Rc::clone(&gesture);
    let leave_gesture = Rc::clone(&gesture);
    let leave_paths = paths;
    let leave_disabled = disabled;

    view()
        .on_mouse_enter(move |event: &MouseEvent| {
            let mut state = enter_gesture.get();
            state.on_enter(
                event_point(event),
                event.pressed_button == Some(MouseButton::Left),
                enter_disabled.get(),
            );
            enter_gesture.set(state);
        })
        .on_press_down(move |event: &PressEvent| {
            let mut state = down_gesture.get();
            state.on_press_down(press_point(event), event.clicks, down_disabled.get());
            down_gesture.set(state);
        })
        .on_mouse_move(move |event: &MouseEvent| {
            let mut state = move_gesture.get();
            let should_start = state.on_move(
                event_point(event),
                event.pressed_button == Some(MouseButton::Left),
                move_disabled.get(),
            );
            move_gesture.set(state);
            if should_start {
                launch_drag(&move_paths);
            }
        })
        .on_mouse_up(move |event: &MouseEvent| {
            let mut state = up_gesture.get();
            state.on_up(event_point(event));
            up_gesture.set(state);
        })
        .on_mouse_leave(move |event: &MouseEvent| {
            let mut state = leave_gesture.get();
            let should_start = state.on_leave(
                event_point(event),
                event.pressed_button == Some(MouseButton::Left),
                leave_disabled.get(),
            );
            leave_gesture.set(state);
            if should_start {
                launch_drag(&leave_paths);
            }
        })
        .child(props.children)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_click_with_small_jitter_does_not_start_drag() {
        let mut g = DragGesture::default();
        g.on_enter((40.0, 16.0), false, false);
        assert!(!g.on_move((40.0, 16.0), false, false));
        assert!(!g.on_move((41.5, 17.5), true, false));
        g.on_up((41.5, 17.5));
        assert!(!g.started);
    }

    #[test]
    fn drag_past_threshold_starts_once_and_resets_after_release() {
        let mut g = DragGesture::default();
        g.on_enter((20.0, 20.0), false, false);
        assert!(!g.on_move((22.0, 20.0), true, false));
        assert!(g.on_move((25.0, 20.0), true, false));
        assert!(!g.on_move((40.0, 20.0), true, false));
        g.on_up((40.0, 20.0));
        // Next drag starts cleanly from the new resting position.
        assert!(g.on_move((45.0, 20.0), true, false));
    }

    #[test]
    fn fast_exit_flick_past_threshold_starts_drag_on_leave() {
        let mut g = DragGesture::default();
        g.on_enter((50.0, 28.0), false, false);
        assert!(g.on_leave((50.0, 38.0), true, false));
        assert_eq!(g, DragGesture::default());
    }

    #[test]
    fn entering_with_button_already_pressed_never_hijacks_drag() {
        let mut g = DragGesture::default();
        g.on_enter((10.0, 10.0), true, false);
        assert!(!g.on_move((30.0, 10.0), true, false));
        assert!(!g.on_leave((60.0, 10.0), true, false));
    }

    #[test]
    fn disabled_source_never_starts_drag() {
        let mut g = DragGesture::default();
        g.on_enter((10.0, 10.0), false, true);
        g.on_press_down((10.0, 10.0), 1, true);
        assert!(!g.on_move((30.0, 10.0), true, true));
        assert!(!g.on_leave((60.0, 10.0), true, true));
    }

    #[test]
    fn press_down_captures_fresh_origin_instead_of_stale_hover() {
        let mut g = DragGesture::default();
        // Hover at (10, 10), then pointer jumps and presses down at (100, 100).
        g.on_enter((10.0, 10.0), false, false);
        g.on_press_down((100.0, 100.0), 1, false);
        // Tiny 1pt jitter from press point must NOT falsely exceed threshold against stale (10, 10).
        assert!(!g.on_move((101.0, 101.0), true, false));
        // Dragging past threshold from (100, 100) starts cleanly.
        assert!(g.on_move((106.0, 100.0), true, false));
    }
}
