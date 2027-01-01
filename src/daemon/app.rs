//! Application state, window management and event handling.
use crate::assistant::{Assistant, Event, Profile};
use crate::card::{self, Card};
use crate::commands::Context;
use crate::config;
use crate::focus_grab::FocusGrab;
use crate::help;
use crate::history;
use crate::hotkey;
use crate::ipc;
use crate::line_reader;
use crate::mode::Mode;
use crate::shell::Shell;
use crate::theme::Theme;
use crate::web::{self, Link, Target};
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

/// How long a hidden conversation is kept.
const CONVERSATION_TIMEOUT: Duration = Duration::from_secs(600);
/// How long a successful result stays visible before the bar hides.
const HIDE_DELAY: Duration = Duration::from_millis(900);

mod actions;

/// A question for the assistant.
#[derive(Clone)]
struct Request {
    mode: Mode,
    /// The question as displayed in the card.
    display_text: String,
    prompt: String,
    profile: Profile,
    /// Whether the reply may trigger actions such as opening a page. Must be `false` for prompts that contain
    /// untrusted text, which could otherwise inject one.
    allow_actions: bool,
}

/// One question and its answer.
struct Turn {
    question: String,
    answer: String,
    /// Whether the main assistant process has seen this turn. If not, it is included with the next question.
    known_to_assistant: bool,
}

/// See `App::engine_choice`.
struct EngineChoice {
    /// What to search for afterwards.
    words: String,
    /// Position in the list.
    selected: usize,
    /// Whether the address of an unlisted one is being typed.
    is_custom: bool,
}

struct App {
    window: gtk4::Window,
    css_provider: gtk4::CssProvider,
    /// A configuration error that hasn't been shown yet.
    config_error: RefCell<Option<String>>,
    card: Card,
    main_loop: glib::MainLoop,
    assistant: Rc<Assistant>,
    /// Handles a single `:web` or `:deep` question.
    secondary_assistant: RefCell<Option<Rc<Assistant>>>,
    conversation: RefCell<Vec<Turn>>,
    /// Who the conversation is with.
    conversation_recipient: RefCell<String>,
    last_request: RefCell<Option<Request>>,
    context: RefCell<Context>,
    /// Current position while browsing the history.
    history_position: Cell<Option<usize>>,
    /// Unsent input from the last time the bar was open. Restored with Up.
    draft: RefCell<Option<String>>,
    /// The command waiting for a second Enter.
    pending_confirmation: RefCell<Option<String>>,
    /// A search that waits for the user to choose the default search engine.
    engine_choice: RefCell<Option<EngineChoice>>,
    /// Incremented on every edit, so that outdated asynchronous results can be discarded.
    input_revision: Cell<u64>,
    /// Whether a system command is running.
    command_running: Cell<bool>,
    shell: RefCell<Option<Rc<Shell>>>,
    shell_output: RefCell<String>,
    request_started: Cell<Instant>,
    /// The beginning of a reply that may turn out to be an action. Not displayed until that is known.
    pending_reply: RefCell<Option<String>>,
    stopped: Cell<bool>,
    expiry_timer: RefCell<Option<glib::SourceId>>,
    focus_grab: RefCell<Option<FocusGrab>>,
    trace: bool,
}

pub fn run(show: bool) {
    // Only one daemon per session. The lock is held until the process exits.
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
    // Disable the error bell, for example on Backspace in an empty input.
    if let Some(settings) = gtk4::Settings::default() {
        settings.set_gtk_error_bell(false);
    }
    let app = App::build();
    app.listen(listener);
    if show {
        app.show()
    } else {
        app.warm_up()
    }
    app.main_loop.run();
    app.new_conversation();
    app.assistant.shutdown();
    let _ = std::fs::remove_file(ipc::socket_path());
}

/// Calls `changed` whenever the file is modified, for the lifetime of the process.
fn watch_file(path: std::path::PathBuf, changed: impl Fn() + 'static) {
    let file = gio::File::for_path(path);
    if let Ok(monitor) = file.monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE) {
        monitor.connect_changed(move |_, _, _, _| changed());
        // Dropping the monitor would stop it.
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
            gtk4::STYLE_PROVIDER_PRIORITY_USER + 1, // override the user's gtk.css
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
        window.set_exclusive_zone(-1); // position relative to the screen edge, ignoring other panels

        let app = Rc::new_cyclic(|me: &std::rc::Weak<Self>| Self {
            window,
            css_provider: provider,
            config_error: RefCell::new(complaint),
            card,
            main_loop: glib::MainLoop::new(None, false),
            assistant: Self::assistant(me, Profile::Normal),
            secondary_assistant: RefCell::default(),
            conversation: RefCell::default(),
            conversation_recipient: RefCell::new(config::get().recipient()),
            last_request: RefCell::default(),
            context: RefCell::new(Context { history: history::load(), ..Context::default() }),
            history_position: Cell::default(),
            draft: RefCell::default(),
            pending_confirmation: RefCell::default(),
            engine_choice: RefCell::default(),
            input_revision: Cell::default(),
            command_running: Cell::default(),
            shell: RefCell::default(),
            shell_output: RefCell::default(),
            request_started: Cell::new(Instant::now()),
            pending_reply: RefCell::default(),
            stopped: Cell::new(false),
            expiry_timer: RefCell::default(),
            focus_grab: RefCell::new(gdk::Display::default().as_ref().and_then(FocusGrab::new)),
            trace: std::env::var_os("QUIP_TRACE").is_some(),
        });
        app.connect_signals();
        app.watch_hyprland();
        if let Err(why) = hotkey::apply(&config::get().key) {
            eprintln!("quip: {why}");
        }
        app
    }

    fn assistant(me: &std::rc::Weak<Self>, profile: Profile) -> Rc<Assistant> {
        let me = me.clone();
        Assistant::new(profile, move |event| {
            if let Some(app) = me.upgrade() {
                app.handle_assistant_event(event);
            }
        })
    }

    fn connect_signals(self: &Rc<Self>) {
        let window = &self.window;
        self.card.connect_hidden(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move || {
                app.window.set_visible(false);
                app.on_hidden();
            }
        ));
        self.card.connect_input_changed(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move || app.on_input_changed()
        ));
        self.card.connect_row_activated(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move || app.submit()
        ));
        self.card.transcript().connect_choice(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |i| app.choose_engine(Some(i))
        ));
        window.connect_map(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |_| app.card.refresh_input_region()
        ));

        // Hide when the focus moves elsewhere: an outside click, another panel or the lock screen.
        window.connect_is_active_notify(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |w| {
                if !w.is_active() && !app.card.is_pinned() {
                    app.hide();
                }
            }
        ));

        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = app)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, mods| app.on_key_pressed(key, mods)
        ));
        window.add_controller(keys);

        watch_file(
            Theme::path(),
            glib::clone!(
                #[weak(rename_to = app)]
                self,
                move || {
                    if let Some(theme) = Theme::load() {
                        app.css_provider.load_from_string(&card::css(&theme));
                        app.card.set_theme(theme);
                    }
                }
            ),
        );
        let _ = std::fs::create_dir_all(config::path().parent().expect("has a folder"));
        watch_file(
            config::path(),
            glib::clone!(
                #[weak(rename_to = app)]
                self,
                move || {
                    let was = config::get();
                    app.config_error.replace(config::load().err());
                    let now = config::get();
                    if was != now {
                        app.apply_settings();
                    }
                    if was.recipient() != now.recipient() && !app.is_busy() {
                        // The next AI must not receive what was said to the previous one.
                        app.new_conversation();
                    }
                    if was.key != now.key
                        && let Err(why) = hotkey::apply(&now.key)
                    {
                        app.config_error.replace(Some(why));
                    }
                }
            ),
        );
    }

    /// Applies the current configuration to the running window and assistant.
    fn apply_settings(self: &Rc<Self>) {
        self.css_provider.load_from_string(&card::css(&Theme::load().unwrap_or_default()));
        self.card.apply_config();
        // The settings are part of the system prompt, so the assistant has to be restarted.
        if !self.assistant.is_busy() {
            self.assistant.shutdown();
            if self.card.is_shown() {
                self.prepare();
            }
            self.conversation.borrow_mut().iter_mut().for_each(|t| t.known_to_assistant = false);
        }
    }

    fn on_key_pressed(self: &Rc<Self>, key: gdk::Key, mods: gdk::ModifierType) -> glib::Propagation {
        let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK);
        let shift = mods.contains(gdk::ModifierType::SHIFT_MASK);
        self.card.focus_input();
        match key {
            gdk::Key::Escape => self.step_back(),
            gdk::Key::BackSpace if self.card.leave_mode() => {}
            gdk::Key::Return | gdk::Key::KP_Enter if !shift => self.submit(),
            gdk::Key::Page_Up => self.card.scroll_pages(-0.8),
            gdk::Key::Page_Down => self.card.scroll_pages(0.8),
            gdk::Key::l if ctrl => {
                if self.engine_choice.borrow().is_some() {
                    self.card.clear();
                }
                self.new_conversation();
                self.prepare();
            }
            gdk::Key::c if ctrl && !self.card.input_has_selection() => {
                let t = self.card.transcript();
                if let Some(text) = t.selection().or_else(|| t.last_answer()) {
                    self.window.clipboard().set_text(&text);
                }
            }
            gdk::Key::Up | gdk::Key::Down | gdk::Key::Tab if self.engine_choice.borrow().is_some() => match key {
                gdk::Key::Up => self.move_engine_choice(-1),
                _ => self.move_engine_choice(1),
            },
            gdk::Key::Tab | gdk::Key::ISO_Left_Tab => {
                if let Some(row) = self.card.selected_row().filter(|r| !r.is_warning) {
                    self.complete(&row);
                }
            }
            gdk::Key::Up | gdk::Key::Down => {
                let up = key == gdk::Key::Up;
                if self.history_position.get().is_none() && self.card.is_list_open() {
                    self.card.move_selection(if up { 1 } else { -1 });
                    self.update_completion();
                } else if self.history_position.get().is_some() || self.card.input().1.is_empty() {
                    self.browse_history(up);
                } else {
                    return glib::Propagation::Proceed;
                }
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }

    /// Handles Escape, one step at a time: leave the mode, stop the answer, collapse the card, hide the bar.
    fn step_back(self: &Rc<Self>) {
        if self.card.has_mode() {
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

    fn handle_assistant_event(self: &Rc<Self>, event: Event) {
        let transcript = self.card.transcript();
        let seconds = self.request_started.get().elapsed().as_secs_f32();
        match event {
            Event::Text(text) => {
                let ready = match self.pending_reply.take() {
                    None => Some(text),
                    Some(held) => {
                        let all = held + &text;
                        // Hold back replies starting with "@": they are actions, not text.
                        if all.trim_start().is_empty() || all.trim_start().starts_with('@') {
                            self.pending_reply.replace(Some(all));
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
                let held = self.pending_reply.take().unwrap_or_default();
                let stopped = self.stopped.get();
                let assistant = self.secondary_assistant.take().unwrap_or_else(|| self.assistant.clone());
                let profile = assistant.profile;
                if !stopped && let Some(changes) = config::from_reply(&held) {
                    self.change_settings(&changes);
                    return;
                }
                if !stopped && let Some(target) = web::from_reply(held.trim().lines().next().unwrap_or("")) {
                    self.go_to(target);
                    return;
                }
                transcript.push(&held);
                let what = match (stopped, profile == Profile::Web) {
                    (true, _) => "stopped".into(),
                    (_, true) => format!("{}, web", assistant.model()),
                    _ => assistant.model(),
                };
                transcript.finish(&format!("{seconds:.1}s · {what}"));
                self.record_turn(profile);
            }
            Event::Failed(why) => {
                transcript.push(&self.pending_reply.take().unwrap_or_default());
                self.secondary_assistant.take();
                transcript.fail(&why);
            }
        }
        self.card.content_changed(false);
    }

    /// Opens a link in the browser and hides the bar.
    fn open_link(self: &Rc<Self>, link: Link) {
        if !web::open(&link.url) {
            self.card.transcript().fail("Can't open the browser (xdg-open didn't start).");
            self.card.content_changed(false);
            return;
        }
        self.card.transcript().finish(&format!("↗ {}", link.label));
        self.card.content_changed(false);
        self.hide_after_delay();
    }

    /// Hides the bar after a short delay, unless the user has started typing again.
    fn hide_after_delay(self: &Rc<Self>) {
        self.card.flash();
        glib::timeout_add_local_once(
            HIDE_DELAY,
            glib::clone!(
                #[weak(rename_to = app)]
                self,
                move || {
                    if !app.is_busy() && app.card.input().1.is_empty() && !app.card.has_mode() && !app.card.is_pinned()
                    {
                        app.hide();
                    }
                }
            ),
        );
    }

    fn prepare(&self) {
        // Errors are reported when a question is asked.
        let _ = self.assistant.start();
    }

    fn new_conversation(&self) {
        if self.assistant.is_busy() || !self.conversation.borrow().is_empty() {
            self.assistant.reset();
        }
        if let Some(other) = self.secondary_assistant.take() {
            other.reset();
        }
        let shell = self.shell.borrow().clone();
        if let Some(shell) = shell {
            shell.stop("stopped");
        }
        self.conversation.take();
        self.pending_reply.take();
        self.card.transcript().clear();
        self.card.content_changed(false);
    }

    fn show(self: &Rc<Self>) {
        if self.card.is_shown() {
            return;
        }
        let newly_mapped = !self.window.is_visible();
        if let Some(id) = self.expiry_timer.take() {
            id.remove();
        }
        self.update_keyboard_mode();
        self.card.show_card(newly_mapped);
        if newly_mapped {
            self.window.set_visible(true);
        }
        self.update_focus_grab();
        if let Some(why) = self.config_error.take() {
            self.card.transcript().begin(Mode::Control.symbol(), "config", false);
            self.card.transcript().fail(&why);
            self.card.content_changed(true);
        } else if let Some(instructions) = help::setup_instructions()
            && self.card.transcript().last_answer().is_none()
        {
            self.show_instructions("setup", &instructions);
        }
        self.prepare();
        self.context.borrow_mut().apps.clear(); // refreshed on demand, in case apps were installed
        if self.trace {
            self.trace_first_frame();
        }
    }

    fn update_keyboard_mode(&self) {
        let mode = if self.card.is_pinned() { KeyboardMode::OnDemand } else { KeyboardMode::Exclusive };
        self.window.set_keyboard_mode(mode);
    }

    fn update_focus_grab(&self) {
        if let Some(grab) = self.focus_grab.borrow_mut().as_mut() {
            if self.card.is_pinned() { grab.release() } else { grab.acquire(&self.window) }
        }
    }

    /// A pinned bar stays open while other windows are used.
    fn set_pinned(&self, on: bool) {
        if on == self.card.is_pinned() {
            return;
        }
        self.card.set_pinned(on);
        if self.card.is_shown() {
            self.update_keyboard_mode();
            self.update_focus_grab();
        }
    }

    fn hide(self: &Rc<Self>) {
        if !self.card.is_shown() {
            return;
        }
        // Return the keyboard focus immediately instead of after the animation.
        self.window.set_keyboard_mode(KeyboardMode::None);
        if let Some(grab) = self.focus_grab.borrow_mut().as_mut() {
            grab.release();
        }
        let forget = glib::clone!(
            #[weak(rename_to = app)]
            self,
            move || {
                app.expiry_timer.take();
                app.card.clear();
                app.new_conversation();
            }
        );
        self.expiry_timer.replace(Some(glib::timeout_add_local_once(CONVERSATION_TIMEOUT, forget)));
        self.card.hide_card();
    }

    /// Called when the hide animation has finished. Resets the conversation unless an answer is still pending.
    fn on_hidden(self: &Rc<Self>) {
        self.set_pinned(false);
        let (mode, text) = self.card.input();
        if !text.trim().is_empty() && self.engine_choice.borrow().is_none() {
            self.draft.replace(Some(mode.join(&text)));
        }
        self.card.clear();
        if !self.is_busy() && !config::get().keep_chat {
            self.new_conversation();
            self.card.collapse();
        }
    }

    /// Maps the invisible window once, so that the first real opening doesn't include the initialisation cost.
    fn warm_up(self: &Rc<Self>) {
        self.window.set_keyboard_mode(KeyboardMode::None);
        self.window.set_visible(true);
        glib::timeout_add_local_once(
            Duration::from_millis(300),
            glib::clone!(
                #[weak(rename_to = app)]
                self,
                move || {
                    if !app.card.is_shown() {
                        app.window.set_visible(false);
                    }
                }
            ),
        );
    }

    /// Hides the bar when a new window opens, and registers the key again after Hyprland has reloaded its settings.
    fn watch_hyprland(self: &Rc<Self>) {
        let Some(dir) = hotkey::hyprland_dir() else { return };
        let Ok(stream) = UnixStream::connect(dir.join(".socket2.sock")) else { return };
        line_reader::read_lines(
            stream,
            glib::clone!(
                #[weak(rename_to = app)]
                self,
                #[upgrade_or]
                ControlFlow::Break,
                move |line| {
                    let Some(line) = line else { return ControlFlow::Break };
                    if line.starts_with("openwindow>>") && !app.card.is_pinned() {
                        app.hide();
                    } else if line.starts_with("configreloaded>>")
                        && let Err(why) = hotkey::apply(&config::get().key)
                    {
                        eprintln!("quip: {why}");
                    }
                    ControlFlow::Continue
                }
            ),
        );
    }

    /// Handles commands from the client.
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
                    "quit" => app.main_loop.quit(),
                    _ => {}
                }
            }
            ControlFlow::Continue
        });
    }

    /// Logs frame timings. Enabled with the `QUIP_TRACE` environment variable.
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
            if frames.get() == 60
                && let Some(id) = own.take()
            {
                clock.disconnect(id);
            }
        })));
    }
}
