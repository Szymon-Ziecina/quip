//! The card: one widget that draws the shape, the prompt and the cursor itself, and runs every animation.
//!
//! The surface around it never changes size. Only the card inside it grows, moves and fades.
use crate::anim::{self, Anim};
use crate::commands::Row;
use crate::config;
use crate::prefix::Mode;
use crate::theme::Theme;
use crate::transcript::Transcript;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{gdk, glib, graphene, gsk, pango};
use std::cell::{Cell, OnceCell, RefCell};

fn width() -> i32 {
    config::get().width
}
pub const BAR: i32 = 52;
/// Distance to the right and bottom screen edges.
fn margin() -> i32 {
    config::get().margin
}
fn font_size() -> f64 {
    config::get().font_size as f64
}
/// For hints and footers.
fn small_size() -> f64 {
    font_size() - 2.0
}
/// Room around the card for the spring's overshoot.
const SPARE: i32 = 14;
const RADIUS: f32 = 26.0;
const RISE: f64 = 24.0;
const SHRINK: f64 = 0.04;
/// Left edge of the prompt, and of the text after it.
const SIGN_X: i32 = 20;
const TEXT_X: i32 = 40;
/// The command list.
const ROW: f64 = 34.0;
const ROWS: usize = 8;
const LIST_TOP: f64 = 10.0;
const FONT: &str = "JetBrainsMono Nerd Font";
/// Six lines, then the input scrolls.
const INPUT_MAX: &str = "0\n0\n0\n0\n0\n0";
/// The rows of the list coming in, timed evenly.
const PARADE: anim::Curve = anim::LIST;
const BLINK_HOLD: u64 = 560;
/// Stop blinking (and drawing) when nobody has typed for a while.
const BLINKS: u32 = 16;

mod imp {
    use super::*;

    pub struct Card {
        pub scroll: gtk4::ScrolledWindow,
        pub text: gtk4::TextView,
        pub transcript: Transcript,
        pub view: gtk4::ScrolledWindow,
        /// Height of the part above the input.
        content: Cell<Anim>,
        /// The last height that wasn't zero, for the way down.
        full: Cell<f64>,
        scroll_to: Cell<Anim>,
        /// Keep the newest line in sight, until the person scrolls up.
        pub follow: Cell<bool>,
        pub collapsed: Cell<bool>,
        flash: Cell<Anim>,
        /// The list above the input. Row 0 is the best match and stands right above it.
        pub rows: RefCell<Vec<Row>>,
        pub listing: Cell<bool>,
        pub picked: Cell<usize>,
        /// 0 = conversation, 1 = list.
        mix: Cell<Anim>,
        highlight: Cell<Anim>,
        list_scroll: Cell<Anim>,
        /// Runs once when the list opens, for the rows coming in one after another.
        arrive: Cell<Anim>,
        ghost: RefCell<String>,
        note: RefCell<Option<String>>,
        note_timer: RefCell<Option<glib::SourceId>>,
        pub pinned: Cell<bool>,
        wheel: Cell<f64>,
        pub on_edit: OnceCell<Box<dyn Fn()>>,
        pub on_pick: OnceCell<Box<dyn Fn()>>,
        pub mode: Cell<Mode>,
        old_mode: Cell<Mode>,
        sign: Cell<Anim>,
        /// 0 = away, 1 = in place. Position overshoots, so opacity has its own value.
        place: Cell<Anim>,
        alpha: Cell<Anim>,
        bar: Cell<Anim>,
        cursor_x: Cell<Anim>,
        cursor_y: Cell<Anim>,
        blink: Cell<Anim>,
        blink_timer: RefCell<Option<glib::SourceId>>,
        blinks_left: Cell<u32>,
        hint: Cell<Anim>,
        old_theme: Cell<Theme>,
        theme: Cell<Theme>,
        fade: Cell<Anim>,
        ticking: Cell<bool>,
        /// Set on show: the animation starts with the first frame, not while the surface is still being made.
        waiting: Cell<bool>,
        pub shown: Cell<bool>,
        pub on_gone: OnceCell<Box<dyn Fn()>>,
    }

    impl Default for Card {
        fn default() -> Self {
            Self {
                scroll: gtk4::ScrolledWindow::new(),
                text: gtk4::TextView::new(),
                transcript: Transcript::new(),
                view: gtk4::ScrolledWindow::new(),
                content: Cell::new(Anim::new(0.0)),
                full: Cell::new(0.0),
                scroll_to: Cell::new(Anim::new(0.0)),
                follow: Cell::new(true),
                collapsed: Cell::new(false),
                flash: Cell::new(Anim::new(0.0)),
                rows: RefCell::default(),
                listing: Cell::new(false),
                picked: Cell::new(0),
                mix: Cell::new(Anim::new(0.0)),
                highlight: Cell::new(Anim::new(0.0)),
                list_scroll: Cell::new(Anim::new(0.0)),
                arrive: Cell::new(Anim::new(1.0)),
                ghost: RefCell::default(),
                note: RefCell::default(),
                note_timer: RefCell::default(),
                pinned: Cell::new(false),
                wheel: Cell::new(0.0),
                on_edit: OnceCell::new(),
                on_pick: OnceCell::new(),
                mode: Cell::default(),
                old_mode: Cell::default(),
                sign: Cell::new(Anim::new(1.0)),
                place: Cell::new(Anim::new(0.0)),
                alpha: Cell::new(Anim::new(0.0)),
                bar: Cell::new(Anim::new(BAR as f64)),
                cursor_x: Cell::new(Anim::new(0.0)),
                cursor_y: Cell::new(Anim::new(0.0)),
                blink: Cell::new(Anim::new(1.0)),
                blink_timer: RefCell::default(),
                blinks_left: Cell::new(0),
                hint: Cell::new(Anim::new(1.0)),
                old_theme: Cell::default(),
                theme: Cell::default(),
                fade: Cell::new(Anim::new(1.0)),
                ticking: Cell::new(false),
                waiting: Cell::new(false),
                shown: Cell::new(false),
                on_gone: OnceCell::new(),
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
            self.scroll.set_max_content_height(self.layout(INPUT_MAX).pixel_size().1);
            self.view.set_child(Some(&self.transcript.root));
            self.view.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::External);
            self.view.set_parent(&*obj);
            self.scroll.set_parent(&*obj);

            let wheel = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::VERTICAL);
            wheel.set_propagation_phase(gtk4::PropagationPhase::Capture);
            wheel.connect_scroll(glib::clone!(#[weak] obj, #[upgrade_or] glib::Propagation::Proceed, move |_, _, dy| {
                let me = obj.imp();
                let adj = me.view.vadjustment();
                me.scroll_to.set(Anim::new(adj.value()));
                me.follow.set(dy > 0.0 && adj.value() + adj.page_size() >= adj.upper() - 40.0);
                glib::Propagation::Proceed
            }));
            self.view.add_controller(wheel);
            self.watch_list();
            self.view.vadjustment().connect_value_changed(glib::clone!(#[weak] obj, move |_| obj.queue_draw()));

            let buffer = self.text.buffer();
            // A prefix never enters the text, it becomes the prompt.
            buffer.connect_insert_text(glib::clone!(#[weak] obj, move |buffer, at, text| {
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
            }));
            buffer.connect_changed(glib::clone!(#[weak] obj, move |b| obj.imp().edited(b)));
            buffer.connect_cursor_position_notify(glib::clone!(#[weak] obj, move |_| obj.imp().wake_cursor()));
        }

        fn dispose(&self) {
            self.view.unparent();
            self.scroll.unparent();
        }
    }

    impl WidgetImpl for Card {
        fn measure(&self, o: gtk4::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let size = match o {
                gtk4::Orientation::Horizontal => width() + margin() + SPARE,
                _ => self.max_height() + margin() + SPARE * 2,
            };
            (size, size, -1, -1)
        }

        fn size_allocate(&self, w: i32, h: i32, _: i32) {
            let now = self.now();
            let (_, tall, _, _) = self.scroll.measure(gtk4::Orientation::Vertical, width() - TEXT_X - SIGN_X);
            let line = self.line_height();
            let pad = (BAR - line) as f64 / 2.0;
            let wanted = (tall.max(line) as f64 + pad * 2.0).max(BAR as f64);
            let talk = if self.collapsed.get() || self.transcript.is_empty() {
                0.0
            } else {
                let (_, full, _, _) = self.transcript.root.measure(gtk4::Orientation::Vertical, width());
                (full as f64).min(self.max_height() as f64 - wanted)
            };
            let content = if self.listing.get() {
                LIST_TOP + ROW * self.rows.borrow().len().min(ROWS) as f64
            } else {
                talk
            };
            if wanted != self.bar.get().target() || content != self.content.get().target() {
                self.go(&self.bar, wanted, anim::DEFAULT_SPATIAL);
                self.go(&self.content, content, anim::DEFAULT_SPATIAL);
                self.update_input_region(w, h, wanted + content);
            }
            if talk > 0.0 {
                self.full.set(talk);
            }
            let visible = !self.transcript.is_empty() && (talk > 0.0 || self.content.get().moving());
            self.view.set_child_visible(visible);
            if visible {
                // Hung from the top edge of the card, at its final height: text never jumps while the card grows.
                let top = (h - margin()) as f64 - self.bar.get().at(now) - self.content.get().at(now);
                let at = graphene::Point::new((w - margin() - width()) as f32, top as f32);
                self.view.allocate(width(), self.full.get() as i32, -1, Some(gsk::Transform::new().translate(&at)));
                let adj = self.view.vadjustment();
                let end = (adj.upper() - adj.page_size()).max(0.0);
                if self.follow.get() && self.scroll_to.get().target() != end {
                    self.go_from(&self.scroll_to, adj.value(), end, anim::DEFAULT_EFFECTS);
                }
            }
            let top = (h - margin()) as f64 - self.bar.get().at(now) + pad;
            let at = graphene::Point::new((w - margin() - width() + TEXT_X) as f32, top as f32);
            self.scroll.allocate(
                width() - TEXT_X - SIGN_X,
                tall.max(line),
                -1,
                Some(gsk::Transform::new().translate(&at)),
            );
            // Everything fits, but GTK had already scrolled to the cursor before the bar grew.
            if tall < self.scroll.max_content_height() {
                self.scroll.vadjustment().set_value(0.0);
            }
        }

        fn snapshot(&self, snap: &gtk4::Snapshot) {
            let now = self.now();
            let alpha = self.alpha.get().at(now).clamp(0.0, 1.0);
            if alpha <= 0.0 {
                return;
            }
            let obj = self.obj();
            let theme = self.theme_now(now);
            let place = self.place.get().at(now);
            let (w, h) = (obj.width() as f32, obj.height() as f32);
            let bar = self.bar.get().at(now) as f32;
            let (left, bottom) = (w - (margin() + width()) as f32, h - margin() as f32);
            let tall = bar + (self.content.get().at(now) as f32).max(0.0);
            let rect = graphene::Rect::new(left, bottom - tall, width() as f32, tall);

            snap.save();
            snap.push_opacity(alpha);
            // Rise and scale around the middle of the bottom edge.
            let scale = (1.0 - SHRINK * (1.0 - place)) as f32;
            let middle = left + width() as f32 / 2.0;
            snap.translate(&graphene::Point::new(middle, bottom + (RISE * (1.0 - place)) as f32));
            snap.scale(scale, scale);
            snap.translate(&graphene::Point::new(-middle, -bottom));

            snap.push_rounded_clip(&gsk::RoundedRect::from_rect(rect, RADIUS));
            snap.append_color(&theme.card, &rect);
            if tall > bar {
                let area = graphene::Rect::new(left, bottom - tall, width() as f32, tall - bar);
                let mix = self.mix.get().at(now).clamp(0.0, 1.0);
                if mix < 1.0 && self.view.is_child_visible() {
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
            let first = bottom - bar + (BAR as f32 - line) / 2.0;
            self.draw_sign(snap, &theme, left + SIGN_X as f32, first, now);
            self.draw_input(snap, &theme, left + TEXT_X as f32, first, now);
            if self.pinned.get() {
                let icon = self.layout("keep");
                let mut font = pango::FontDescription::from_string("Material Symbols Rounded");
                font.set_absolute_size(17.0 * pango::SCALE as f64);
                icon.set_font_description(Some(&font));
                let (w, h) = icon.pixel_size();
                snap.save();
                let (x, y) = (left + (width() - 14 - w) as f32, bottom - (BAR + h) as f32 / 2.0);
                snap.translate(&graphene::Point::new(x, y));
                snap.append_layout(&icon, &theme.accent);
                snap.restore();
            }
            let flash = self.flash.get().at(now) as f32;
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
            self.obj().snapshot_child(&self.view, snap);
            // Text that continues beyond an edge melts into it.
            let adj = self.view.vadjustment();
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

        /// Upwards from `bottom`.
        fn draw_list(&self, snap: &gtk4::Snapshot, theme: &Theme, left: f32, bottom: f32, now: i64) {
            let rows = self.rows.borrow();
            let scroll = self.list_scroll.get().at(now);
            let row = ROW as f32;
            let top = |i: f64| bottom - ((i + 1.0 - scroll) * ROW) as f32;
            let box_ = graphene::Rect::new(left + 8.0, top(self.highlight.get().at(now)), width() as f32 - 16.0, row);
            snap.push_rounded_clip(&gsk::RoundedRect::from_rect(box_, row / 2.0));
            snap.append_color(&theme.selected, &box_);
            snap.pop();
            // 0..1 stands for the time the whole parade takes: 20 ms per row and 150 ms for each.
            let clock = self.arrive.get().at(now) * PARADE.length();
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
                if !(-1.0..=ROWS as f64).contains(&place) {
                    continue;
                }
                let come = ((clock - place.max(0.0) * 20.0) / 150.0).clamp(0.0, 1.0);
                if come <= 0.0 {
                    continue;
                }
                snap.push_opacity(come);
                let y = top(i as f64) + 6.0 * (1.0 - come as f32);
                let (start, end) = (left + SIGN_X as f32, left + (width() - SIGN_X) as f32);
                let accent = if r.alert { theme.error } else { theme.accent };
                let help = self.layout(&r.help).pixel_size().0 as f32 * (small_size() / font_size()) as f32;
                let room = end - start - if r.help.is_empty() { 0.0 } else { help + 16.0 };
                let mut x = start;
                x += text(r.mode.sign(), false, accent, x, y, 20.0) + if r.mode == Mode::Ask { 8.0 } else { 2.0 };
                x += text(&r.name, false, if r.alert { theme.error } else { theme.text }, x, y, room - (x - start));
                if !r.args.is_empty() {
                    text(&r.args, false, theme.quiet, x + 8.0, y, room - (x + 8.0 - start));
                }
                text(&r.help, true, if r.alert { theme.error } else { theme.quiet }, end - help, y, help + 4.0);
                snap.pop();
            }
        }

        fn watch_list(&self) {
            let obj = self.obj();
            let over = |obj: &super::Card, x: f64, y: f64| -> Option<usize> {
                let me = obj.imp();
                let from = (obj.height() - margin()) as f64 - me.bar.get().target() - y;
                let left = (obj.width() - margin() - width()) as f64;
                if !me.listing.get() || from < 0.0 || from >= ROW * ROWS as f64 || x < left || x > left + width() as f64 {
                    return None;
                }
                let i = (from / ROW + me.list_scroll.get().target()) as usize;
                (i < me.rows.borrow().len()).then_some(i)
            };
            let last = Cell::new((0.0, 0.0));
            let motion = gtk4::EventControllerMotion::new();
            motion.connect_motion(glib::clone!(#[weak] obj, move |_, x, y| {
                // Only a mouse that really moves, not the list moving under it.
                if last.replace((x, y)) != (x, y) && let Some(i) = over(&obj, x, y) {
                    obj.imp().pick(i);
                }
            }));
            obj.add_controller(motion);
            let click = gtk4::GestureClick::new();
            click.connect_released(glib::clone!(#[weak] obj, move |_, _, x, y| {
                if let Some(i) = over(&obj, x, y) {
                    obj.imp().pick(i);
                    if let Some(f) = obj.imp().on_pick.get() {
                        f();
                    }
                }
            }));
            obj.add_controller(click);
            let wheel = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::VERTICAL);
            wheel.connect_scroll(glib::clone!(#[weak] obj, #[upgrade_or] glib::Propagation::Proceed, move |c, _, dy| {
                let me = obj.imp();
                if !me.listing.get() {
                    return glib::Propagation::Proceed;
                }
                let lines = if c.unit() == gdk::ScrollUnit::Wheel { dy } else { dy / 30.0 };
                let sum = me.wheel.get() - lines;
                me.wheel.set(sum.fract());
                me.pick_by(sum.trunc() as i32);
                glib::Propagation::Stop
            }));
            obj.add_controller(wheel);
        }

        pub fn pick_by(&self, by: i32) {
            let len = self.rows.borrow().len();
            if len > 0 {
                self.pick((self.picked.get() as i32 + by).clamp(0, len as i32 - 1) as usize);
            }
        }

        pub fn pick(&self, i: usize) {
            self.picked.set(i);
            self.go(&self.highlight, i as f64, anim::FAST_EFFECTS);
            let first = self.list_scroll.get().target();
            let to = first.min(i as f64).max(i as f64 - (ROWS - 1) as f64);
            self.go(&self.list_scroll, to, anim::DEFAULT_EFFECTS);
        }

        /// An empty list goes away.
        pub fn set_rows(&self, rows: Vec<Row>) {
            let on = !rows.is_empty();
            let was = self.listing.replace(on);
            if on {
                self.rows.replace(rows);
                self.picked.set(0);
                self.list_scroll.set(Anim::new(0.0));
                if was {
                    self.go(&self.highlight, 0.0, anim::FAST_EFFECTS);
                } else {
                    self.highlight.set(Anim::new(0.0));
                    self.arrive.set(Anim::new(0.0));
                    self.go(&self.arrive, 1.0, PARADE);
                }
            }
            if on != was {
                self.view.set_can_target(!on);
                self.go(&self.mix, if on { 1.0 } else { 0.0 }, anim::FAST_EFFECTS);
            }
            self.obj().queue_resize();
        }

        pub fn set_ghost(&self, ghost: String) {
            self.ghost.replace(ghost);
            self.obj().queue_draw();
        }

        /// A word in the empty input, for a moment.
        pub fn say(&self, note: &str) {
            self.note.replace(Some(note.into()));
            self.hint.set(Anim::new(0.0));
            self.go(&self.hint, 1.0, anim::DEFAULT_EFFECTS);
            let obj = self.obj();
            let end = glib::clone!(#[weak] obj, move || {
                let me = obj.imp();
                me.note_timer.take();
                me.note.take();
                me.hint.set(Anim::new(0.0));
                me.go(&me.hint, 1.0, anim::DEFAULT_EFFECTS);
            });
            let id = glib::timeout_add_local_once(std::time::Duration::from_millis(1800), end);
            if let Some(old) = self.note_timer.replace(Some(id)) {
                old.remove();
            }
        }

        fn draw_sign(&self, snap: &gtk4::Snapshot, theme: &Theme, x: f32, y: f32, now: i64) {
            let t = self.sign.get().at(now) as f32;
            let sign = |mode: Mode, alpha: f32, dy: f32| {
                if alpha > 0.0 {
                    snap.save();
                    snap.translate(&graphene::Point::new(x, y + dy));
                    snap.append_layout(&self.layout(mode.sign()), &theme.accent.with_alpha(alpha));
                    snap.restore();
                }
            };
            sign(self.old_mode.get(), 1.0 - t, -5.0 * t);
            sign(self.mode.get(), t, 5.0 * (1.0 - t));
        }

        fn draw_input(&self, snap: &gtk4::Snapshot, theme: &Theme, x: f32, y: f32, now: i64) {
            let obj = self.obj();
            let buffer = self.text.buffer();
            let cell = self.cell_width();

            let hint = self.hint.get().at(now) as f32;
            if hint > 0.0 && buffer.char_count() == 0 {
                snap.save();
                snap.translate(&graphene::Point::new(x + cell + 5.0, y));
                let note = self.note.borrow();
                let (words, strength) = note.as_deref().map_or((self.mode.get().hint(), 0.6), |n| (n, 1.0));
                snap.append_layout(&self.layout(words), &theme.quiet.with_alpha(hint * strength));
                snap.restore();
            }

            // Where the cursor belongs, relative to the text view.
            let (spot, _) = self.text.cursor_locations(None);
            let (cx, cy) = self.text.buffer_to_window_coords(gtk4::TextWindowType::Widget, spot.x(), spot.y());
            for (value, to) in [(&self.cursor_x, cx as f64), (&self.cursor_y, cy as f64)] {
                if value.get().target() != to {
                    self.go(value, to, anim::FAST_EFFECTS);
                }
            }

            // What Tab would add, right where it would go.
            let ghost = self.ghost.borrow();
            let ghost = if hint == 0.0 && buffer.cursor_position() == buffer.char_count() { ghost.as_str() } else { "" };
            let draw_ghost = |color: gdk::RGBA| {
                if !ghost.is_empty() {
                    snap.save();
                    snap.translate(&graphene::Point::new(x + cx as f32, y + cy as f32));
                    snap.append_layout(&self.layout(ghost), &color);
                    snap.restore();
                }
            };
            snap.push_clip(&graphene::Rect::new(x, y - 20.0, (width() - TEXT_X - SIGN_X) as f32, 200.0));
            draw_ghost(theme.quiet.with_alpha(0.6));
            snap.pop();

            if buffer.has_selection() {
                obj.snapshot_child(&self.scroll, snap);
                return;
            }
            let block = graphene::Rect::new(
                x + self.cursor_x.get().at(now) as f32,
                y + self.cursor_y.get().at(now) as f32,
                cell,
                spot.height() as f32,
            );
            let block = gsk::RoundedRect::from_rect(block, 2.0);
            let shine = self.blink.get().at(now) as f32;
            snap.push_rounded_clip(&block);
            snap.append_color(&theme.accent.with_alpha(shine), block.bounds());
            snap.pop();
            obj.snapshot_child(&self.scroll, snap);
            // The letters under the block, once more in the colour that belongs on the accent.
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
            // Of the shortest screen, so the surface fits on any of them.
            let shortest = gdk::Display::default()
                .map(|d| d.monitors())
                .and_then(|m| m.iter::<gdk::Monitor>().flatten().map(|m| m.geometry().height()).min())
                .unwrap_or(1300);
            shortest * config::get().max_height / 100
        }

        /// Clicks beside the card must reach whatever is under it.
        fn update_input_region(&self, w: i32, h: i32, height: f64) {
            if let Some(surface) = self.obj().native().and_then(|n| n.surface()) {
                let height = height.ceil() as i32;
                let card = gtk4::cairo::RectangleInt::new(w - margin() - width(), h - margin() - height, width(), height);
                surface.set_input_region(Some(&gtk4::cairo::Region::create_rectangle(&card)));
            }
        }

        pub fn refresh_input_region(&self) {
            let obj = self.obj();
            let height = self.bar.get().target() + self.content.get().target();
            self.update_input_region(obj.width(), obj.height(), height);
        }

        // ---- text ----

        fn edited(&self, buffer: &gtk4::TextBuffer) {
            if buffer.char_count() > 0 {
                self.hint.set(Anim::new(0.0));
            } else {
                self.go(&self.hint, 1.0, anim::DEFAULT_EFFECTS);
            }
            self.wake_cursor();
            self.obj().queue_resize();
            self.tell();
        }

        fn tell(&self) {
            if let Some(f) = self.on_edit.get() {
                f();
            }
        }

        pub fn set_mode(&self, mode: Mode) {
            if mode == self.mode.get() {
                return;
            }
            self.old_mode.set(self.mode.replace(mode));
            self.sign.set(Anim::new(0.0));
            self.go(&self.sign, 1.0, anim::FAST_EFFECTS);
            self.hint.set(Anim::new(0.0));
            self.go(&self.hint, 1.0, anim::DEFAULT_EFFECTS);
            self.wake_cursor();
            self.tell();
        }

        // ---- cursor ----

        /// Solid while typing, then a soft blink.
        pub fn wake_cursor(&self) {
            self.stop_blinking();
            self.go(&self.blink, 1.0, anim::FAST_EFFECTS);
            self.blinks_left.set(BLINKS);
            if self.shown.get() && self.motion() {
                self.blink_later();
            }
            self.obj().queue_draw();
        }

        pub fn stop_blinking(&self) {
            if let Some(id) = self.blink_timer.take() {
                id.remove();
            }
        }

        fn blink_later(&self) {
            let obj = self.obj();
            let id = glib::timeout_add_local_once(
                std::time::Duration::from_millis(BLINK_HOLD),
                glib::clone!(#[weak] obj, move || {
                    let me = obj.imp();
                    me.blink_timer.take();
                    let lit = me.blink.get().target() > 0.5;
                    if lit && me.blinks_left.get() == 0 {
                        return;
                    }
                    me.blinks_left.set(me.blinks_left.get().saturating_sub(1));
                    me.go(&me.blink, if lit { 0.12 } else { 1.0 }, anim::DEFAULT_EFFECTS);
                    me.blink_later();
                }),
            );
            self.blink_timer.replace(Some(id));
        }

        // ---- animation ----

        fn motion(&self) -> bool {
            self.obj().settings().is_gtk_enable_animations()
        }

        fn now(&self) -> i64 {
            self.obj().frame_clock().map_or_else(glib::monotonic_time, |c| c.frame_time())
        }

        fn go(&self, value: &Cell<Anim>, to: f64, curve: anim::Curve) {
            let mut a = value.get();
            // Off the screen there is nothing to animate.
            if self.motion() && self.obj().is_mapped() {
                // The frame clock stands still between animations, so start from the real time.
                a.go(to, curve, glib::monotonic_time().max(self.now()));
            } else {
                a.jump(to);
            }
            value.set(a);
            self.tick();
        }

        /// For values something else may have moved in the meantime.
        fn go_from(&self, value: &Cell<Anim>, from: f64, to: f64, curve: anim::Curve) {
            if !value.get().moving() {
                value.set(Anim::new(from));
            }
            self.go(value, to, curve);
        }

        fn all(&self) -> [&Cell<Anim>; 16] {
            [
                &self.sign, &self.place, &self.alpha, &self.bar, &self.cursor_x, &self.cursor_y, &self.blink,
                &self.hint, &self.fade, &self.content, &self.scroll_to, &self.flash,
                &self.mix, &self.highlight, &self.list_scroll, &self.arrive,
            ]
        }

        /// Draw frames for as long as something moves, and not one more.
        fn tick(&self) {
            let obj = self.obj();
            obj.queue_draw();
            // While hidden only a new opening may start the frames.
            if !obj.is_mapped() && !self.waiting.get() {
                return;
            }
            if self.ticking.replace(true) {
                return;
            }
            obj.add_tick_callback(|obj, clock| {
                let me = obj.imp();
                let now = clock.frame_time();
                if me.waiting.replace(false) {
                    me.enter(now);
                }
                let resizing = me.bar.get().moving() || me.content.get().moving();
                if me.scroll_to.get().moving() {
                    me.view.vadjustment().set_value(me.scroll_to.get().at(now));
                }
                let mut moving = me.transcript.is_fading();
                me.transcript.fade(now);
                for value in me.all() {
                    let mut a = value.get();
                    moving |= a.settle(now);
                    value.set(a);
                }
                if resizing {
                    obj.queue_allocate();
                }
                obj.queue_draw();
                if moving {
                    return glib::ControlFlow::Continue;
                }
                me.ticking.set(false);
                if !me.shown.get()
                    && let Some(gone) = me.on_gone.get()
                {
                    gone();
                }
                glib::ControlFlow::Break
            });
        }

        /// Something was added above the input.
        pub fn content_changed(&self) {
            self.obj().queue_resize();
            self.tick();
        }

        /// By part of a page.
        pub fn page(&self, pages: f64) {
            let adj = self.view.vadjustment();
            let end = (adj.upper() - adj.page_size()).max(0.0);
            let base = if self.scroll_to.get().moving() { self.scroll_to.get().target() } else { adj.value() };
            let to = (base + pages * adj.page_size()).clamp(0.0, end);
            self.follow.set(to >= end);
            self.go_from(&self.scroll_to, adj.value(), to, anim::DEFAULT_SPATIAL);
        }

        pub fn flash(&self) {
            self.flash.set(Anim::new(0.28));
            self.go(&self.flash, 0.0, anim::THEME);
        }

        fn enter(&self, now: i64) {
            // One frame ahead, so that the very first frame already shows something.
            let start = now - 8_333;
            for (value, curve) in [(&self.place, anim::FAST_SPATIAL), (&self.alpha, anim::DEFAULT_EFFECTS)] {
                let mut a = value.get();
                if self.motion() { a.go(1.0, curve, start) } else { a.jump(1.0) }
                value.set(a);
            }
        }

        pub fn show(&self, fresh: bool) {
            self.shown.set(true);
            if fresh {
                self.waiting.set(true);
                self.tick();
            } else {
                self.go(&self.place, 1.0, anim::FAST_SPATIAL);
                self.go(&self.alpha, 1.0, anim::DEFAULT_EFFECTS);
            }
            self.wake_cursor();
        }

        pub fn hide(&self) {
            self.shown.set(false);
            self.waiting.set(false);
            self.stop_blinking();
            self.go(&self.place, 0.0, anim::LEAVING);
            self.go(&self.alpha, 0.0, anim::LEAVING);
        }

        // ---- colours ----

        fn theme_now(&self, now: i64) -> Theme {
            Theme::mix(&self.old_theme.get(), &self.theme.get(), self.fade.get().at(now))
        }

        pub fn set_theme(&self, theme: Theme) {
            if theme == self.theme.get() {
                return;
            }
            self.transcript.set_theme(theme);
            self.old_theme.set(self.theme_now(glib::monotonic_time()));
            self.theme.set(theme);
            self.fade.set(Anim::new(0.0));
            if self.shown.get() {
                self.go(&self.fade, 1.0, anim::THEME);
            } else {
                self.fade.set(Anim::new(1.0));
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

    pub fn on_gone(&self, f: impl Fn() + 'static) {
        let _ = self.imp().on_gone.set(Box::new(f));
    }

    pub fn is_shown(&self) -> bool {
        self.imp().shown.get()
    }

    /// `fresh`: the surface is only now being made.
    pub fn show_card(&self, fresh: bool) {
        self.imp().show(fresh);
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

    /// The text or the prefix changed.
    pub fn on_edit(&self, f: impl Fn() + 'static) {
        let _ = self.imp().on_edit.set(Box::new(f));
    }

    /// A row was clicked.
    pub fn on_pick(&self, f: impl Fn() + 'static) {
        let _ = self.imp().on_pick.set(Box::new(f));
    }

    pub fn set_input(&self, mode: Mode, text: &str) {
        let me = self.imp();
        // The mode first: otherwise text that starts with a prefix character would be read as one.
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

    pub fn picked(&self) -> Option<Row> {
        let me = self.imp();
        me.listing.get().then(|| me.rows.borrow().get(me.picked.get()).cloned()).flatten()
    }

    pub fn pick_by(&self, by: i32) {
        self.imp().pick_by(by);
    }

    pub fn is_listing(&self) -> bool {
        self.imp().listing.get()
    }

    pub fn set_ghost(&self, ghost: String) {
        self.imp().set_ghost(ghost);
    }

    pub fn say(&self, note: &str) {
        self.imp().say(note);
    }

    pub fn is_pinned(&self) -> bool {
        self.imp().pinned.get()
    }

    pub fn set_pinned(&self, on: bool) {
        self.imp().pinned.set(on);
        self.queue_draw();
    }

    /// Sizes may have changed.
    pub fn restyle(&self) {
        let me = self.imp();
        me.scroll.set_max_content_height(me.layout(INPUT_MAX).pixel_size().1);
        self.queue_resize();
        self.refresh_input_region();
    }

    pub fn typed(&self) -> (Mode, String) {
        let buffer = self.imp().text.buffer();
        (self.imp().mode.get(), buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).into())
    }

    pub fn transcript(&self) -> &Transcript {
        &self.imp().transcript
    }

    pub fn has_content(&self) -> bool {
        !self.imp().collapsed.get() && !self.transcript().is_empty()
    }

    /// Call after changing the transcript. A new question also opens the card and scrolls to the end.
    pub fn content_changed(&self, new_question: bool) {
        if new_question {
            self.imp().collapsed.set(false);
            self.imp().follow.set(true);
        }
        self.imp().content_changed();
    }

    /// Back to a single line, keeping the conversation.
    pub fn collapse(&self) {
        self.imp().collapsed.set(true);
        self.imp().content_changed();
    }

    pub fn page(&self, pages: f64) {
        self.imp().page(pages);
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

    pub fn has_prefix(&self) -> bool {
        self.imp().mode.get() != Mode::Ask
    }

    /// Backspace at the very start takes the prefix away. Returns false if there was nothing to do.
    pub fn drop_prefix(&self) -> bool {
        let me = self.imp();
        let buffer = me.text.buffer();
        if me.mode.get() == Mode::Ask || buffer.cursor_position() != 0 || buffer.has_selection() {
            return false;
        }
        me.set_mode(Mode::Ask);
        true
    }
}

/// Styles for the parts GTK draws itself.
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
        window.quip .code {{ background: {inner}; border-radius: 18px; padding: 12px 12px 12px 14px; }}
        window.quip .code button {{
            background: none; border: none; box-shadow: none; outline: none; padding: 4px; margin: -2px;
            min-width: 0; min-height: 0; border-radius: 99px; transition: background 150ms;
        }}
        window.quip .code button:hover {{ background: {selected}; }}
        window.quip .code button label {{ font-family: \"Material Symbols Rounded\"; font-size: 17px; color: {quiet}; }}
        window.quip .code button:hover label {{ color: {accent}; }}",
        size = font_size(),
        small = small_size(),
        text = t.text,
        quiet = t.quiet,
        accent = t.accent,
        inner = t.inner,
        selected = t.selected,
        error = t.error,
    )
}
