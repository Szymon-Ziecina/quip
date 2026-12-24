//! Hyprland's focus grab: the bar keeps the keyboard while the mouse wanders over other windows, and loses it on a
//! click anywhere else. Losing it is what closes the bar (see `is_active` in daemon.rs).
use gdk4_wayland::prelude::*;
use gdk4_wayland::{WaylandDisplay, WaylandSurface};
use gtk4::prelude::*;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_surface::WlSurface};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop};
use wayland_protocols_hyprland::focus_grab::v1::client::{
    hyprland_focus_grab_manager_v1::HyprlandFocusGrabManagerV1 as Manager, hyprland_focus_grab_v1::HyprlandFocusGrabV1 as Grab,
};

struct Quiet;
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Quiet {
    fn event(
        _: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
delegate_noop!(Quiet: ignore Manager);
delegate_noop!(Quiet: ignore Grab);

pub struct Grabber {
    connection: Connection,
    queue: EventQueue<Quiet>,
    manager: Manager,
    grab: Option<Grab>,
}

impl Grabber {
    /// None when the compositor isn't Hyprland.
    pub fn new(display: &gtk4::gdk::Display) -> Option<Self> {
        let display = display.downcast_ref::<WaylandDisplay>()?.wl_display()?;
        let connection = Connection::from_backend(display.backend().upgrade()?);
        let (globals, queue) = registry_queue_init::<Quiet>(&connection).ok()?;
        let manager = globals.bind(&queue.handle(), 1..=1, ()).ok()?;
        Some(Self { connection, queue, manager, grab: None })
    }

    pub fn hold(&mut self, window: &gtk4::Window) {
        self.release();
        let surface: Option<WlSurface> =
            window.surface().and_then(|s| s.downcast::<WaylandSurface>().ok()).and_then(|s| s.wl_surface());
        let Some(surface) = surface else { return };
        let grab = self.manager.create_grab(&self.queue.handle(), ());
        grab.add_surface(&surface);
        grab.commit();
        self.grab = Some(grab);
        let _ = self.connection.flush();
    }

    pub fn release(&mut self) {
        // Nothing in there needs an answer, it only has to be emptied.
        let _ = self.queue.dispatch_pending(&mut Quiet);
        if let Some(grab) = self.grab.take() {
            grab.destroy();
            let _ = self.connection.flush();
        }
    }
}
