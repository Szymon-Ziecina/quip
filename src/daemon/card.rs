//! The main widget. It draws the background, prompt, cursor and suggestion list, and runs all animations.
//!
//! The layer surface keeps a constant size, because resizing it while animating causes stutter. Only the card inside
//! it changes.
use crate::animation::{self, AnimatedValue};
use crate::commands::Row;
use crate::config;
use crate::mode::Mode;
use crate::theme::Theme;
use crate::transcript::Transcript;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{gdk, glib, graphene, gsk, pango};
use std::cell::{Cell, OnceCell, RefCell};

fn width() -> i32 {
    config::get().width
}
pub const BAR_HEIGHT: i32 = 52;
/// Distance to the right and bottom screen edges.
fn margin() -> i32 {
    config::get().margin
}
fn font_size() -> f64 {
    config::get().font_size as f64
}
/// Font size of hints and footers.
fn small_size() -> f64 {
    font_size() - 2.0
}
/// Space around the card for animations that overshoot.
const OVERSHOOT_PADDING: i32 = 14;
const RADIUS: f32 = 26.0;
const SLIDE_DISTANCE: f64 = 24.0;
const SCALE_REDUCTION: f64 = 0.04;
/// Left edges of the prompt and the text.
const PROMPT_X: i32 = 20;
const TEXT_X: i32 = 40;
/// Suggestion list layout.
const ROW_HEIGHT: f64 = 34.0;
const MAX_VISIBLE_ROWS: usize = 8;
const LIST_TOP: f64 = 10.0;
const FONT: &str = "JetBrainsMono Nerd Font";
/// Draws the names of icons as icons. Comes with Caelestia, but is missing on many other systems.
const ICON_FONT: &str = "Material Symbols Rounded";
/// Used to measure the maximum input height of six lines. Longer input scrolls.
const MAX_INPUT_LINES: &str = "0\n0\n0\n0\n0\n0";
/// Overall timing of the staggered row entrance.
const ROW_ENTRANCE: animation::Curve = animation::LIST;
const BLINK_INTERVAL_MS: u64 = 560;
/// The cursor stops blinking after this many changes, to avoid drawing while idle.
const MAX_BLINKS: u32 = 16;

mod imp {
    use super::*;

    pub struct Card {
        pub scroll: gtk4::ScrolledWindow,
        pub text: gtk4::TextView,
        pub transcript: Transcript,
        pub transcript_view: gtk4::ScrolledWindow,
        /// Height of the area above the input.
        content_height: Cell<AnimatedValue>,
        /// The last non-zero height, used while collapsing.
        expanded_height: Cell<f64>,
        scroll_position: Cell<AnimatedValue>,
        /// Whether to keep the newest line visible. Disabled when the user scrolls up.
        pub follow_output: Cell<bool>,
        pub collapsed: Cell<bool>,
        flash_opacity: Cell<AnimatedValue>,
        /// Suggestions. Row 0 is the best match, displayed directly above the input.
        pub rows: RefCell<Vec<Row>>,
        pub list_open: Cell<bool>,
        pub selected: Cell<usize>,
        /// 0 shows the transcript, 1 the list.
        list_transition: Cell<AnimatedValue>,
        highlight_row: Cell<AnimatedValue>,
        list_scroll: Cell<AnimatedValue>,
        /// Progress of the staggered row entrance.
        row_entrance: Cell<AnimatedValue>,
        completion: RefCell<String>,
        /// Replaces the placeholder of the mode.
        hint: Cell<Option<&'static str>>,
        notice: RefCell<Option<String>>,
        notice_timer: RefCell<Option<glib::SourceId>>,
        pub pinned: Cell<bool>,
        wheel_remainder: Cell<f64>,
        pub on_input_changed: OnceCell<Box<dyn Fn()>>,
        pub on_row_activated: OnceCell<Box<dyn Fn()>>,
        pub mode: Cell<Mode>,
        previous_mode: Cell<Mode>,
        prompt_transition: Cell<AnimatedValue>,
        /// 0 is hidden, 1 is in place. Separate from the opacity because the position overshoots.
        position: Cell<AnimatedValue>,
        opacity: Cell<AnimatedValue>,
        bar_height: Cell<AnimatedValue>,
        cursor_x: Cell<AnimatedValue>,
        cursor_y: Cell<AnimatedValue>,
        cursor_opacity: Cell<AnimatedValue>,
        blink_timer: RefCell<Option<glib::SourceId>>,
        blinks_left: Cell<u32>,
        hint_opacity: Cell<AnimatedValue>,
        previous_theme: Cell<Theme>,
        theme: Cell<Theme>,
        theme_transition: Cell<AnimatedValue>,
        tick_active: Cell<bool>,
        /// Delays the entrance animation until the first frame of a newly mapped surface.
        entrance_pending: Cell<bool>,
        pub shown: Cell<bool>,
        pub on_hidden: OnceCell<Box<dyn Fn()>>,
    }

    impl Default for Card {
        fn default() -> Self {
            Self {
                scroll: gtk4::ScrolledWindow::new(),
                text: gtk4::TextView::new(),
                transcript: Transcript::new(),
                transcript_view: gtk4::ScrolledWindow::new(),
                content_height: Cell::new(AnimatedValue::new(0.0)),
                expanded_height: Cell::new(0.0),
                scroll_position: Cell::new(AnimatedValue::new(0.0)),
                follow_output: Cell::new(true),
                collapsed: Cell::new(false),
                flash_opacity: Cell::new(AnimatedValue::new(0.0)),
                rows: RefCell::default(),
                list_open: Cell::new(false),
                selected: Cell::new(0),
                list_transition: Cell::new(AnimatedValue::new(0.0)),
                highlight_row: Cell::new(AnimatedValue::new(0.0)),
                list_scroll: Cell::new(AnimatedValue::new(0.0)),
                row_entrance: Cell::new(AnimatedValue::new(1.0)),
                completion: RefCell::default(),
                hint: Cell::default(),
                notice: RefCell::default(),
                notice_timer: RefCell::default(),
                pinned: Cell::new(false),
                wheel_remainder: Cell::new(0.0),
                on_input_changed: OnceCell::new(),
                on_row_activated: OnceCell::new(),
                mode: Cell::default(),
                previous_mode: Cell::default(),
                prompt_transition: Cell::new(AnimatedValue::new(1.0)),
                position: Cell::new(AnimatedValue::new(0.0)),
                opacity: Cell::new(AnimatedValue::new(0.0)),
                bar_height: Cell::new(AnimatedValue::new(BAR_HEIGHT as f64)),
                cursor_x: Cell::new(AnimatedValue::new(0.0)),
                cursor_y: Cell::new(AnimatedValue::new(0.0)),
                cursor_opacity: Cell::new(AnimatedValue::new(1.0)),
                blink_timer: RefCell::default(),
                blinks_left: Cell::new(0),
                hint_opacity: Cell::new(AnimatedValue::new(1.0)),
                previous_theme: Cell::default(),
                theme: Cell::default(),
                theme_transition: Cell::new(AnimatedValue::new(1.0)),
                tick_active: Cell::new(false),
                entrance_pending: Cell::new(false),
                shown: Cell::new(false),
                on_hidden: OnceCell::new(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Card {
        const NAME: &'static str = "QuipCard";
        type Type = super::Card;
        type ParentType = gtk4::Widget;
    }

    impl ObjectImpl for Card {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            self.text.set_wrap_mode(gtk4::WrapMode::WordChar);
            self.text.set_accepts_tab(false);
            self.scroll.set_child(Some(&self.text));
            self.scroll.set_propagate_natural_height(true);
            self.scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::External);
            self.scroll.set_max_content_height(self.layout(MAX_INPUT_LINES).pixel_size().1);
            self.transcript_view.set_child(Some(&self.transcript.root));
            self.transcript_view.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::External);
            self.transcript_view.set_parent(&*obj);
            self.scroll.set_parent(&*obj);

            let wheel = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::VERTICAL);
            wheel.set_propagation_phase(gtk4::PropagationPhase::Capture);
            wheel.connect_scroll(glib::clone!(
                #[weak]
                obj,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, _, dy| {
                    let me = obj.imp();
                    let adj = me.transcript_view.vadjustment();
                    me.scroll_position.set(AnimatedValue::new(adj.value()));
                    me.follow_output.set(dy > 0.0 && adj.value() + adj.page_size() >= adj.upper() - 40.0);
                    glib::Propagation::Proceed
                }
            ));
            self.transcript_view.add_controller(wheel);
            self.connect_list_events();
            self.transcript_view.vadjustment().connect_value_changed(glib::clone!(
                #[weak]
                obj,
                move |_| obj.queue_draw()
            ));

            let buffer = self.text.buffer();
            // A typed prefix switches the mode instead of becoming part of the text.
            buffer.connect_insert_text(glib::clone!(
                #[weak]
                obj,
                move |buffer, at, text| {
                    let me = obj.imp();
                    if at.offset() == 0
                        && me.mode.get() == Mode::Ask
                        && let Some(first) = text.chars().next()
                        && let Some(mode) = Mode::from_prefix(first)
                    {
                        buffer.stop_signal_emission_by_name("insert-text");
                        me.set_mode(mode);
                        if text.len() > 1 {
                            buffer.insert(at, &text[1..]);
                        }
                    }
                }
            ));
            buffer.connect_changed(glib::clone!(
                #[weak]
                obj,
                move |b| obj.imp().on_text_changed(b)
            ));
            buffer.connect_cursor_position_notify(glib::clone!(
                #[weak]
                obj,
                move |_| obj.imp().reset_cursor_blink()
            ));
        }

        fn dispose(&self) {
            self.transcript_view.unparent();
            self.scroll.unparent();
        }
    }

    impl WidgetImpl for Card {
        fn measure(&self, o: gtk4::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let size = match o {
                gtk4::Orientation::Horizontal => width() + margin() + OVERSHOOT_PADDING,
                _ => self.max_height() + margin() + OVERSHOOT_PADDING * 2,
            };
            (size, size, -1, -1)
        }

        fn size_allocate(&self, w: i32, h: i32, _: i32) {
            let now = self.now();
            let (_, tall, _, _) = self.scroll.measure(gtk4::Orientation::Vertical, width() - TEXT_X - PROMPT_X);
            let line = self.line_height();
            let pad = (BAR_HEIGHT - line) as f64 / 2.0;
            let wanted = (tall.max(line) as f64 + pad * 2.0).max(BAR_HEIGHT as f64);
            let talk = if self.collapsed.get() || self.transcript.is_empty() {
                0.0
            } else {
                let (_, full, _, _) = self.transcript.root.measure(gtk4::Orientation::Vertical, width());
                (full as f64).min(self.max_height() as f64 - wanted)
            };
            let content = if self.list_open.get() {
                LIST_TOP + ROW_HEIGHT * self.rows.borrow().len().min(MAX_VISIBLE_ROWS) as f64
            } else {
                talk
            };
            if wanted != self.bar_height.get().target() || content != self.content_height.get().target() {
                self.animate(&self.bar_height, wanted, animation::DEFAULT_SPATIAL);
                self.animate(&self.content_height, content, animation::DEFAULT_SPATIAL);
                self.update_input_region(w, h, wanted + content);
            }
            if talk > 0.0 {
                self.expanded_height.set(talk);
            }
            let visible = !self.transcript.is_empty() && (talk > 0.0 || self.content_height.get().is_animating());
            self.transcript_view.set_child_visible(visible);
            if visible {
                // Allocated at the final height and aligned to the top, so that text doesn't move while the card grows.
                let top = (h - margin()) as f64
                    - self.bar_height.get().value_at(now)
                    - self.content_height.get().value_at(now);
                let at = graphene::Point::new((w - margin() - width()) as f32, top as f32);
                self.transcript_view.allocate(
                    width(),
                    self.expanded_height.get() as i32,
                    -1,
                    Some(gsk::Transform::new().translate(&at)),
                );
                let adj = self.transcript_view.vadjustment();
                let end = (adj.upper() - adj.page_size()).max(0.0);
                if self.follow_output.get() && self.scroll_position.get().target() != end {
                    self.animate_from(&self.scroll_position, adj.value(), end, animation::DEFAULT_EFFECTS);
                }
            }
            let top = (h - margin()) as f64 - self.bar_height.get().value_at(now) + pad;
            let at = graphene::Point::new((w - margin() - width() + TEXT_X) as f32, top as f32);
            self.scroll.allocate(
                width() - TEXT_X - PROMPT_X,
                tall.max(line),
                -1,
                Some(gsk::Transform::new().translate(&at)),
            );
            // GTK scrolls to the cursor before the bar has grown. Undo that when everything fits.
            if tall < self.scroll.max_content_height() {
                self.scroll.vadjustment().set_value(0.0);
            }
        }

        fn snapshot(&self, snap: &gtk4::Snapshot) {
            let now = self.now();
            let alpha = self.opacity.get().value_at(now).clamp(0.0, 1.0);
            if alpha <= 0.0 {
                return;
            }
            let obj = self.obj();
            let theme = self.current_theme(now);
            let place = self.position.get().value_at(now);
            let (w, h) = (obj.width() as f32, obj.height() as f32);
            let bar = self.bar_height.get().value_at(now) as f32;
            let (left, bottom) = (w - (margin() + width()) as f32, h - margin() as f32);
            let tall = bar + (self.content_height.get().value_at(now) as f32).max(0.0);
            let rect = graphene::Rect::new(left, bottom - tall, width() as f32, tall);

            snap.save();
            snap.push_opacity(alpha);
            // Translate and scale around the centre of the bottom edge.
            let scale = (1.0 - SCALE_REDUCTION * (1.0 - place)) as f32;
            let middle = left + width() as f32 / 2.0;
            snap.translate(&graphene::Point::new(middle, bottom + (SLIDE_DISTANCE * (1.0 - place)) as f32));
            snap.scale(scale, scale);
            snap.translate(&graphene::Point::new(-middle, -bottom));

            snap.push_rounded_clip(&gsk::RoundedRect::from_rect(rect, RADIUS));
            snap.append_color(&theme.card, &rect);
            if tall > bar {
                let area = graphene::Rect::new(left, bottom - tall, width() as f32, tall - bar);
                let mix = self.list_transition.get().value_at(now).clamp(0.0, 1.0);
                if mix < 1.0 && self.transcript_view.is_child_visible() {
                    snap.push_opacity(1.0 - mix);
                    self.draw_content(snap, &theme, area);
                    snap.pop();
                }
                if mix > 0.0 {
                    snap.push_clip(&area);
                    snap.push_opacity(mix);
                    self.draw_list(snap, &theme, left, bottom - bar, now);
                    snap.pop();
                    snap.pop();
                }
            }
            let line = self.line_height() as f32;
            let first = bottom - bar + (BAR_HEIGHT as f32 - line) / 2.0;
            self.draw_prompt(snap, &theme, left + PROMPT_X as f32, first, now);
            self.draw_input(snap, &theme, left + TEXT_X as f32, first, now);
            if self.pinned.get() {
                let icons = has_icon_font(&self.obj().pango_context());
                let icon = self.layout(if icons { "keep" } else { "●" });
                if icons {
                    let mut font = pango::FontDescription::from_string(ICON_FONT);
                    font.set_absolute_size(17.0 * pango::SCALE as f64);
                    icon.set_font_description(Some(&font));
                }
                let (w, h) = icon.pixel_size();
                snap.save();
                let (x, y) = (left + (width() - 14 - w) as f32, bottom - (BAR_HEIGHT + h) as f32 / 2.0);
                snap.translate(&graphene::Point::new(x, y));
                snap.append_layout(&icon, &theme.accent);
                snap.restore();
            }
            let flash = self.flash_opacity.get().value_at(now) as f32;
            if flash > 0.0 {
                snap.append_color(&theme.accent.with_alpha(flash), &rect);
            }
            snap.pop();

            snap.pop();
            snap.restore();
        }
    }

    impl Card {
        fn draw_content(&self, snap: &gtk4::Snapshot, theme: &Theme, area: graphene::Rect) {
            snap.push_clip(&area);
            self.obj().snapshot_child(&self.transcript_view, snap);
            // Fade out text that continues beyond an edge.
            let adj = self.transcript_view.vadjustment();
            let above = adj.value();
            let below = adj.upper() - adj.page_size() - adj.value();
            for (hidden, y, inwards) in [(above, area.y(), 1.0f32), (below, area.y() + area.height(), -1.0)] {
                let strength = (hidden / 24.0).clamp(0.0, 1.0) as f32;
                if strength > 0.0 {
                    let edge = graphene::Point::new(area.x(), y);
                    let inner = graphene::Point::new(area.x(), y + 22.0 * inwards);
                    let band = graphene::Rect::new(area.x(), y.min(inner.y()), area.width(), 22.0);
                    let stops = [
                        gsk::ColorStop::new(0.0, theme.card.with_alpha(strength)),
                        gsk::ColorStop::new(1.0, theme.card.with_alpha(0.0)),
                    ];
                    snap.append_linear_gradient(&band, &edge, &inner, &stops);
                }
            }
            snap.pop();
        }

        /// Draws the rows upwards from `bottom`.
        fn draw_list(&self, snap: &gtk4::Snapshot, theme: &Theme, left: f32, bottom: f32, now: i64) {
            let rows = self.rows.borrow();
            let scroll = self.list_scroll.get().value_at(now);
            let row = ROW_HEIGHT as f32;
            let top = |i: f64| bottom - ((i + 1.0 - scroll) * ROW_HEIGHT) as f32;
            let box_ = graphene::Rect::new(
                left + 8.0,
                top(self.highlight_row.get().value_at(now)),
                width() as f32 - 16.0,
                row,
            );
            snap.push_rounded_clip(&gsk::RoundedRect::from_rect(box_, row / 2.0));
            snap.append_color(&theme.selected, &box_);
            snap.pop();
            // Each row takes 150 ms and starts 20 ms after the previous one.
            let clock = self.row_entrance.get().value_at(now) * ROW_ENTRANCE.length();
            let text = |t: &str, small: bool, color: gdk::RGBA, x: f32, y: f32, room: f32| -> f32 {
                let layout = self.layout(t);
                if small {
                    let mut font = layout.font_description().unwrap_or_default();
                    font.set_absolute_size(small_size() * pango::SCALE as f64);
                    layout.set_font_description(Some(&font));
                }
                let (w, h) = layout.pixel_size();
                if w as f32 > room {
                    layout.set_width((room.max(0.0) * pango::SCALE as f32) as i32);
                    layout.set_ellipsize(pango::EllipsizeMode::End);
                    layout.set_height(-1);
                }
                snap.save();
                snap.translate(&graphene::Point::new(x, y + (row - h as f32) / 2.0));
                snap.append_layout(&layout, &color);
                snap.restore();
                (w as f32).min(room)
            };
            for (i, r) in rows.iter().enumerate() {
                let place = i as f64 - scroll;
                if !(-1.0..=MAX_VISIBLE_ROWS as f64).contains(&place) {
                    continue;
                }
                let come = ((clock - place.max(0.0) * 20.0) / 150.0).clamp(0.0, 1.0);
                if come <= 0.0 {
                    continue;
                }
                snap.push_opacity(come);
                let y = top(i as f64) + 6.0 * (1.0 - come as f32);
                let (start, end) = (left + PROMPT_X as f32, left + (width() - PROMPT_X) as f32);
                let accent = if r.is_warning { theme.error } else { theme.accent };
                let help = self.layout(&r.help).pixel_size().0 as f32 * (small_size() / font_size()) as f32;
                let room = end - start - if r.help.is_empty() { 0.0 } else { help + 16.0 };
                let mut x = start;
                x += text(r.mode.symbol(), false, accent, x, y, 20.0) + if r.mode == Mode::Ask { 8.0 } else { 2.0 };
                x +=
                    text(&r.name, false, if r.is_warning { theme.error } else { theme.text }, x, y, room - (x - start));
                if !r.args.is_empty() {
                    text(&r.args, false, theme.muted, x + 8.0, y, room - (x + 8.0 - start));
                }
                text(&r.help, true, if r.is_warning { theme.error } else { theme.muted }, end - help, y, help + 4.0);
                snap.pop();
            }
        }

        fn connect_list_events(&self) {
            let obj = self.obj();
            let over = |obj: &super::Card, x: f64, y: f64| -> Option<usize> {
                let me = obj.imp();
                let from = (obj.height() - margin()) as f64 - me.bar_height.get().target() - y;
                let left = (obj.width() - margin() - width()) as f64;
                if !me.list_open.get()
                    || from < 0.0
                    || from >= ROW_HEIGHT * MAX_VISIBLE_ROWS as f64
                    || x < left
                    || x > left + width() as f64
                {
                    return None;
                }
                let i = (from / ROW_HEIGHT + me.list_scroll.get().target()) as usize;
                (i < me.rows.borrow().len()).then_some(i)
            };
            let last = Cell::new((0.0, 0.0));
            let motion = gtk4::EventControllerMotion::new();
            motion.connect_motion(glib::clone!(
                #[weak]
                obj,
                move |_, x, y| {
                    // Ignore events caused by the list moving under a stationary pointer.
                    if last.replace((x, y)) != (x, y)
                        && let Some(i) = over(&obj, x, y)
                    {
                        obj.imp().select_row(i);
                    }
                }
            ));
            obj.add_controller(motion);
            let click = gtk4::GestureClick::new();
            click.connect_released(glib::clone!(
                #[weak]
                obj,
                move |_, _, x, y| {
                    if let Some(i) = over(&obj, x, y) {
                        obj.imp().select_row(i);
                        if let Some(f) = obj.imp().on_row_activated.get() {
                            f();
                        }
                    }
                }
            ));
            obj.add_controller(click);
            let wheel = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::VERTICAL);
            wheel.connect_scroll(glib::clone!(
                #[weak]
                obj,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |c, _, dy| {
                    let me = obj.imp();
                    if !me.list_open.get() {
                        return glib::Propagation::Proceed;
                    }
                    let lines = if c.unit() == gdk::ScrollUnit::Wheel { dy } else { dy / 30.0 };
                    let sum = me.wheel_remainder.get() - lines;
                    me.wheel_remainder.set(sum.fract());
                    me.move_selection(sum.trunc() as i32);
                    glib::Propagation::Stop
                }
            ));
            obj.add_controller(wheel);
        }

        pub fn move_selection(&self, by: i32) {
            let len = self.rows.borrow().len();
            if len > 0 {
                self.select_row((self.selected.get() as i32 + by).clamp(0, len as i32 - 1) as usize);
            }
        }

        pub fn select_row(&self, i: usize) {
            self.selected.set(i);
            self.animate(&self.highlight_row, i as f64, animation::FAST_EFFECTS);
            let first = self.list_scroll.get().target();
            let to = first.min(i as f64).max(i as f64 - (MAX_VISIBLE_ROWS - 1) as f64);
            self.animate(&self.list_scroll, to, animation::DEFAULT_EFFECTS);
        }

        /// Replaces the suggestions. An empty list closes it.
        pub fn set_rows(&self, rows: Vec<Row>) {
            let on = !rows.is_empty();
            let was = self.list_open.replace(on);
            if on {
                self.rows.replace(rows);
                self.selected.set(0);
                self.list_scroll.set(AnimatedValue::new(0.0));
                if was {
                    self.animate(&self.highlight_row, 0.0, animation::FAST_EFFECTS);
                } else {
                    self.highlight_row.set(AnimatedValue::new(0.0));
                    self.row_entrance.set(AnimatedValue::new(0.0));
                    self.animate(&self.row_entrance, 1.0, ROW_ENTRANCE);
                }
            }
            if on != was {
                self.transcript_view.set_can_target(!on);
                self.animate(&self.list_transition, if on { 1.0 } else { 0.0 }, animation::FAST_EFFECTS);
            }
            self.obj().queue_resize();
        }

        pub fn set_completion(&self, ghost: String) {
            self.completion.replace(ghost);
            self.obj().queue_draw();
        }

        pub fn set_hint(&self, hint: Option<&'static str>) {
            if self.hint.replace(hint) != hint {
                self.obj().queue_draw();
            }
        }

        /// Briefly shows a message in the empty input.
        pub fn show_notice(&self, note: &str) {
            self.notice.replace(Some(note.into()));
            self.hint_opacity.set(AnimatedValue::new(0.0));
            self.animate(&self.hint_opacity, 1.0, animation::DEFAULT_EFFECTS);
            let obj = self.obj();
            let end = glib::clone!(
                #[weak]
                obj,
                move || {
                    let me = obj.imp();
                    me.notice_timer.take();
                    me.notice.take();
                    me.hint_opacity.set(AnimatedValue::new(0.0));
                    me.animate(&me.hint_opacity, 1.0, animation::DEFAULT_EFFECTS);
                }
            );
            let id = glib::timeout_add_local_once(std::time::Duration::from_millis(1800), end);
            if let Some(old) = self.notice_timer.replace(Some(id)) {
                old.remove();
            }
        }

        fn draw_prompt(&self, snap: &gtk4::Snapshot, theme: &Theme, x: f32, y: f32, now: i64) {
            let t = self.prompt_transition.get().value_at(now) as f32;
            let sign = |mode: Mode, alpha: f32, dy: f32| {
                if alpha > 0.0 {
                    snap.save();
                    snap.translate(&graphene::Point::new(x, y + dy));
                    snap.append_layout(&self.layout(mode.symbol()), &theme.accent.with_alpha(alpha));
                    snap.restore();
                }
            };
            sign(self.previous_mode.get(), 1.0 - t, -5.0 * t);
            sign(self.mode.get(), t, 5.0 * (1.0 - t));
        }

        fn draw_input(&self, snap: &gtk4::Snapshot, theme: &Theme, x: f32, y: f32, now: i64) {
            let obj = self.obj();
            let buffer = self.text.buffer();
            let cell = self.cell_width();

            let hint = self.hint_opacity.get().value_at(now) as f32;
            if hint > 0.0 && buffer.char_count() == 0 {
                snap.save();
                snap.translate(&graphene::Point::new(x + cell + 5.0, y));
                let note = self.notice.borrow();
                let (words, strength) =
                    note.as_deref().map_or((self.hint.get().unwrap_or(self.mode.get().hint()), 0.6), |n| (n, 1.0));
                snap.append_layout(&self.layout(words), &theme.muted.with_alpha(hint * strength));
                snap.restore();
            }

            // Cursor position relative to the text view.
            let (spot, _) = self.text.cursor_locations(None);
            let (cx, cy) = self.text.buffer_to_window_coords(gtk4::TextWindowType::Widget, spot.x(), spot.y());
            for (value, to) in [(&self.cursor_x, cx as f64), (&self.cursor_y, cy as f64)] {
                if value.get().target() != to {
                    self.animate(value, to, animation::FAST_EFFECTS);
                }
            }

            // Inline completion after the cursor.
            let ghost = self.completion.borrow();
            let ghost =
                if hint == 0.0 && buffer.cursor_position() == buffer.char_count() { ghost.as_str() } else { "" };
            let draw_ghost = |color: gdk::RGBA| {
                if !ghost.is_empty() {
                    snap.save();
                    snap.translate(&graphene::Point::new(x + cx as f32, y + cy as f32));
                    snap.append_layout(&self.layout(ghost), &color);
                    snap.restore();
                }
            };
            snap.push_clip(&graphene::Rect::new(x, y - 20.0, (width() - TEXT_X - PROMPT_X) as f32, 200.0));
            draw_ghost(theme.muted.with_alpha(0.6));
            snap.pop();

            if buffer.has_selection() {
                obj.snapshot_child(&self.scroll, snap);
                return;
            }
            let block = graphene::Rect::new(
                x + self.cursor_x.get().value_at(now) as f32,
                y + self.cursor_y.get().value_at(now) as f32,
                cell,
                spot.height() as f32,
            );
            let block = gsk::RoundedRect::from_rect(block, 2.0);
            let shine = self.cursor_opacity.get().value_at(now) as f32;
            snap.push_rounded_clip(&block);
            snap.append_color(&theme.accent.with_alpha(shine), block.bounds());
            snap.pop();
            obj.snapshot_child(&self.scroll, snap);
            // Redraw the character under the block cursor in a contrasting colour.
            if shine > 0.0 && buffer.char_count() > 0 {
                let c = theme.on_accent;
                let mut only_alpha = [0.0; 16];
                only_alpha[15] = 1.0;
                snap.push_rounded_clip(&block);
                snap.push_opacity(shine as f64);
                snap.push_color_matrix(
                    &graphene::Matrix::from_float(only_alpha),
                    &graphene::Vec4::new(c.red(), c.green(), c.blue(), 0.0),
                );
                obj.snapshot_child(&self.scroll, snap);
                snap.pop();
                draw_ghost(theme.on_accent);
                snap.pop();
                snap.pop();
            }
        }

        pub fn layout(&self, text: &str) -> pango::Layout {
            let layout = self.text.create_pango_layout(Some(text));
            let mut font = pango::FontDescription::from_string(FONT);
            font.set_absolute_size(font_size() * pango::SCALE as f64);
            layout.set_font_description(Some(&font));
            layout
        }

        pub fn line_height(&self) -> i32 {
            self.layout("0").pixel_size().1
        }

        fn cell_width(&self) -> f32 {
            self.layout("0").size().0 as f32 / pango::SCALE as f32
        }

        pub fn max_height(&self) -> i32 {
            // Based on the shortest monitor, so that the surface fits on all of them.
            let shortest = gdk::Display::default()
                .map(|d| d.monitors())
                .and_then(|m| m.iter::<gdk::Monitor>().flatten().map(|m| m.geometry().height()).min())
                .unwrap_or(1300);
            shortest * config::get().max_height / 100
        }

        /// Limits pointer input to the card, so that clicks beside it reach the windows below.
        fn update_input_region(&self, w: i32, h: i32, height: f64) {
            if let Some(surface) = self.obj().native().and_then(|n| n.surface()) {
                let height = height.ceil() as i32;
                let card =
                    gtk4::cairo::RectangleInt::new(w - margin() - width(), h - margin() - height, width(), height);
                surface.set_input_region(Some(&gtk4::cairo::Region::create_rectangle(&card)));
            }
        }

        pub fn refresh_input_region(&self) {
            let obj = self.obj();
            let height = self.bar_height.get().target() + self.content_height.get().target();
            self.update_input_region(obj.width(), obj.height(), height);
        }

        // --- Text ---

        fn on_text_changed(&self, buffer: &gtk4::TextBuffer) {
            if buffer.char_count() > 0 {
                self.hint_opacity.set(AnimatedValue::new(0.0));
            } else {
                self.animate(&self.hint_opacity, 1.0, animation::DEFAULT_EFFECTS);
            }
            self.reset_cursor_blink();
            self.obj().queue_resize();
            self.notify_input_changed();
        }

        fn notify_input_changed(&self) {
            if let Some(f) = self.on_input_changed.get() {
                f();
            }
        }

        pub fn set_mode(&self, mode: Mode) {
            if mode == self.mode.get() {
                return;
            }
            self.previous_mode.set(self.mode.replace(mode));
            self.prompt_transition.set(AnimatedValue::new(0.0));
            self.animate(&self.prompt_transition, 1.0, animation::FAST_EFFECTS);
            self.hint_opacity.set(AnimatedValue::new(0.0));
            self.animate(&self.hint_opacity, 1.0, animation::DEFAULT_EFFECTS);
            self.reset_cursor_blink();
            self.notify_input_changed();
        }

        // --- Cursor ---

        /// Shows a solid cursor and restarts the blink timer.
        pub fn reset_cursor_blink(&self) {
            self.stop_blinking();
            self.animate(&self.cursor_opacity, 1.0, animation::FAST_EFFECTS);
            self.blinks_left.set(MAX_BLINKS);
            if self.shown.get() && self.animations_enabled() {
                self.schedule_blink();
            }
            self.obj().queue_draw();
        }

        pub fn stop_blinking(&self) {
            if let Some(id) = self.blink_timer.take() {
                id.remove();
            }
        }

        fn schedule_blink(&self) {
            let obj = self.obj();
            let id = glib::timeout_add_local_once(
                std::time::Duration::from_millis(BLINK_INTERVAL_MS),
                glib::clone!(
                    #[weak]
                    obj,
                    move || {
                        let me = obj.imp();
                        me.blink_timer.take();
                        let lit = me.cursor_opacity.get().target() > 0.5;
                        if lit && me.blinks_left.get() == 0 {
                            return;
                        }
                        me.blinks_left.set(me.blinks_left.get().saturating_sub(1));
                        me.animate(&me.cursor_opacity, if lit { 0.12 } else { 1.0 }, animation::DEFAULT_EFFECTS);
                        me.schedule_blink();
                    }
                ),
            );
            self.blink_timer.replace(Some(id));
        }

        // --- Animation ---

        fn animations_enabled(&self) -> bool {
            self.obj().settings().is_gtk_enable_animations()
        }

        fn now(&self) -> i64 {
            self.obj().frame_clock().map_or_else(glib::monotonic_time, |c| c.frame_time())
        }

        fn animate(&self, value: &Cell<AnimatedValue>, to: f64, curve: animation::Curve) {
            let mut a = value.get();
            // Skip animations while the window isn't mapped.
            if self.animations_enabled() && self.obj().is_mapped() {
                // The frame clock doesn't advance while idle, so use the current time.
                a.animate_to(to, curve, glib::monotonic_time().max(self.now()));
            } else {
                a.set(to);
            }
            value.set(a);
            self.tick();
        }

        /// Like `animate`, but starts from `from` if the value isn't already being animated.
        fn animate_from(&self, value: &Cell<AnimatedValue>, from: f64, to: f64, curve: animation::Curve) {
            if !value.get().is_animating() {
                value.set(AnimatedValue::new(from));
            }
            self.animate(value, to, curve);
        }

        fn animated_values(&self) -> [&Cell<AnimatedValue>; 16] {
            [
                &self.prompt_transition,
                &self.position,
                &self.opacity,
                &self.bar_height,
                &self.cursor_x,
                &self.cursor_y,
                &self.cursor_opacity,
                &self.hint_opacity,
                &self.theme_transition,
                &self.content_height,
                &self.scroll_position,
                &self.flash_opacity,
                &self.list_transition,
                &self.highlight_row,
                &self.list_scroll,
                &self.row_entrance,
            ]
        }

        /// Requests frames until all animations have finished.
        fn tick(&self) {
            let obj = self.obj();
            obj.queue_draw();
            // While unmapped, only a pending entrance may start the frame callback.
            if !obj.is_mapped() && !self.entrance_pending.get() {
                return;
            }
            if self.tick_active.replace(true) {
                return;
            }
            obj.add_tick_callback(|obj, clock| {
                let me = obj.imp();
                let now = clock.frame_time();
                if me.entrance_pending.replace(false) {
                    me.start_entrance(now);
                }
                let resizing = me.bar_height.get().is_animating() || me.content_height.get().is_animating();
                if me.scroll_position.get().is_animating() {
                    me.transcript_view.vadjustment().set_value(me.scroll_position.get().value_at(now));
                }
                let mut moving = me.transcript.is_fading();
                me.transcript.fade(now);
                for value in me.animated_values() {
                    let mut a = value.get();
                    moving |= a.finish_if_done(now);
                    value.set(a);
                }
                if resizing {
                    obj.queue_allocate();
                }
                obj.queue_draw();
                if moving {
                    return glib::ControlFlow::Continue;
                }
                me.tick_active.set(false);
                if !me.shown.get()
                    && let Some(gone) = me.on_hidden.get()
                {
                    gone();
                }
                glib::ControlFlow::Break
            });
        }

        /// Updates the layout after a transcript change.
        pub fn content_changed(&self) {
            self.obj().queue_resize();
            self.tick();
        }

        /// Scrolls the transcript by a fraction of its visible height.
        pub fn scroll_pages(&self, pages: f64) {
            let adj = self.transcript_view.vadjustment();
            let end = (adj.upper() - adj.page_size()).max(0.0);
            let base = if self.scroll_position.get().is_animating() {
                self.scroll_position.get().target()
            } else {
                adj.value()
            };
            let to = (base + pages * adj.page_size()).clamp(0.0, end);
            self.follow_output.set(to >= end);
            self.animate_from(&self.scroll_position, adj.value(), to, animation::DEFAULT_SPATIAL);
        }

        pub fn flash(&self) {
            self.flash_opacity.set(AnimatedValue::new(0.28));
            self.animate(&self.flash_opacity, 0.0, animation::THEME);
        }

        fn start_entrance(&self, now: i64) {
            // Start one frame (at 120 Hz) early, so that the first frame is already visible.
            let start = now - 8_333;
            for (value, curve) in
                [(&self.position, animation::FAST_SPATIAL), (&self.opacity, animation::DEFAULT_EFFECTS)]
            {
                let mut a = value.get();
                if self.animations_enabled() {
                    a.animate_to(1.0, curve, start)
                } else {
                    a.set(1.0)
                }
                value.set(a);
            }
        }

        pub fn show(&self, newly_mapped: bool) {
            self.shown.set(true);
            if newly_mapped {
                self.entrance_pending.set(true);
                self.tick();
            } else {
                self.animate(&self.position, 1.0, animation::FAST_SPATIAL);
                self.animate(&self.opacity, 1.0, animation::DEFAULT_EFFECTS);
            }
            self.reset_cursor_blink();
        }

        pub fn hide(&self) {
            self.shown.set(false);
            self.entrance_pending.set(false);
            self.stop_blinking();
            self.animate(&self.position, 0.0, animation::LEAVING);
            self.animate(&self.opacity, 0.0, animation::LEAVING);
        }

        // --- Theme ---

        fn current_theme(&self, now: i64) -> Theme {
            Theme::blend(&self.previous_theme.get(), &self.theme.get(), self.theme_transition.get().value_at(now))
        }

        pub fn set_theme(&self, theme: Theme) {
            if theme == self.theme.get() {
                return;
            }
            self.transcript.set_theme(theme);
            self.previous_theme.set(self.current_theme(glib::monotonic_time()));
            self.theme.set(theme);
            self.theme_transition.set(AnimatedValue::new(0.0));
            if self.shown.get() {
                self.animate(&self.theme_transition, 1.0, animation::THEME);
            } else {
                self.theme_transition.set(AnimatedValue::new(1.0));
            }
        }
    }
}

glib::wrapper! {
    pub struct Card(ObjectSubclass<imp::Card>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl Card {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn connect_hidden(&self, f: impl Fn() + 'static) {
        let _ = self.imp().on_hidden.set(Box::new(f));
    }

    pub fn is_shown(&self) -> bool {
        self.imp().shown.get()
    }

    /// `newly_mapped` delays the animation until the surface has its first frame.
    pub fn show_card(&self, newly_mapped: bool) {
        self.imp().show(newly_mapped);
        self.imp().text.grab_focus();
    }

    pub fn hide_card(&self) {
        self.imp().hide();
    }

    pub fn set_theme(&self, theme: Theme) {
        self.imp().set_theme(theme);
    }

    pub fn refresh_input_region(&self) {
        self.imp().refresh_input_region();
    }

    pub fn clear(&self) {
        self.imp().text.buffer().set_text("");
        self.imp().set_mode(Mode::Ask);
    }

    /// Called when the text or the mode changes.
    pub fn connect_input_changed(&self, f: impl Fn() + 'static) {
        let _ = self.imp().on_input_changed.set(Box::new(f));
    }

    /// Called when a suggestion is clicked.
    pub fn connect_row_activated(&self, f: impl Fn() + 'static) {
        let _ = self.imp().on_row_activated.set(Box::new(f));
    }

    pub fn set_input(&self, mode: Mode, text: &str) {
        let me = self.imp();
        // Set the mode first, otherwise a leading prefix character in `text` would be interpreted.
        if mode != Mode::Ask {
            me.set_mode(mode);
        }
        me.text.buffer().set_text(text);
        me.set_mode(mode);
        me.text.buffer().place_cursor(&me.text.buffer().end_iter());
    }

    pub fn set_rows(&self, rows: Vec<Row>) {
        self.imp().set_rows(rows);
    }

    pub fn selected_row(&self) -> Option<Row> {
        let me = self.imp();
        me.list_open.get().then(|| me.rows.borrow().get(me.selected.get()).cloned()).flatten()
    }

    pub fn move_selection(&self, by: i32) {
        self.imp().move_selection(by);
    }

    pub fn is_list_open(&self) -> bool {
        self.imp().list_open.get()
    }

    pub fn set_completion(&self, ghost: String) {
        self.imp().set_completion(ghost);
    }

    /// Shows a different placeholder in the empty input. `None` restores the one of the mode.
    pub fn set_hint(&self, hint: Option<&'static str>) {
        self.imp().set_hint(hint);
    }

    pub fn show_notice(&self, note: &str) {
        self.imp().show_notice(note);
    }

    pub fn is_pinned(&self) -> bool {
        self.imp().pinned.get()
    }

    pub fn set_pinned(&self, on: bool) {
        self.imp().pinned.set(on);
        self.queue_draw();
    }

    /// Applies changed sizes from the configuration.
    pub fn apply_config(&self) {
        let me = self.imp();
        me.scroll.set_max_content_height(me.layout(MAX_INPUT_LINES).pixel_size().1);
        self.queue_resize();
        self.refresh_input_region();
    }

    pub fn input(&self) -> (Mode, String) {
        let buffer = self.imp().text.buffer();
        (self.imp().mode.get(), buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).into())
    }

    pub fn transcript(&self) -> &Transcript {
        &self.imp().transcript
    }

    pub fn has_content(&self) -> bool {
        !self.imp().collapsed.get() && !self.transcript().is_empty()
    }

    /// Must be called after changing the transcript. A new question also expands the card and scrolls to the end.
    pub fn content_changed(&self, new_question: bool) {
        if new_question {
            self.imp().collapsed.set(false);
            self.imp().follow_output.set(true);
        }
        self.imp().content_changed();
    }

    /// Collapses the card to a single line, keeping the conversation.
    pub fn collapse(&self) {
        self.imp().collapsed.set(true);
        self.imp().content_changed();
    }

    pub fn scroll_pages(&self, pages: f64) {
        self.imp().scroll_pages(pages);
    }

    pub fn flash(&self) {
        self.imp().flash();
    }

    pub fn focus_input(&self) {
        if !self.imp().text.has_focus() {
            self.imp().text.grab_focus();
        }
    }

    pub fn input_has_selection(&self) -> bool {
        self.imp().text.buffer().has_selection()
    }

    pub fn has_mode(&self) -> bool {
        self.imp().mode.get() != Mode::Ask
    }

    /// Leaves the current mode if the cursor is at the start of the input. Returns whether it did.
    pub fn leave_mode(&self) -> bool {
        let me = self.imp();
        let buffer = me.text.buffer();
        if me.mode.get() == Mode::Ask || buffer.cursor_position() != 0 || buffer.has_selection() {
            return false;
        }
        me.set_mode(Mode::Ask);
        true
    }
}

/// Whether icons can be drawn. Without the font, their names would show as words.
pub fn has_icon_font(context: &pango::Context) -> bool {
    thread_local!(static FOUND: std::cell::OnceCell<bool> = const { std::cell::OnceCell::new() });
    FOUND.with(|found| *found.get_or_init(|| context.list_families().iter().any(|f| f.name() == ICON_FONT)))
}

/// Styles for the parts drawn by GTK.
pub fn css(t: &Theme) -> String {
    format!(
        "window.quip, window.quip scrolledwindow, window.quip viewport, window.quip textview, window.quip textview text {{
            background: none; box-shadow: none; border: none; outline: none; padding: 0; margin: 0; min-height: 0;
        }}
        window.quip textview, window.quip label {{
            font-family: \"{FONT}\"; font-size: {size}px; color: {text}; caret-color: transparent;
            transition: color 400ms cubic-bezier(0.34, 0.80, 0.34, 1);
        }}
        window.quip selection {{ background-color: alpha({accent}, 0.3); color: {text}; }}
        window.quip .transcript {{ padding: 18px 20px 6px 20px; }}
        window.quip label.answer, window.quip label.mark {{ line-height: 1.35; }}
        window.quip label.question {{ color: {quiet}; }}
        window.quip label.spinner, window.quip label.mark {{ color: {accent}; }}
        window.quip label.footer {{ font-size: {small}px; color: {quiet}; }}
        window.quip label.footer.error {{ font-size: {size}px; color: {error}; }}
        window.quip link {{ color: {accent}; text-decoration: underline; }}
        window.quip .choice {{ padding: 5px 12px; margin: 0 -12px; border-radius: 99px; transition: background 150ms; }}
        window.quip .choice:hover {{ background: {inner}; }}
        window.quip .choice.selected {{ background: {selected}; }}
        window.quip .choice label.mark {{ line-height: 1; }}
        window.quip .code {{ background: {inner}; border-radius: 18px; padding: 12px 12px 12px 14px; }}
        window.quip .code button {{
            background: none; border: none; box-shadow: none; outline: none; padding: 4px; margin: -2px;
            min-width: 0; min-height: 0; border-radius: 99px; transition: background 150ms;
        }}
        window.quip .code button:hover {{ background: {selected}; }}
        window.quip .code button label {{ font-size: {small}px; color: {quiet}; }}
        window.quip .code button.icon label {{ font-family: \"{ICON_FONT}\"; font-size: 17px; }}
        window.quip .code button:hover label {{ color: {accent}; }}",
        size = font_size(),
        small = small_size(),
        text = t.text,
        quiet = t.muted,
        accent = t.accent,
        inner = t.inner,
        selected = t.selected,
        error = t.error,
    )
}
