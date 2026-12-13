//! The settings window: a title bar, then sections separated by rules. The trigger is a
//! shortcut-recorder field with a Record button, Speed is a fader, the options are switches, and
//! the last line says whether Explorer is patched.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::*;
use swipe_engine::settings::{SPEED_MAX, SPEED_MIN, Trigger, clamp_speed};
use swipe_engine::{APP_NAME, Status};

use crate::Model;
use crate::theme::*;
use crate::updates::{Install, State as UpdateState};

pub const WINDOW_W: f32 = 420.0;
pub const WINDOW_H: f32 = 462.0;
const PAD: f32 = 20.0;
const FADER_W: f32 = WINDOW_W - 2.0 * PAD;
const CAP_W: f32 = 14.0;
const TICKS: usize = 21;
const TITLE_H: f32 = 40.0;

pub struct SettingsView {
    model: Entity<Model>,
    fader: Rc<Cell<Bounds<Pixels>>>,
    dragging: bool,
}

impl SettingsView {
    pub fn new(model: Entity<Model>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        set_border_color(window);
        cx.observe(&model, |_, _, cx| cx.notify()).detach();
        let updates = model.read(cx).updates.clone();
        cx.observe(&updates, |_, _, cx| cx.notify()).detach();
        // A pending Record would catch the next press anywhere, so it ends when the window loses
        // focus.
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.model.update(cx, |m, cx| m.cancel_bind(cx));
            }
        })
        .detach();
        SettingsView {
            model,
            fader: Rc::new(Cell::new(Bounds::default())),
            dragging: false,
        }
    }

    fn speed_at(&self, x: Pixels) -> f64 {
        let b = self.fader.get();
        let left = f32::from(b.origin.x) + CAP_W / 2.0;
        let width = (f32::from(b.size.width) - CAP_W).max(1.0);
        let frac = ((f32::from(x) - left) / width).clamp(0.0, 1.0) as f64;
        clamp_speed(SPEED_MIN + frac * (SPEED_MAX - SPEED_MIN))
    }

    fn drag_to(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let speed = self.speed_at(x);
        self.model.update(cx, |m, cx| m.set_speed(speed, false, cx));
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        if self.dragging {
            self.dragging = false;
            let speed = self.model.read(cx).settings.speed;
            self.model.update(cx, |m, cx| m.set_speed(speed, true, cx));
            cx.notify();
        }
    }

    fn fader(&self, speed: f64, cx: &mut Context<Self>) -> impl IntoElement {
        let frac = ((speed - SPEED_MIN) / (SPEED_MAX - SPEED_MIN)) as f32;
        let cap_left = frac * (FADER_W - CAP_W);
        let bounds = self.fader.clone();
        let travel = FADER_W - CAP_W;
        div()
            .id("fader")
            .relative()
            .w(px(FADER_W))
            .h(px(34.))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    this.dragging = true;
                    this.drag_to(e.position.x, cx);
                }),
            )
            .child(
                canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            )
            .child(
                div()
                    .absolute()
                    .top(px(16.))
                    .left_0()
                    .w(px(FADER_W))
                    .h(px(2.))
                    .bg(rgb(TRACK)),
            )
            .child(
                div()
                    .absolute()
                    .top(px(16.))
                    .left_0()
                    .w(px(cap_left + CAP_W / 2.0))
                    .h(px(2.))
                    .bg(rgb(TEXT)),
            )
            .children((0..TICKS).map(move |i| {
                let major = i % 5 == 0;
                div()
                    .absolute()
                    .top(px(24.))
                    .left(px(CAP_W / 2.0 + travel * i as f32 / (TICKS - 1) as f32))
                    .w(px(1.))
                    .h(px(if major { 9. } else { 5. }))
                    .bg(rgb(if major { TICK_MAJOR } else { TICK }))
            }))
            .child(
                div()
                    .absolute()
                    .top(px(3.))
                    .left(px(cap_left))
                    .w(px(CAP_W))
                    .h(px(28.))
                    .rounded(px(3.))
                    .bg(rgb(SIGNAL))
                    .child(
                        div()
                            .absolute()
                            .top(px(13.))
                            .left(px(3.))
                            .w(px(CAP_W - 6.))
                            .h(px(2.))
                            .bg(rgba(0x00000059)),
                    ),
            )
    }
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = self.model.read(cx);
        let settings = model.settings.clone();
        let binding = model.binding;
        let autostart = model.autostart;
        let status = model.status.clone();

        let record = div()
            .id("record")
            .h(px(30.))
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(7.))
            .rounded(px(4.))
            .bg(rgb(BUTTON))
            .text_size(px(12.))
            .text_color(rgb(BUTTON_TEXT))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(BUTTON_HOVER)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.model.update(cx, |m, cx| {
                    if m.binding {
                        m.cancel_bind(cx)
                    } else {
                        m.bind(cx)
                    }
                })
            }))
            .when(!binding, |d| d.child(dot()).child("Record"))
            .when(binding, |d| d.child("Cancel"));
        let recorder = div()
            .h(px(42.))
            .pl(px(12.))
            .pr(px(6.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(6.))
            .bg(rgb(FIELD))
            .border_1()
            .border_color(rgb(if binding { SIGNAL } else { FIELD_STROKE }))
            .when(binding, |d| {
                d.child(dot().with_animation(
                    "recording",
                    Animation::new(Duration::from_millis(1100))
                        .repeat()
                        .with_easing(pulsating_between(0.3, 1.0)),
                    |d, t| d.opacity(t),
                ))
                .child(
                    div()
                        .flex_1()
                        .text_color(rgb(SIGNAL_TEXT))
                        .child("Press any mouse button or key"),
                )
            })
            .when(!binding, |d| {
                d.child(trigger_glyph(&settings.trigger)).child(
                    div()
                        .flex_1()
                        .font_weight(FontWeight::MEDIUM)
                        .child(swipe_engine::trigger_name(&settings.trigger)),
                )
            })
            .child(record);

        let task_view = switch(
            "task-view",
            settings.click_task_view,
            cx.listener(|this, _, _, cx| {
                this.model.update(cx, |m, cx| m.toggle_click_task_view(cx))
            }),
        );
        let start = switch(
            "autostart",
            autostart,
            cx.listener(|this, _, _, cx| this.model.update(cx, |m, cx| m.toggle_autostart(cx))),
        );

        div()
            .id("root")
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BG))
            .font_family(SANS)
            .text_size(px(14.))
            .text_color(rgb(TEXT))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if this.dragging {
                    if e.pressed_button == Some(MouseButton::Left) {
                        this.drag_to(e.position.x, cx);
                    } else {
                        this.end_drag(cx);
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| this.end_drag(cx)),
            )
            .child(title_bar())
            .child(
                section()
                    .pt(px(6.))
                    .child(label("Hold to swipe"))
                    .child(recorder),
            )
            .child(rule())
            .child(
                section()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .mb(px(10.))
                            .child(label("Speed").mb_0())
                            .child(
                                div()
                                    .font_family(MONO)
                                    .text_size(px(20.))
                                    .child(format!("{:.2}", settings.speed)),
                            ),
                    )
                    .child(self.fader(settings.speed, cx))
                    .child(
                        div()
                            .mt(px(4.))
                            .flex()
                            .justify_between()
                            .text_size(px(11.))
                            .text_color(rgb(MUTED))
                            .child("Slow")
                            .child("Fast"),
                    ),
            )
            .child(rule())
            .child(
                section()
                    .py(px(8.))
                    .child(option(
                        "Click shows all desktops",
                        "Opens Task View. Off, the click goes to the app",
                        task_view,
                    ))
                    .child(div().h(px(1.)).bg(rgb(RULE_SOFT)))
                    .child(option("Start with Windows", "Waits in the notification area", start)),
            )
            .child(rule())
            .child(
                section()
                    .py(px(14.))
                    .flex_row()
                    .items_start()
                    .justify_between()
                    .gap(px(12.))
                    .child(div().flex_1().min_w(px(0.)).child(status_line(status.as_ref())))
                    .child(self.update_control(cx)),
            )
    }
}

impl SettingsView {
    /// The footer's right side: the version, which looks for an update when clicked; progress
    /// while one is looked for or downloads; and an orange Restart to update once one is ready.
    fn update_control(&self, cx: &mut Context<Self>) -> AnyElement {
        let updates = self.model.read(cx).updates.clone();
        let (state, version, can_check) = {
            let u = updates.read(cx);
            (u.state.clone(), u.version.clone(), u.can_check())
        };
        let label = crate::update_label(&state, &version);
        if matches!(state, UpdateState::Ready(_)) {
            return div()
                .id("update")
                .h(px(24.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(7.))
                .flex_none()
                .rounded(px(4.))
                .border_1()
                .border_color(rgb(SIGNAL))
                .text_size(px(12.))
                .text_color(rgb(SIGNAL_TEXT))
                .cursor_pointer()
                .hover(|s| s.bg(rgba(0xFF5A1F1F)))
                .on_click(move |_, _, cx| {
                    updates.update(cx, |u, cx| u.install(Install::Restart, cx));
                })
                .child(dot())
                .child(label)
                .into_any_element();
        }
        div()
            .id("version")
            .flex_none()
            .text_size(px(12.))
            .text_color(rgb(MUTED))
            .when(can_check, |d| {
                d.cursor_pointer()
                    .hover(|s| s.text_color(rgb(TEXT)))
                    .on_click(move |_, _, cx| updates.update(cx, |u, cx| u.check(cx)))
            })
            .child(label)
            .into_any_element()
    }
}

/// Windows draws a 1px border around the window, in the accent color when "Show accent color on
/// title bars and window borders" is on; a graphite border keeps the panel's edge quiet.
fn set_border_color(window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{COLORREF, HWND};
    use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DwmSetWindowAttribute};
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    if let RawWindowHandle::Win32(h) = handle.as_raw() {
        // COLORREF is 0x00BBGGRR: this is FIELD_STROKE, #2D2F33.
        let color = COLORREF(0x0033_2F2D);
        unsafe {
            let _ = DwmSetWindowAttribute(
                HWND(h.hwnd.get() as *mut _),
                DWMWA_BORDER_COLOR,
                &color as *const _ as *const _,
                size_of::<COLORREF>() as u32,
            );
        }
    }
}

fn section() -> Div {
    div().px(px(PAD)).py(px(18.)).flex().flex_col()
}

fn rule() -> Div {
    div().h(px(1.)).flex_none().bg(rgb(RULE))
}

fn label(text: &str) -> Div {
    div()
        .mb(px(10.))
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(MUTED))
        .child(text.to_uppercase())
}

fn dot() -> Div {
    div().size(px(7.)).flex_none().rounded_full().bg(rgb(SIGNAL))
}

/// A small mouse outline for a mouse button, or a key outline for a key.
fn trigger_glyph(trigger: &Trigger) -> impl IntoElement {
    let stroke = rgb(MUTED);
    match trigger {
        Trigger::Mouse { .. } | Trigger::Logitech { .. } => div()
            .relative()
            .w(px(11.))
            .h(px(15.))
            .flex_none()
            .rounded(px(5.5))
            .border_1()
            .border_color(stroke)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(4.))
                    .w(px(1.))
                    .h(px(5.))
                    .bg(stroke),
            ),
        Trigger::Key { .. } => div()
            .w(px(15.))
            .h(px(13.))
            .flex_none()
            .rounded(px(3.))
            .border_1()
            .border_color(stroke),
    }
}

fn option(title: &str, description: &str, control: impl IntoElement) -> impl IntoElement {
    div()
        .py(px(10.))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .child(
            div()
                .flex()
                .flex_col()
                .child(div().font_weight(FontWeight::MEDIUM).child(title.to_string()))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(MUTED))
                        .child(description.to_string()),
                ),
        )
        .child(control)
}

fn switch(
    id: &'static str,
    on: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    // A 36x20 track with a 1px border; the 10px knob sits 4px inside it.
    let knob_left = if on { 34. - 4. - 10. } else { 4. };
    div()
        .id(id)
        .relative()
        .w(px(36.))
        .h(px(20.))
        .flex_none()
        .rounded(px(4.))
        .border_1()
        .cursor_pointer()
        .when(on, |d| d.bg(rgb(TEXT)).border_color(rgb(TEXT)))
        .when(!on, |d| {
            d.border_color(rgb(SWITCH_STROKE))
                .hover(|s| s.border_color(rgb(SWITCH_STROKE_HOVER)))
        })
        .on_click(on_click)
        .child(
            div()
                .absolute()
                .top(px(4.))
                .left(px(knob_left))
                .size(px(10.))
                .rounded(px(2.))
                .bg(rgb(if on { SIGNAL } else { SWITCH_KNOB })),
        )
}

fn status_line(status: Option<&Status>) -> impl IntoElement {
    let (color, text, detail) = match status {
        None => (MUTED, "Patching Explorer…".to_string(), None),
        Some(Status::Working(step)) => (MUTED, "Patching Explorer…".to_string(), Some(step.clone())),
        Some(Status::Failed(e)) => (
            CRITICAL,
            "Explorer not patched".to_string(),
            Some(format!("{e}. Swipes use Windows' own size and speed.")),
        ),
        Some(Status::Patched(f)) => {
            let mut missing = Vec::new();
            if !f.full_size.is_on() {
                missing.push("full-size desktops");
            }
            if !f.no_speed_cap.is_on() {
                missing.push("no speed limit");
            }
            if !(f.wallpapers.is_on() && f.click_to_do.is_on()) {
                missing.push("quick start");
            }
            if !f.gain.is_on() {
                missing.push("Speed above 1");
            }
            if missing.is_empty() {
                (OK, "Explorer patched".to_string(), None)
            } else {
                (
                    CAUTION,
                    "Explorer partly patched".to_string(),
                    Some(format!("Not on this Windows build: {}.", missing.join(", "))),
                )
            }
        }
    };
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .text_size(px(12.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_color(rgb(STATUS_TEXT))
                .child(div().size(px(8.)).rounded(px(1.)).bg(rgb(color)))
                .child(text),
        )
        .when_some(detail, |d, detail| {
            d.child(div().pl(px(16.)).text_color(rgb(MUTED)).child(detail))
        })
}

fn title_bar() -> impl IntoElement {
    div()
        .h(px(TITLE_H))
        .flex_none()
        .flex()
        .items_center()
        .child(
            div()
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .pl(px(PAD))
                .text_size(px(12.))
                .text_color(rgb(TITLE))
                .window_control_area(WindowControlArea::Drag)
                .child(APP_NAME),
        )
        .child(
            div()
                .id("close")
                .w(px(44.))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .font_family(ICONS)
                .text_size(px(10.))
                .text_color(rgb(TITLE))
                .window_control_area(WindowControlArea::Close)
                .hover(|s| s.bg(rgb(0xC42B1C)).text_color(rgb(0xFFFFFF)))
                .child("\u{E8BB}"),
        )
}
