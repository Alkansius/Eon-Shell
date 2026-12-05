//! Wayland surface & input loop for `eon-greeter` (fullscreen `layer-shell` or
//! `--preview` `xdg-shell` window, with pure-Rust `wl_keyboard` password entry).

use crate::greetd_ipc::authenticate_and_start;
use crate::keymap::{decode_evdev_key, KeyAction};
use crate::render::{GreeterAction, GreeterRenderer, GreeterState};
use crate::SurfaceMode;
use calloop::timer::{TimeoutAction, Timer};
use calloop::EventLoop;
use eon_services::SystemBusClient;
use eon_ui::draw::rgba_to_bgra_into;
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::protocol::{
    wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface,
};
use smithay_client_toolkit::reexports::client::{Connection, Dispatch, QueueHandle, WEnum};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::pointer::{
    PointerEvent, PointerEventKind, PointerHandler, BTN_LEFT,
};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
    LayerSurfaceConfigure,
};
use smithay_client_toolkit::shell::xdg::window::{
    Window, WindowConfigure, WindowDecorations, WindowHandler,
};
use smithay_client_toolkit::shell::xdg::XdgShell;
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shm::slot::SlotPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{
    delegate_compositor, delegate_layer, delegate_output, delegate_pointer, delegate_registry,
    delegate_seat, delegate_shm, delegate_xdg_shell, delegate_xdg_window, registry_handlers,
};
use std::time::Duration;

enum SurfaceKind {
    Layer(LayerSurface),
    PreviewWindow(Window),
}

struct GreeterApp {
    registry_state: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
    shm: Shm,
    pool: SlotPool,
    surface_kind: Option<SurfaceKind>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    shift_held: bool,
    renderer: GreeterRenderer,
    state: GreeterState,
    dbus: SystemBusClient,
    width: u32,
    height: u32,
    configured: bool,
    exit: bool,
}

impl GreeterApp {
    fn wl_surface(&self) -> Option<&wl_surface::WlSurface> {
        match self.surface_kind.as_ref()? {
            SurfaceKind::Layer(l) => Some(l.wl_surface()),
            SurfaceKind::PreviewWindow(w) => Some(w.wl_surface()),
        }
    }

    fn draw_if_dirty(&mut self) {
        if !self.configured || !self.state.dirty {
            return;
        }
        let w = self.width.max(320);
        let h = self.height.max(320);
        let byte_len = (w * h * 4) as usize;
        if self.pool.len() < byte_len {
            let _ = self.pool.resize(byte_len);
        }

        let Ok((buffer, canvas)) =
            self.pool
                .create_buffer(w as i32, h as i32, (w * 4) as i32, wl_shm::Format::Argb8888)
        else {
            log::warn!("Failed to allocate greeter wl_shm buffer ({w}x{h})");
            return;
        };

        let pixmap = self.renderer.render(&self.state, w, h);
        rgba_to_bgra_into(&pixmap, canvas);

        if let Some(surface) = self.wl_surface() {
            surface.attach(Some(buffer.wl_buffer()), 0, 0);
            surface.damage_buffer(0, 0, w as i32, h as i32);
            surface.commit();
        }
        self.state.dirty = false;
    }

    fn handle_action(&mut self, action: GreeterAction) {
        match action {
            GreeterAction::Submit => self.submit_login(),
            GreeterAction::PowerMenuToggled => {}
            GreeterAction::SessionChanged(name) => {
                self.state.status_message = Some((format!("Session: {name}"), false));
            }
            GreeterAction::Sleep => {
                if let Err(e) = self.dbus.request_suspend() {
                    self.state.status_message = Some((format!("Suspend unavailable: {e}"), true));
                }
            }
            GreeterAction::Reboot => {
                if let Err(e) = self.dbus.request_reboot() {
                    self.state.status_message = Some((format!("Reboot unavailable: {e}"), true));
                }
            }
            GreeterAction::PowerOff => {
                if let Err(e) = self.dbus.request_power_off() {
                    self.state.status_message = Some((format!("Power off unavailable: {e}"), true));
                }
            }
            GreeterAction::PowerPrompted => {
                self.state.status_message =
                    Some(("Click Power again to shut down".to_string(), true));
            }
        }
        self.state.dirty = true;
    }

    fn submit_login(&mut self) {
        let (_, cmd) = self.state.active_session();
        match authenticate_and_start(&self.state.username, &self.state.password, cmd) {
            Ok(()) => {
                self.state.status_message = Some(("Starting Eon-Shell session…".into(), false));
                self.exit = true;
            }
            Err(err) => {
                self.state.password.clear();
                self.state.status_message = Some((err, true));
            }
        }
        self.state.dirty = true;
    }
}

pub fn run_wayland(
    mode: SurfaceMode,
    width: u32,
    height: u32,
    state: GreeterState,
    renderer: GreeterRenderer,
) -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env()?;
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh = event_queue.handle();

    let compositor = CompositorState::bind(&globals, &qh)?;
    let shm = Shm::bind(&globals, &qh)?;
    let seat_state = SeatState::new(&globals, &qh);
    let output_state = OutputState::new(&globals, &qh);
    let registry_state = RegistryState::new(&globals);
    let pool = SlotPool::new((width * height * 4).max(1024 * 64) as usize, &shm)?;
    let dbus = SystemBusClient::connect();

    let mut app = GreeterApp {
        registry_state,
        seat_state,
        output_state,
        shm,
        pool,
        surface_kind: None,
        pointer: None,
        keyboard: None,
        shift_held: false,
        renderer,
        state,
        dbus,
        width,
        height,
        configured: false,
        exit: false,
    };

    let wl_surface = compositor.create_surface(&qh);
    let try_layer = mode != SurfaceMode::Preview;

    if try_layer {
        match LayerShell::bind(&globals, &qh) {
            Ok(layer_shell) => {
                let layer = layer_shell.create_layer_surface(
                    &qh,
                    wl_surface,
                    Layer::Overlay,
                    Some("eon-greeter"),
                    None,
                );
                layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
                layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
                layer.set_exclusive_zone(-1);
                layer.commit();
                app.surface_kind = Some(SurfaceKind::Layer(layer));
                log::info!("Running eon-greeter in fullscreen layer-shell mode");
            }
            Err(e) if mode == SurfaceMode::LayerShell => {
                return Err(format!("zwlr_layer_shell_v1 required but unavailable: {e}").into());
            }
            Err(_) => {
                log::info!("wlr-layer-shell unavailable; opening eon-greeter preview window");
                init_preview_window(&globals, &qh, wl_surface, &mut app)?;
            }
        }
    } else {
        log::info!("Running eon-greeter in xdg-shell preview window");
        init_preview_window(&globals, &qh, wl_surface, &mut app)?;
    }

    let mut event_loop: EventLoop<GreeterApp> = EventLoop::try_new()?;
    let loop_handle = event_loop.handle();
    WaylandSource::new(conn, event_queue).insert(loop_handle.clone())?;

    loop_handle.insert_source(
        Timer::from_duration(Duration::from_secs(15)),
        |_deadline, _meta, app| {
            let prev = app.state.snapshot.time_hhmm.clone();
            app.state.snapshot.refresh();
            if app.state.snapshot.time_hhmm != prev {
                app.state.dirty = true;
                app.draw_if_dirty();
            }
            TimeoutAction::ToDuration(Duration::from_secs(15))
        },
    )?;

    while !app.exit {
        app.draw_if_dirty();
        event_loop.dispatch(None, &mut app)?;
    }

    Ok(())
}

fn init_preview_window(
    globals: &smithay_client_toolkit::reexports::client::globals::GlobalList,
    qh: &QueueHandle<GreeterApp>,
    wl_surface: wl_surface::WlSurface,
    app: &mut GreeterApp,
) -> Result<(), Box<dyn std::error::Error>> {
    let xdg_shell = XdgShell::bind(globals, qh)?;
    let window = xdg_shell.create_window(wl_surface, WindowDecorations::RequestServer, qh);
    window.set_title("Eon-Shell Login Preview");
    window.set_app_id("dev.eon.greeter");
    window.set_min_size(Some((640, 480)));
    window.commit();
    app.surface_kind = Some(SurfaceKind::PreviewWindow(window));
    Ok(())
}

// --- Wayland handlers ---

impl CompositorHandler for GreeterApp {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_factor: i32,
    ) {
    }

    fn transform_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_transform: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
        self.draw_if_dirty();
    }

    fn surface_enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for GreeterApp {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }

    fn update_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }

    fn output_destroyed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }
}

impl LayerShellHandler for GreeterApp {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _layer: &LayerSurface) {
        self.exit = true;
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        if configure.new_size.0 > 0 {
            self.width = configure.new_size.0;
        }
        if configure.new_size.1 > 0 {
            self.height = configure.new_size.1;
        }
        self.configured = true;
        self.state.dirty = true;
        self.draw_if_dirty();
    }
}

impl WindowHandler for GreeterApp {
    fn request_close(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _window: &Window) {
        self.exit = true;
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _window: &Window,
        configure: WindowConfigure,
        _serial: u32,
    ) {
        if let Some(w) = configure.new_size.0 {
            self.width = w.get().max(640);
        }
        if let Some(h) = configure.new_size.1 {
            self.height = h.get().max(480);
        }
        self.configured = true;
        self.state.dirty = true;
        self.draw_if_dirty();
    }
}

impl SeatHandler for GreeterApp {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _seat: wl_seat::WlSeat) {}

    fn new_capability(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer && self.pointer.is_none() {
            if let Ok(ptr) = self.seat_state.get_pointer(qh, &seat) {
                self.pointer = Some(ptr);
            }
        }
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            let kbd = seat.get_keyboard(qh, ());
            self.keyboard = Some(kbd);
        }
    }

    fn remove_capability(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer {
            if let Some(ptr) = self.pointer.take() {
                ptr.release();
            }
        }
        if capability == Capability::Keyboard {
            if let Some(kbd) = self.keyboard.take() {
                kbd.release();
            }
        }
    }

    fn remove_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _seat: wl_seat::WlSeat) {}
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for GreeterApp {
    fn event(
        state: &mut Self,
        _proxy: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Modifiers { mods_depressed, .. } => {
                state.shift_held = (mods_depressed & 1) != 0;
            }
            wl_keyboard::Event::Key {
                key,
                state: WEnum::Value(key_state),
                ..
            } => {
                let pressed = key_state == wl_keyboard::KeyState::Pressed;
                if key == 42 || key == 54 {
                    state.shift_held = pressed;
                    return;
                }
                if !pressed {
                    return;
                }
                match decode_evdev_key(key, state.shift_held) {
                    KeyAction::Char(ch) => {
                        if state.state.password.chars().count() < 64 {
                            state.state.password.push(ch);
                            state.state.status_message = None;
                            state.state.dirty = true;
                        }
                    }
                    KeyAction::Backspace => {
                        state.state.password.pop();
                        state.state.status_message = None;
                        state.state.dirty = true;
                    }
                    KeyAction::Clear => {
                        state.state.password.clear();
                        state.state.status_message = None;
                        state.state.power_menu_open = false;
                        state.state.power_confirm_armed = false;
                        state.state.dirty = true;
                    }
                    KeyAction::Submit => state.submit_login(),
                    KeyAction::None => {}
                }
            }
            _ => {}
        }
        state.draw_if_dirty();
    }
}

impl PointerHandler for GreeterApp {
    fn pointer_frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            let (x, y) = (event.position.0 as f32, event.position.1 as f32);
            match event.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    self.renderer.handle_hover(&mut self.state, x, y);
                }
                PointerEventKind::Leave { .. } => {
                    if self.state.hovered.take().is_some() {
                        self.state.dirty = true;
                    }
                }
                PointerEventKind::Press { button, .. } if button == BTN_LEFT => {
                    if let Some(action) = self.renderer.handle_click(&mut self.state, x, y) {
                        self.handle_action(action);
                    }
                }
                _ => {}
            }
        }
        self.draw_if_dirty();
    }
}

impl ShmHandler for GreeterApp {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for GreeterApp {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }

    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(GreeterApp);
delegate_output!(GreeterApp);
delegate_shm!(GreeterApp);
delegate_seat!(GreeterApp);
delegate_pointer!(GreeterApp);
delegate_layer!(GreeterApp);
delegate_xdg_shell!(GreeterApp);
delegate_xdg_window!(GreeterApp);
delegate_registry!(GreeterApp);
