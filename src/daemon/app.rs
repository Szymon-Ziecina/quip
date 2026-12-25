//! The long-running side: owns the window, the socket and the colours.
use crate::assistant::{self, Assistant, Event};
use crate::card::{self, Card};
use crate::grab::Grabber;
use crate::ipc;
use crate::lines;
use crate::prefix::Mode;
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

struct App {
    window: gtk4::Window,
    card: Card,
    main: glib::MainLoop,
    assistant: Rc<Assistant>,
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
    app.assistant.end();
    let _ = std::fs::remove_file(ipc::socket_path());
}

impl App {
    fn build() -> Rc<Self> {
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
            card,
            main: glib::MainLoop::new(None, false),
            assistant: {
                let me = me.clone();
                Assistant::new(move |event| {
                    if let Some(app) = me.upgrade() {
                        app.hear(event);
                    }
                })
            },
            asked_at: Cell::new(Instant::now()),
            held: RefCell::default(),
            stopped: Cell::new(false),
            forget: RefCell::default(),
            events: RefCell::default(),
            grabber: RefCell::new(gdk::Display::default().as_ref().and_then(Grabber::new)),
            trace: std::env::var_os("QUIP_TRACE").is_some(),
        });
        app.connect(provider);
        app
    }

    fn connect(self: &Rc<Self>, provider: gtk4::CssProvider) {
        let window = &self.window;
        self.card.on_gone(glib::clone!(#[weak] window, move || window.set_visible(false)));
        window.connect_map(glib::clone!(#[weak(rename_to = app)] self, move |_| app.card.refresh_input_region()));

        // A click somewhere else, another panel or the lock screen took the keyboard.
        window.connect_is_active_notify(glib::clone!(#[weak(rename_to = app)] self, move |w| {
            if !w.is_active() {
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
        let monitor = gio::File::for_path(Theme::path())
            .monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE);
        if let Ok(monitor) = monitor {
            let card = self.card.clone();
            monitor.connect_changed(move |_, _, _, _| {
                if let Some(theme) = Theme::load() {
                    provider.load_from_string(&card::css(&theme));
                    card.set_theme(theme);
                }
            });
            // The monitor stops when dropped, and it has to last as long as the process.
            std::mem::forget(monitor);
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
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }

    /// Esc, one thing at a time: leave a prefix, stop the answer, back to a single line, away.
    fn step_back(self: &Rc<Self>) {
        if self.card.has_prefix() {
            self.card.clear();
        } else if self.assistant.is_busy() {
            self.stopped.set(true);
            self.assistant.stop();
        } else if self.card.has_content() {
            self.card.collapse();
        } else {
            self.card.clear();
            self.hide();
        }
    }

    fn enter(self: &Rc<Self>) {
        let (mode, text) = self.card.typed();
        let text = text.trim();
        // One question at a time. What is typed meanwhile stays in the input.
        if text.is_empty() || self.assistant.is_busy() {
            return;
        }
        match mode {
            Mode::Ask => {
                // `\/` asks about something that starts with a prefix.
                let bare = text.strip_prefix('\\').filter(|t| t.starts_with(|c| Mode::from_prefix(c).is_some()));
                let question = bare.unwrap_or(text);
                self.begin(mode, question);
                self.stopped.set(false);
                self.held.replace(Some(String::new()));
                self.asked_at.set(Instant::now());
                self.assistant.ask(question);
            }
            Mode::Search => {
                if let Some(visit) = web::from_typed(text) {
                    self.begin(mode, text);
                    self.go(visit);
                }
            }
            Mode::Laptop | Mode::Quip | Mode::Calc | Mode::Shell => {
                self.begin(mode, text);
                self.card.transcript().finish("Not built yet: these come in the next step.");
                self.card.content_changed(false);
            }
        }
    }

    fn begin(&self, mode: Mode, text: &str) {
        self.card.transcript().begin(mode.sign(), text);
        self.card.clear();
        self.card.content_changed(true);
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
            Event::Done => {
                let held = self.held.take().unwrap_or_default();
                let stopped = self.stopped.get();
                if !stopped
                    && let Some(visit) = web::from_reply(held.trim().lines().next().unwrap_or(""))
                {
                    self.go(visit);
                    return;
                }
                transcript.push(&held);
                let what = if stopped { "stopped" } else { assistant::MODEL };
                transcript.finish(&format!("{seconds:.1}s · {what}"));
            }
            Event::Failed(why) => {
                transcript.push(&self.held.take().unwrap_or_default());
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
        self.card.flash();
        glib::timeout_add_local_once(
            LINGER,
            glib::clone!(#[weak(rename_to = app)] self, move || {
                // Not if the person has already started on something else.
                if !app.assistant.is_busy() && app.card.typed().1.is_empty() {
                    app.hide();
                    let card = app.card.clone();
                    glib::timeout_add_local_once(Duration::from_millis(250), move || {
                        if !card.is_shown() {
                            card.collapse();
                        }
                    });
                }
            }),
        );
    }

    fn prepare(&self) {
        // A failure is reported when there is a question to answer.
        let _ = self.assistant.prepare();
    }

    fn new_conversation(&self) {
        self.assistant.reset();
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
        self.window.set_keyboard_mode(KeyboardMode::Exclusive);
        self.card.show_card(fresh);
        if fresh {
            self.window.set_visible(true);
        }
        if let Some(g) = self.grabber.borrow_mut().as_mut() {
            g.hold(&self.window);
        }
        self.follow_windows();
        self.prepare();
        if self.trace {
            self.trace_first_frame();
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
