//! What stands above the input: questions, answers and their footers.
use crate::markdown::{self, Block, Run};
use crate::theme::Theme;
use crate::web;
use gtk4::prelude::*;
use gtk4::{gdk, glib, pango};
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::time::Duration;

/// How long a new piece of an answer takes to fade in.
const FADE: i64 = 120_000;
const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub struct Transcript {
    pub root: gtk4::Box,
    entries: RefCell<Vec<Entry>>,
    theme: Cell<Theme>,
    spinner: RefCell<Option<glib::SourceId>>,
}

struct Entry {
    frame: gtk4::Box,
    body: gtk4::Box,
    spinner: gtk4::Label,
    footer: gtk4::Label,
    source: String,
    /// Output of a program: shown as it is.
    plain: bool,
    /// Where each piece that is still fading begins, and when it came.
    fresh: Vec<(usize, i64)>,
    streaming: bool,
    shown: Vec<Shown>,
}

/// A block on screen.
struct Shown {
    widget: gtk4::Widget,
    label: gtk4::Label,
    kind: Kind,
    markup: String,
}

#[derive(Clone, PartialEq)]
enum Kind {
    Text,
    Item(String, usize),
    Code,
}

fn hex(c: gdk::RGBA) -> String {
    let b = |v: f32| (v * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c.red()), b(c.green()), b(c.blue()))
}

fn label(class: &str) -> gtk4::Label {
    let l = gtk4::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .natural_wrap_mode(gtk4::NaturalWrapMode::None)
        .build();
    l.add_css_class(class);
    l
}

fn selectable(l: &gtk4::Label) {
    l.set_selectable(true);
    // Typing always belongs to the input, whatever was clicked last.
    l.set_focusable(false);
    l.connect_activate_link(|_, url| {
        web::open(url);
        glib::Propagation::Stop
    });
}

impl Entry {
    fn opacity(&self, at: usize, now: i64) -> f64 {
        let came = self.fresh.iter().rev().find(|(start, _)| *start <= at).map(|(_, t)| *t);
        came.map_or(1.0, |t| ((now - t) as f64 / FADE as f64).clamp(0.0, 1.0))
    }

    /// `runs` as Pango markup, cut wherever a fading piece begins.
    fn markup(&self, runs: &[Run], theme: &Theme, now: i64) -> String {
        let mut out = String::new();
        for run in runs {
            let mut cuts: Vec<usize> = vec![run.range.start];
            cuts.extend(self.fresh.iter().map(|(s, _)| *s).filter(|s| run.range.contains(s) && *s != run.range.start));
            cuts.push(run.range.end);
            for pair in cuts.windows(2) {
                let Range { start, end } = pair[0]..pair[1];
                let text = glib::markup_escape_text(&self.source[start..end]);
                let mut span = String::new();
                if run.bold {
                    span += " weight='bold'";
                }
                if run.italic {
                    span += " style='italic'";
                }
                if run.code {
                    span += &format!(" background='{}'", hex(theme.selected));
                }
                let alpha = self.opacity(start, now);
                if alpha < 1.0 {
                    let percent = ((alpha * 100.0) as i32).max(1); // Pango takes 0 for "not set"
                    span += &format!(" alpha='{percent}%'");
                }
                let piece = if span.is_empty() { text.to_string() } else { format!("<span{span}>{text}</span>") };
                match &run.link {
                    Some(url) => out += &format!("<a href=\"{}\">{piece}</a>", glib::markup_escape_text(url)),
                    None => out += &piece,
                }
            }
        }
        out
    }

    fn update(&mut self, theme: &Theme, now: i64) {
        self.fresh.retain(|(_, t)| now - t < FADE);
        let blocks = match self.source.trim_end().len() {
            0 if self.plain => vec![],
            n if self.plain => vec![Block::Code(0..n)],
            _ => markdown::blocks(&self.source),
        };
        for (i, block) in blocks.iter().enumerate() {
            let (kind, runs) = match block {
                Block::Text(r) => (Kind::Text, markdown::inline(&self.source, r.clone(), self.streaming)),
                Block::Item(m, d, r) => {
                    (Kind::Item(m.clone(), *d), markdown::inline(&self.source, r.clone(), self.streaming))
                }
                Block::Code(r) => (Kind::Code, vec![Run { range: r.clone(), ..Run::default() }]),
            };
            if self.shown.get(i).is_some_and(|s| s.kind != kind) {
                self.cut(i);
            }
            if i == self.shown.len() {
                let after_item = matches!(self.shown.last().map(|s| &s.kind), Some(Kind::Item(..)));
                let new = Shown::new(kind.clone());
                // List items stand close together, everything else gets a gap.
                let gap = if i == 0 { 0 } else if after_item && matches!(kind, Kind::Item(..)) { 3 } else { 9 };
                new.widget.set_margin_top(gap);
                self.body.append(&new.widget);
                self.shown.push(new);
            }
            let markup = self.markup(&runs, theme, now);
            let shown = &mut self.shown[i];
            if shown.markup != markup {
                shown.label.set_markup(&markup);
                shown.markup = markup;
            }
        }
        self.cut(blocks.len());
        self.spinner.set_visible(self.streaming && self.shown.is_empty());
    }

    fn cut(&mut self, from: usize) {
        for gone in self.shown.drain(from.min(self.shown.len())..) {
            self.body.remove(&gone.widget);
        }
    }
}

impl Shown {
    fn new(kind: Kind) -> Self {
        let text = label("answer");
        selectable(&text);
        text.set_hexpand(true);
        let widget = match &kind {
            Kind::Text => text.clone().upcast(),
            Kind::Item(mark, depth) => {
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                row.set_margin_start(*depth as i32 * 16);
                let sign = label("mark");
                sign.set_label(mark);
                sign.set_valign(gtk4::Align::Start);
                row.append(&sign);
                row.append(&text);
                row.upcast()
            }
            Kind::Code => {
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                row.add_css_class("code");
                let copy = gtk4::Button::builder().label("content_copy").focusable(false).build();
                copy.set_valign(gtk4::Align::Start);
                copy.set_tooltip_text(Some("Copy"));
                copy.connect_clicked(glib::clone!(#[weak] text, move |b| {
                    b.clipboard().set_text(&text.text());
                    b.set_label("check");
                    glib::timeout_add_local_once(
                        Duration::from_millis(1600),
                        glib::clone!(#[weak] b, move || b.set_label("content_copy")),
                    );
                }));
                row.append(&text);
                row.append(&copy);
                row.upcast()
            }
        };
        Self { widget, label: text, kind, markup: String::new() }
    }
}

impl Transcript {
    pub fn new() -> Self {
        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        root.add_css_class("transcript");
        Self { root, entries: RefCell::default(), theme: Cell::default(), spinner: RefCell::default() }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.borrow().is_empty()
    }

    pub fn set_theme(&self, theme: Theme) {
        self.theme.set(theme);
        for e in self.entries.borrow_mut().iter_mut() {
            e.update(&theme, glib::monotonic_time());
        }
    }

    pub fn clear(&self) {
        self.stop_spinner();
        for e in self.entries.take() {
            self.root.remove(&e.frame);
        }
    }

    /// `sign` is the prompt the question was asked with.
    pub fn begin(&self, sign: &str, question: &str, plain: bool) {
        let mut entries = self.entries.borrow_mut();
        let frame = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        if !entries.is_empty() {
            frame.set_margin_top(14);
        }
        let asked = label("question");
        // Pasted pages of text would push the answer off the card.
        let short: String = question.chars().take(300).collect();
        let dots = if short.len() < question.len() { "…" } else { "" };
        asked.set_label(&format!("{sign} {short}{dots}"));
        let body = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        let spinner = label("spinner");
        spinner.set_label(SPINNER[0]);
        let footer = label("footer");
        footer.set_xalign(1.0);
        footer.set_visible(false);
        for w in [asked.upcast_ref::<gtk4::Widget>(), spinner.upcast_ref(), body.upcast_ref(), footer.upcast_ref()] {
            frame.append(w);
        }
        body.set_visible(false);
        self.root.append(&frame);
        entries.push(Entry {
            frame, body, spinner, footer, source: String::new(), plain, fresh: Vec::new(), streaming: true, shown: Vec::new(),
        });
        drop(entries);
        self.start_spinner();
    }

    pub fn push(&self, text: &str) {
        self.stop_spinner();
        self.last(|e, theme| {
            // Spaces before the first word would only push it down.
            let text = if e.source.is_empty() { text.trim_start() } else { text };
            if text.is_empty() {
                return;
            }
            let now = glib::monotonic_time();
            if !e.plain {
                e.fresh.push((e.source.len(), now));
            }
            e.source.push_str(text);
            e.body.set_visible(true);
            e.update(theme, now);
        });
    }

    /// Take the answer so far back and wait again.
    pub fn restart(&self) {
        self.last(|e, theme| {
            e.source.clear();
            e.fresh.clear();
            e.update(theme, glib::monotonic_time());
            e.body.set_visible(false);
        });
        self.start_spinner();
    }

    pub fn finish(&self, footer: &str) {
        self.stop_spinner();
        self.last(|e, theme| {
            e.streaming = false;
            e.update(theme, glib::monotonic_time());
            e.footer.set_label(footer);
            e.footer.set_visible(!footer.is_empty());
        });
    }

    pub fn fail(&self, why: &str) {
        self.last(|e, _| {
            e.footer.set_xalign(0.0);
            e.footer.add_css_class("error");
        });
        self.finish(why);
    }

    fn last(&self, f: impl FnOnce(&mut Entry, &Theme)) {
        if let Some(e) = self.entries.borrow_mut().last_mut() {
            f(e, &self.theme.get());
        }
    }

    pub fn is_fading(&self) -> bool {
        self.entries.borrow().last().is_some_and(|e| !e.fresh.is_empty())
    }

    /// Next frame of the fade.
    pub fn fade(&self, now: i64) {
        if self.is_fading() {
            self.last(|e, theme| e.update(theme, now));
        }
    }

    pub fn last_answer(&self) -> Option<String> {
        self.entries.borrow().iter().rev().find(|e| !e.source.is_empty()).map(|e| e.source.clone())
    }

    /// The code blocks of the last answer.
    pub fn last_code(&self) -> Option<String> {
        let source = self.last_answer()?;
        let blocks = markdown::blocks(&source);
        let code: Vec<&str> =
            blocks.iter().filter_map(|b| if let Block::Code(r) = b { Some(&source[r.clone()]) } else { None }).collect();
        (!code.is_empty()).then(|| code.join("\n\n"))
    }

    /// Text marked with the mouse.
    pub fn selection(&self) -> Option<String> {
        self.entries.borrow().iter().flat_map(|e| &e.shown).find_map(|s| {
            let (a, b) = s.label.selection_bounds()?;
            Some(s.label.text().chars().skip(a as usize).take((b - a) as usize).collect())
        })
    }

    fn start_spinner(&self) {
        self.stop_spinner();
        let Some(label) = self.entries.borrow().last().map(|e| e.spinner.clone()) else { return };
        if !label.settings().is_gtk_enable_animations() {
            return;
        }
        let mut step = 0;
        self.spinner.replace(Some(glib::timeout_add_local(Duration::from_millis(80), move || {
            step = (step + 1) % SPINNER.len();
            label.set_label(SPINNER[step]);
            glib::ControlFlow::Continue
        })));
    }

    fn stop_spinner(&self) {
        if let Some(id) = self.spinner.take() {
            id.remove();
        }
    }
}
