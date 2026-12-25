//! The long-running side: owns the window, the socket and the colours.
use crate::assistant::{Assistant, Event, Kind};
use crate::card::{self, Card};
use crate::grab::Grabber;
use crate::commands::World;
use crate::config;
use crate::history;
use crate::ipc;
use crate::lines;
use crate::prefix::Mode;
use crate::shell::Shell;
use crate::theme::Theme;
use crate::web::{self, Visit};
use glib::ControlFlow;
use gtk4::prelude::*;
use gtk4::{gdk, gio, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// After this long without use the conversation is forgotten, together with a half-typed line.
const FORGET: Duration = Duration::from_secs(600);
/// How long the note about an opened page stays.
const LINGER: Duration = Duration::from_millis(900);

#[path = "act.rs"]
mod act;

/// A question for the assistant.
#[derive(Clone)]
struct Ask {
    mode: Mode,
    /// As it stands in the card.
    shown: String,
    prompt: String,
    kind: Kind,
    /// Whether the reply may open a page. Not when it is about text from elsewhere, which could ask for that.
    actions: bool,
}

struct Turn {
    question: String,
    answer: String,
    /// The main process was there. If not, it is told with the next question.
    heard: bool,
}

struct App {
    window: gtk4::Window,
    style: gtk4::CssProvider,
    /// A mistake in the settings file that hasn't been shown yet.
    complaint: RefCell<Option<String>>,
    card: Card,
    main: glib::MainLoop,
    assistant: Rc<Assistant>,
    /// For a single `:web` or `:deep` question.
    other: RefCell<Option<Rc<Assistant>>>,
    talk: RefCell<Vec<Turn>>,
    last_ask: RefCell<Option<Ask>>,
    world: RefCell<World>,
    /// Place in the history while leafing through it.
    leafing: Cell<Option<usize>>,
    /// What was typed but not sent when the bar last closed. Up brings it back.
    draft: RefCell<Option<String>>,
    /// The line that waits for a second Enter.
    confirm: RefCell<Option<String>>,
    /// Counts edits, so that a slow calculation can tell it is outdated.
    edits: Cell<u64>,
    /// A laptop command is running.
    working: Cell<bool>,
    shell: RefCell<Option<Rc<Shell>>>,
    output: RefCell<String>,
    asked_at: Cell<Instant>,
    /// The start of a reply that may turn out to be an action. Not on screen until that is clear.
    held: RefCell<Option<String>>,
    stopped: Cell<bool>,
    forget: RefCell<Option<glib::SourceId>>,
    /// Hyprland's events, followed only while the bar is open.
    events: RefCell<Option<glib::SourceId>>,
    grabber: RefCell<Option<Grabber>>,
    trace: bool,
}

pub fn run(show: bool) {
    // One daemon per session. The lock is held until this process ends.
    let lock = std::fs::File::create(ipc::runtime_dir().join("quip.lock")).expect("cannot create the lock file");
    if lock.try_lock().is_err() {
        if show {
            ipc::send("show");
        }
        return;
    }
    let _ = std::fs::remove_file(ipc::socket_path());
    let listener = UnixListener::bind(ipc::socket_path()).expect("cannot open the socket");
    listener.set_nonblocking(true).expect("cannot use the socket");

    if let Err(e) = gtk4::init() {
        eprintln!("quip: no display: {e}");
        std::process::exit(1);
    }
    // No sound for "nothing left to delete".
    if let Some(settings) = gtk4::Settings::default() {
        settings.set_gtk_error_bell(false);
    }
    let app = App::build();
    app.listen(listener);
    if show { app.show() } else { app.warm_up() }
    app.main.run();
    app.new_conversation();
    app.assistant.end();
    let _ = std::fs::remove_file(ipc::socket_path());
}

fn watch_file(path: std::path::PathBuf, changed: impl Fn() + 'static) {
    let file = gio::File::for_path(path);
    if let Ok(monitor) = file.monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE) {
        monitor.connect_changed(move |_, _, _, _| changed());
        // The monitor stops when dropped, and it has to last as long as the process.
        std::mem::forget(monitor);
    }
}

impl App {
    fn build() -> Rc<Self> {
        let complaint = config::load().err();
        let theme = Theme::load().unwrap_or_default();
        let provider = gtk4::CssProvider::new();
        provider.load_from_string(&card::css(&theme));
        gtk4::style_context_add_provider_for_display(
            &gdk::Display::default().expect("no display"),
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_USER + 1, // above ~/.config/gtk-4.0/gtk.css
        );

        let card = Card::new();
        card.set_theme(theme);
        let window = gtk4::Window::builder().child(&card).decorated(false).resizable(false).build();
        window.set_css_classes(&["quip"]);
        window.init_layer_shell();
        window.set_namespace(Some("quip"));
        window.set_layer(Layer::Overlay);
        window.set_anchor(Edge::Right, true);
        window.set_anchor(Edge::Bottom, true);
        window.set_exclusive_zone(-1); // measure from the screen edge, not from Caelestia's frame

        let app = Rc::new_cyclic(|me: &std::rc::Weak<Self>| Self {
            window,
            style: provider,
            complaint: RefCell::new(complaint),
            card,
            main: glib::MainLoop::new(None, false),
            assistant: Self::assistant(me, Kind::Normal),
            other: RefCell::default(),
            talk: RefCell::default(),
            last_ask: RefCell::default(),
            world: RefCell::new(World { history: history::load(), ..World::default() }),
            leafing: Cell::default(),
            draft: RefCell::default(),
            confirm: RefCell::default(),
            edits: Cell::default(),
            working: Cell::default(),
            shell: RefCell::default(),
            output: RefCell::default(),
            asked_at: Cell::new(Instant::now()),
            held: RefCell::default(),
            stopped: Cell::new(false),
            forget: RefCell::default(),
            events: RefCell::default(),
            grabber: RefCell::new(gdk::Display::default().as_ref().and_then(Grabber::new)),
            trace: std::env::var_os("QUIP_TRACE").is_some(),
        });
        app.connect();
        app
    }

    fn assistant(me: &std::rc::Weak<Self>, kind: Kind) -> Rc<Assistant> {
        let me = me.clone();
        Assistant::new(kind, move |event| {
            if let Some(app) = me.upgrade() {
                app.hear(event);
            }
        })
    }

    fn connect(self: &Rc<Self>) {
        let window = &self.window;
        self.card.on_gone(glib::clone!(#[weak(rename_to = app)] self, move || {
            app.window.set_visible(false);
            app.away();
        }));
        self.card.on_edit(glib::clone!(#[weak(rename_to = app)] self, move || app.edited()));
        self.card.on_pick(glib::clone!(#[weak(rename_to = app)] self, move || app.enter()));
        window.connect_map(glib::clone!(#[weak(rename_to = app)] self, move |_| app.card.refresh_input_region()));

        // A click somewhere else, another panel or the lock screen took the keyboard.
        window.connect_is_active_notify(glib::clone!(#[weak(rename_to = app)] self, move |w| {
            if !w.is_active() && !app.card.is_pinned() {
                app.hide();
            }
        }));

        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = app)] self,
            #[upgrade_or] glib::Propagation::Proceed,
            move |_, key, _, mods| app.key(key, mods)
        ));
        window.add_controller(keys);

        // New wallpaper, new colours.
        watch_file(Theme::path(), glib::clone!(#[weak(rename_to = app)] self, move || {
            if let Some(theme) = Theme::load() {
                app.style.load_from_string(&card::css(&theme));
                app.card.set_theme(theme);
            }
        }));
        let _ = std::fs::create_dir_all(config::path().parent().expect("has a folder"));
        watch_file(config::path(), glib::clone!(#[weak(rename_to = app)] self, move || {
            let was = config::get();
            app.complaint.replace(config::load().err());
            if was != config::get() {
                app.apply_settings();
            }
        }));
    }

    fn apply_settings(self: &Rc<Self>) {
        self.style.load_from_string(&card::css(&Theme::load().unwrap_or_default()));
        self.card.restyle();
        // The assistant is told about settings when it starts.
        if !self.assistant.is_busy() {
            self.assistant.end();
            if self.card.is_shown() {
                self.prepare();
            }
            self.talk.borrow_mut().iter_mut().for_each(|t| t.heard = false);
        }
    }

    fn key(self: &Rc<Self>, key: gdk::Key, mods: gdk::ModifierType) -> glib::Propagation {
        let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK);
        let shift = mods.contains(gdk::ModifierType::SHIFT_MASK);
        self.card.focus_input();
        match key {
            gdk::Key::Escape => self.step_back(),
            gdk::Key::BackSpace if self.card.drop_prefix() => {}
            gdk::Key::Return | gdk::Key::KP_Enter if !shift => self.enter(),
            gdk::Key::Page_Up => self.card.page(-0.8),
            gdk::Key::Page_Down => self.card.page(0.8),
            gdk::Key::l if ctrl => {
                self.new_conversation();
                self.prepare();
            }
            gdk::Key::c if ctrl && !self.card.input_has_selection() => {
                let t = self.card.transcript();
                if let Some(text) = t.selection().or_else(|| t.last_answer()) {
                    self.window.clipboard().set_text(&text);
                }
            }
            gdk::Key::Tab | gdk::Key::ISO_Left_Tab => {
                if let Some(row) = self.card.picked().filter(|r| !r.alert) {
                    self.complete(&row);
                }
            }
            gdk::Key::Up | gdk::Key::Down => {
                let up = key == gdk::Key::Up;
                if self.leafing.get().is_none() && self.card.is_listing() {
                    self.card.pick_by(if up { 1 } else { -1 });
                    self.show_ghost();
                } else if self.leafing.get().is_some() || self.card.typed().1.is_empty() {
                    self.leaf(up);
                } else {
                    return glib::Propagation::Proceed;
                }
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }

    /// Esc, one thing at a time: leave a prefix, stop the answer, back to a single line, away.
    fn step_back(self: &Rc<Self>) {
        if self.card.has_prefix() {
            self.card.clear();
        } else if self.is_busy() {
            self.stop();
        } else if self.card.has_content() {
            self.card.collapse();
        } else {
            self.card.clear();
            self.hide();
        }
    }

    /// News from the assistant.
    fn hear(self: &Rc<Self>, event: Event) {
        let transcript = self.card.transcript();
        let seconds = self.asked_at.get().elapsed().as_secs_f32();
        match event {
            Event::Text(text) => {
                let ready = match self.held.take() {
                    None => Some(text),
                    Some(held) => {
                        let all = held + &text;
                        // Hold back "@..." so that it never flashes on screen.
                        if all.trim_start().is_empty() || all.trim_start().starts_with('@') {
                            self.held.replace(Some(all));
                            None
                        } else {
                            Some(all)
                        }
                    }
                };
                if let Some(text) = ready {
                    transcript.push(&text);
                }
            }
            Event::Searching => transcript.restart(),
            Event::Done => {
                let held = self.held.take().unwrap_or_default();
                let stopped = self.stopped.get();
                let kind = self.other.take().map_or(Kind::Normal, |o| o.kind);
                if !stopped && let Some(changes) = config::from_reply(&held) {
                    self.change_settings(&changes);
                    return;
                }
                if !stopped
                    && let Some(visit) = web::from_reply(held.trim().lines().next().unwrap_or(""))
                {
                    self.go(visit);
                    return;
                }
                transcript.push(&held);
                let what = match (stopped, kind == Kind::Web) {
                    (true, _) => "stopped".into(),
                    (_, true) => format!("{}, web", kind.model()),
                    _ => kind.model(),
                };
                transcript.finish(&format!("{seconds:.1}s · {what}"));
                self.remember(kind);
            }
            Event::Failed(why) => {
                transcript.push(&self.held.take().unwrap_or_default());
                self.other.take();
                transcript.fail(&why);
            }
        }
        self.card.content_changed(false);
    }

    /// Open a page, say so, and leave.
    fn go(self: &Rc<Self>, visit: Visit) {
        // Let go of the keyboard first, so that the browser can take it.
        if !web::open(&visit.url) {
            self.card.transcript().fail("Can't open the browser (xdg-open didn't start).");
            self.card.content_changed(false);
            return;
        }
        self.card.transcript().finish(&format!("↗ {}", visit.label));
        self.card.content_changed(false);
        self.leave();
    }

    /// Done here: go away in a moment, unless the person has already started on something else.
    fn leave(self: &Rc<Self>) {
        self.card.flash();
        glib::timeout_add_local_once(
            LINGER,
            glib::clone!(#[weak(rename_to = app)] self, move || {
                if !app.is_busy() && app.card.typed().1.is_empty() && !app.card.has_prefix() && !app.card.is_pinned() {
                    app.hide();
                }
            }),
        );
    }

    fn prepare(&self) {
        // A failure is reported when there is a question to answer.
        let _ = self.assistant.prepare();
    }

    fn new_conversation(&self) {
        if self.assistant.is_busy() || !self.talk.borrow().is_empty() {
            self.assistant.reset();
        }
        if let Some(other) = self.other.take() {
            other.reset();
        }
        let shell = self.shell.borrow().clone();
        if let Some(shell) = shell {
            shell.stop("stopped");
        }
        self.talk.take();
        self.held.take();
        self.card.transcript().clear();
        self.card.content_changed(false);
    }

    fn show(self: &Rc<Self>) {
        if self.card.is_shown() {
            return;
        }
        let fresh = !self.window.is_visible();
        if let Some(id) = self.forget.take() {
            id.remove();
        }
        self.take_keyboard();
        self.card.show_card(fresh);
        if fresh {
            self.window.set_visible(true);
        }
        self.hold_focus();
        if let Some(why) = self.complaint.take() {
            self.card.transcript().begin(Mode::Quip.sign(), "config", false);
            self.card.transcript().fail(&why);
            self.card.content_changed(true);
        }
        self.follow_windows();
        self.prepare();
        self.world.borrow_mut().apps.clear(); // looked up again when needed: something may have been installed
        if self.trace {
            self.trace_first_frame();
        }
    }

    fn take_keyboard(&self) {
        let mode = if self.card.is_pinned() { KeyboardMode::OnDemand } else { KeyboardMode::Exclusive };
        self.window.set_keyboard_mode(mode);
    }

    fn hold_focus(&self) {
        if let Some(g) = self.grabber.borrow_mut().as_mut() {
            if self.card.is_pinned() { g.release() } else { g.hold(&self.window) }
        }
    }

    /// Pinned: other windows can be used while the card stays.
    fn set_pinned(&self, on: bool) {
        if on == self.card.is_pinned() {
            return;
        }
        self.card.set_pinned(on);
        if self.card.is_shown() {
            self.take_keyboard();
            self.hold_focus();
        }
    }

    fn hide(self: &Rc<Self>) {
        if !self.card.is_shown() {
            return;
        }
        // Typing goes back to the other program at once, not after the animation.
        self.window.set_keyboard_mode(KeyboardMode::None);
        if let Some(g) = self.grabber.borrow_mut().as_mut() {
            g.release();
        }
        let forget = glib::clone!(#[weak(rename_to = app)] self, move || {
            app.forget.take();
            app.card.clear();
            app.new_conversation();
        });
        self.forget.replace(Some(glib::timeout_add_local_once(FORGET, forget)));
        if let Some(id) = self.events.take() {
            id.remove();
        }
        self.card.hide_card();
    }

    /// Off the screen. The next opening starts afresh, unless an answer is still on its way.
    fn away(self: &Rc<Self>) {
        self.set_pinned(false);
        let (mode, text) = self.card.typed();
        if !text.trim().is_empty() {
            self.draft.replace(Some(mode.join(&text)));
        }
        self.card.clear();
        if !self.is_busy() && !config::get().keep_chat {
            self.new_conversation();
            self.card.collapse();
        }
    }

    /// Show the empty, invisible surface once, so that the first real key press doesn't pay for the start-up work.
    fn warm_up(self: &Rc<Self>) {
        self.window.set_keyboard_mode(KeyboardMode::None);
        self.window.set_visible(true);
        glib::timeout_add_local_once(
            Duration::from_millis(300),
            glib::clone!(#[weak(rename_to = app)] self, move || {
                if !app.card.is_shown() {
                    app.window.set_visible(false);
                }
            }),
        );
    }

    /// Hide when a new window opens.
    fn follow_windows(self: &Rc<Self>) {
        let Some(id) = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE") else { return };
        let path = ipc::runtime_dir().join("hypr").join(id).join(".socket2.sock");
        let Ok(stream) = UnixStream::connect(path) else { return };
        let source = lines::follow(
            stream,
            glib::clone!(#[weak(rename_to = app)] self, #[upgrade_or] ControlFlow::Break, move |line| {
                match line {
                    Some(line) if !line.starts_with("openwindow>>") => ControlFlow::Continue,
                    Some(_) if app.card.is_pinned() => ControlFlow::Continue,
                    Some(_) => {
                        // hide() would remove this very source, so let go of it first.
                        app.events.take();
                        app.hide();
                        ControlFlow::Break
                    }
                    None => {
                        app.events.take();
                        ControlFlow::Break
                    }
                }
            }),
        );
        if let Some(old) = self.events.replace(source) {
            old.remove();
        }
    }

    fn listen(self: &Rc<Self>, listener: UnixListener) {
        let app = self.clone();
        glib_unix::unix_fd_add_local(listener.as_raw_fd(), glib::IOCondition::IN, move |_, _| {
            while let Ok((stream, _)) = listener.accept() {
                let mut word = String::new();
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
                let _ = stream.take(64).read_to_string(&mut word);
                match word.trim() {
                    "toggle" if app.card.is_shown() => app.hide(),
                    "toggle" | "show" => app.show(),
                    "hide" => app.hide(),
                    "quit" => app.main.quit(),
                    _ => {}
                }
            }
            ControlFlow::Continue
        });
    }

    fn trace_first_frame(&self) {
        let asked = glib::monotonic_time();
        let Some(clock) = self.window.frame_clock() else { return };
        let frames = Rc::new(Cell::new(0));
        let id = Rc::new(RefCell::new(None));
        let own = id.clone();
        id.replace(Some(clock.connect_after_paint(move |clock| {
            frames.set(frames.get() + 1);
            let painted = (glib::monotonic_time() - asked) as f64 / 1000.0;
            eprintln!("frame {}: painted {painted:.1} ms after the request", frames.get());
            if frames.get() == 60 && let Some(id) = own.take() {
                clock.disconnect(id);
            }
        })));
    }
}
