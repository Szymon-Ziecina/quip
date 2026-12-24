//! The long-running side: owns the window, the socket and the colours.
use crate::card::{self, Card};
use crate::grab::Grabber;
use crate::ipc;
use crate::theme::Theme;
use glib::ControlFlow;
use gtk4::prelude::*;
use gtk4::{gdk, gio, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::io::{BufRead, BufReader, Read};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// A half-typed line is kept this long after hiding.
const KEEP_DRAFT: Duration = Duration::from_secs(600);

struct App {
    window: gtk4::Window,
    card: Card,
    main: glib::MainLoop,
    hidden_at: Cell<Instant>,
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
    let app = App::build();
    app.listen(listener);
    if show { app.show() } else { app.warm_up() }
    app.main.run();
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

        let app = Rc::new(Self {
            window,
            card,
            main: glib::MainLoop::new(None, false),
            hidden_at: Cell::new(Instant::now()),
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

    fn key(&self, key: gdk::Key, mods: gdk::ModifierType) -> glib::Propagation {
        match key {
            // One step back at a time: from a prefix to normal chat, then away.
            gdk::Key::Escape => {
                let prefixed = self.card.has_prefix();
                self.card.clear();
                if !prefixed {
                    self.hide();
                }
            }
            gdk::Key::BackSpace if self.card.drop_prefix() => {}
            // Nothing to send to yet. Shift + Enter still makes a new line.
            gdk::Key::Return | gdk::Key::KP_Enter if !mods.contains(gdk::ModifierType::SHIFT_MASK) => {}
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }

    fn show(self: &Rc<Self>) {
        if self.card.is_shown() {
            return;
        }
        let fresh = !self.window.is_visible();
        if fresh && self.hidden_at.get().elapsed() > KEEP_DRAFT {
            self.card.clear();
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
        if self.trace {
            self.trace_first_frame();
        }
    }

    fn hide(&self) {
        if !self.card.is_shown() {
            return;
        }
        // Typing goes back to the other program at once, not after the animation.
        self.window.set_keyboard_mode(KeyboardMode::None);
        if let Some(g) = self.grabber.borrow_mut().as_mut() {
            g.release();
        }
        self.hidden_at.set(Instant::now());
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
        if stream.set_nonblocking(true).is_err() {
            return;
        }
        let fd = stream.as_raw_fd();
        let mut reader = BufReader::new(stream);
        let mut line = Vec::new();
        let source = glib_unix::unix_fd_add_local(
            fd,
            glib::IOCondition::IN | glib::IOCondition::HUP,
            glib::clone!(#[weak(rename_to = app)] self, #[upgrade_or] ControlFlow::Break, move |_, _| {
                loop {
                    match reader.read_until(b'\n', &mut line) {
                        Ok(0) => {
                            app.events.take();
                            return ControlFlow::Break;
                        }
                        Ok(_) if line.ends_with(b"\n") => {
                            let opened = line.starts_with(b"openwindow>>");
                            line.clear();
                            if opened {
                                // hide() would remove this very source, so let go of it first.
                                app.events.take();
                                app.hide();
                                return ControlFlow::Break;
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                        _ => return ControlFlow::Continue, // the rest of the line is still to come
                    }
                }
            }),
        );
        if let Some(old) = self.events.replace(Some(source)) {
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
