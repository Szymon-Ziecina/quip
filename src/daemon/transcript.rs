//! The conversation above the input: questions, answers and footers.
use crate::card::has_icon_font;
use crate::markdown::{self, Block, Run};
use crate::theme::Theme;
use crate::web;
use gtk4::prelude::*;
use gtk4::{gdk, glib, pango};
use std::cell::{Cell, OnceCell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

/// Fade-in time of new text, in microseconds.
const FADE_MICROS: i64 = 120_000;
const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

type ChoiceHandler = Box<dyn Fn(usize)>;

pub struct Transcript {
    pub root: gtk4::Box,
    entries: RefCell<Vec<Entry>>,
    theme: Cell<Theme>,
    spinner: RefCell<Option<glib::SourceId>>,
    /// Called with the index of a clicked choice.
    on_choice: Rc<OnceCell<ChoiceHandler>>,
}

struct Entry {
    frame: gtk4::Box,
    body: gtk4::Box,
    spinner: gtk4::Label,
    footer: gtk4::Label,
    /// Options the user can pick from, below the text.
    choices: gtk4::Box,
    source: String,
    /// Command output, displayed without Markdown formatting.
    raw: bool,
    /// Start offset and arrival time of each chunk that is still fading in.
    fading: Vec<(usize, i64)>,
    streaming: bool,
    blocks: Vec<RenderedBlock>,
}

/// A rendered Markdown block.
struct RenderedBlock {
    widget: gtk4::Widget,
    label: gtk4::Label,
    kind: BlockKind,
    markup: String,
}

#[derive(Clone, PartialEq)]
enum BlockKind {
    Text,
    Item(String, usize),
    Code,
}

fn to_hex(c: gdk::RGBA) -> String {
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
    // Keep the keyboard focus in the input.
    l.set_focusable(false);
    l.connect_activate_link(|_, url| {
        web::open(url);
        glib::Propagation::Stop
    });
}

impl Entry {
    fn opacity(&self, at: usize, now: i64) -> f64 {
        let came = self.fading.iter().rev().find(|(start, _)| *start <= at).map(|(_, t)| *t);
        came.map_or(1.0, |t| ((now - t) as f64 / FADE_MICROS as f64).clamp(0.0, 1.0))
    }

    /// Converts `runs` to Pango markup, split where chunks with different opacity begin.
    fn markup(&self, runs: &[Run], theme: &Theme, now: i64) -> String {
        let mut out = String::new();
        for run in runs {
            let mut cuts: Vec<usize> = vec![run.range.start];
            cuts.extend(self.fading.iter().map(|(s, _)| *s).filter(|s| run.range.contains(s) && *s != run.range.start));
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
                    span += &format!(" background='{}'", to_hex(theme.selected));
                }
                let alpha = self.opacity(start, now);
                if alpha < 1.0 {
                    let percent = ((alpha * 100.0) as i32).max(1); // Pango treats 0 as unset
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
        self.fading.retain(|(_, t)| now - t < FADE_MICROS);
        let blocks = match self.source.trim_end().len() {
            0 if self.raw => vec![],
            n if self.raw => vec![Block::Code(0..n)],
            _ => markdown::blocks(&self.source),
        };
        for (i, block) in blocks.iter().enumerate() {
            let (kind, runs) = match block {
                Block::Text(r) => (BlockKind::Text, markdown::inline(&self.source, r.clone(), self.streaming)),
                Block::Item(m, d, r) => {
                    (BlockKind::Item(m.clone(), *d), markdown::inline(&self.source, r.clone(), self.streaming))
                }
                Block::Code(r) => (BlockKind::Code, vec![Run { range: r.clone(), ..Run::default() }]),
            };
            if self.blocks.get(i).is_some_and(|s| s.kind != kind) {
                self.truncate_blocks(i);
            }
            if i == self.blocks.len() {
                let after_item = matches!(self.blocks.last().map(|s| &s.kind), Some(BlockKind::Item(..)));
                let new = RenderedBlock::new(kind.clone());
                // List items are spaced more tightly than other blocks.
                let gap = if i == 0 {
                    0
                } else if after_item && matches!(kind, BlockKind::Item(..)) {
                    3
                } else {
                    9
                };
                new.widget.set_margin_top(gap);
                self.body.append(&new.widget);
                self.blocks.push(new);
            }
            let markup = self.markup(&runs, theme, now);
            let shown = &mut self.blocks[i];
            if shown.markup != markup {
                shown.label.set_markup(&markup);
                shown.markup = markup;
            }
        }
        self.truncate_blocks(blocks.len());
        self.spinner.set_visible(self.streaming && self.blocks.is_empty());
    }

    fn truncate_blocks(&mut self, from: usize) {
        for gone in self.blocks.drain(from.min(self.blocks.len())..) {
            self.body.remove(&gone.widget);
        }
    }
}

impl RenderedBlock {
    fn new(kind: BlockKind) -> Self {
        let text = label("answer");
        selectable(&text);
        text.set_hexpand(true);
        let widget = match &kind {
            BlockKind::Text => text.clone().upcast(),
            BlockKind::Item(mark, depth) => {
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                row.set_margin_start(*depth as i32 * 16);
                let symbol = label("mark");
                symbol.set_label(mark);
                symbol.set_valign(gtk4::Align::Start);
                row.append(&symbol);
                row.append(&text);
                row.upcast()
            }
            BlockKind::Code => {
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                row.add_css_class("code");
                let icons = has_icon_font(&row.pango_context());
                let (copy_label, done_label) = if icons { ("content_copy", "check") } else { ("Copy", "Copied") };
                let copy = gtk4::Button::builder().label(copy_label).focusable(false).build();
                if icons {
                    copy.add_css_class("icon");
                }
                copy.set_valign(gtk4::Align::Start);
                copy.set_tooltip_text(Some("Copy"));
                copy.connect_clicked(glib::clone!(
                    #[weak]
                    text,
                    move |b| {
                        b.clipboard().set_text(&text.text());
                        b.set_label(done_label);
                        glib::timeout_add_local_once(
                            Duration::from_millis(1600),
                            glib::clone!(
                                #[weak]
                                b,
                                move || b.set_label(copy_label)
                            ),
                        );
                    }
                ));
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
        Self {
            root,
            entries: RefCell::default(),
            theme: Cell::default(),
            spinner: RefCell::default(),
            on_choice: Rc::default(),
        }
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

    /// Starts a new entry. `symbol` is the prompt symbol of the mode it was entered in.
    pub fn begin(&self, symbol: &str, question: &str, raw: bool) {
        let mut entries = self.entries.borrow_mut();
        let frame = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        if !entries.is_empty() {
            frame.set_margin_top(14);
        }
        let asked = label("question");
        // Truncate long questions, which would push the answer out of view.
        let short: String = question.chars().take(300).collect();
        let dots = if short.len() < question.len() { "…" } else { "" };
        asked.set_label(&format!("{symbol} {short}{dots}"));
        let body = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        let spinner = label("spinner");
        spinner.set_label(SPINNER[0]);
        let footer = label("footer");
        footer.set_xalign(1.0);
        footer.set_visible(false);
        let choices = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        choices.set_visible(false);
        for w in [
            asked.upcast_ref::<gtk4::Widget>(),
            spinner.upcast_ref(),
            body.upcast_ref(),
            choices.upcast_ref(),
            footer.upcast_ref(),
        ] {
            frame.append(w);
        }
        body.set_visible(false);
        self.root.append(&frame);
        entries.push(Entry {
            frame,
            body,
            spinner,
            footer,
            choices,
            source: String::new(),
            raw,
            fading: Vec::new(),
            streaming: true,
            blocks: Vec::new(),
        });
        drop(entries);
        self.start_spinner();
    }

    pub fn push(&self, text: &str) {
        self.stop_spinner();
        self.with_last(|e, theme| {
            // Skip leading whitespace.
            let text = if e.source.is_empty() { text.trim_start() } else { text };
            if text.is_empty() {
                return;
            }
            let now = glib::monotonic_time();
            if !e.raw {
                e.fading.push((e.source.len(), now));
            }
            e.source.push_str(text);
            e.body.set_visible(true);
            e.update(theme, now);
        });
    }

    /// Discards the partial answer and shows the spinner again.
    pub fn restart(&self) {
        self.with_last(|e, theme| {
            e.source.clear();
            e.fading.clear();
            e.update(theme, glib::monotonic_time());
            e.body.set_visible(false);
        });
        self.start_spinner();
    }

    pub fn finish(&self, footer: &str) {
        self.stop_spinner();
        self.with_last(|e, theme| {
            e.streaming = false;
            e.update(theme, glib::monotonic_time());
            e.footer.set_label(footer);
            e.footer.set_visible(!footer.is_empty());
        });
    }

    pub fn connect_choice(&self, f: impl Fn(usize) + 'static) {
        let _ = self.on_choice.set(Box::new(f));
    }

    /// Replaces the answer of the last entry with a question and numbered options, each a name and a note.
    pub fn offer_choices(&self, question: &str, options: &[(&str, &str)], selected: usize) {
        self.stop_spinner();
        self.with_last(|e, theme| {
            while let Some(old) = e.choices.first_child() {
                e.choices.remove(&old);
            }
            for (i, (name, note)) in options.iter().enumerate() {
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                row.add_css_class("choice");
                let number = label("mark");
                number.set_label(&format!("{}.", i + 1));
                let text = label("answer");
                text.set_label(name);
                text.set_hexpand(true);
                let site = label("footer");
                site.set_label(note);
                for part in [&number, &text, &site] {
                    row.append(part);
                }
                let click = gtk4::GestureClick::new();
                let on_choice = self.on_choice.clone();
                click.connect_released(move |_, _, _, _| {
                    if let Some(f) = on_choice.get() {
                        f(i);
                    }
                });
                row.add_controller(click);
                e.choices.append(&row);
            }
            e.choices.set_visible(!options.is_empty());
            e.footer.set_visible(false);
            e.streaming = false;
            e.fading.clear();
            e.source = question.into();
            e.body.set_visible(!question.is_empty());
            e.update(theme, glib::monotonic_time());
        });
        self.select_choice(selected);
    }

    pub fn select_choice(&self, selected: usize) {
        self.with_last(|e, _| {
            let mut row = e.choices.first_child();
            let mut i = 0;
            while let Some(widget) = row {
                if i == selected {
                    widget.add_css_class("selected")
                } else {
                    widget.remove_css_class("selected")
                }
                row = widget.next_sibling();
                i += 1;
            }
        });
    }

    /// Removes the question and its options.
    pub fn end_choice(&self, footer: &str) {
        self.offer_choices("", &[], 0);
        self.finish(footer);
    }

    pub fn fail(&self, why: &str) {
        self.with_last(|e, _| {
            e.footer.set_xalign(0.0);
            e.footer.add_css_class("error");
        });
        self.finish(why);
    }

    fn with_last(&self, f: impl FnOnce(&mut Entry, &Theme)) {
        if let Some(e) = self.entries.borrow_mut().last_mut() {
            f(e, &self.theme.get());
        }
    }

    pub fn is_fading(&self) -> bool {
        self.entries.borrow().last().is_some_and(|e| !e.fading.is_empty())
    }

    /// Updates the fade-in for the current frame.
    pub fn fade(&self, now: i64) {
        if self.is_fading() {
            self.with_last(|e, theme| e.update(theme, now));
        }
    }

    pub fn last_answer(&self) -> Option<String> {
        self.entries.borrow().iter().rev().find(|e| !e.source.is_empty()).map(|e| e.source.clone())
    }

    /// All code blocks of the last answer.
    pub fn last_code(&self) -> Option<String> {
        let source = self.last_answer()?;
        let blocks = markdown::blocks(&source);
        let code: Vec<&str> = blocks
            .iter()
            .filter_map(|b| if let Block::Code(r) = b { Some(&source[r.clone()]) } else { None })
            .collect();
        (!code.is_empty()).then(|| code.join("\n\n"))
    }

    /// The text selected with the mouse.
    pub fn selection(&self) -> Option<String> {
        self.entries.borrow().iter().flat_map(|e| &e.blocks).find_map(|s| {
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
