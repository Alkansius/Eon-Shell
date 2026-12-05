//! Wayland event loop (`smithay-client-toolkit` + `calloop` + `wl_shm`) with
//! a non-blocking background D-Bus & PipeWire worker thread.

use crate::SurfaceMode;
use calloop::channel as calloop_channel;
use calloop::timer::{TimeoutAction, Timer};
use calloop::EventLoop;
use eon_services::{
    launch_app_entry, read_audio, save_pinned_apps, set_mute, set_volume,
    start_notification_server, NotificationEvent, ServiceCommand, ServiceEvent, SystemBusClient,
};
use eon_theme::Theme;
use eon_ui::draw::{render_desktop_wallpaper, rgba_to_bgra_into};
use eon_ui::{ActivePanel, RunningAppWindow, ShellAction, ShellRenderer, ShellState};
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::protocol::{
    wl_output, wl_pointer, wl_seat, wl_shm, wl_surface,
};
use smithay_client_toolkit::reexports::client::{
    event_created_child, Connection, Dispatch, QueueHandle,
};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::pointer::{
    PointerEvent, PointerEventKind, PointerHandler, BTN_LEFT, BTN_RIGHT,
};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
    LayerSurfaceConfigure,
};
use smithay_client_toolkit::shell::xdg::window::{
    Window, WindowConfigure, WindowDecorations, WindowHandler,
};
use smithay_client_toolkit::shell::xdg::{XdgShell, XdgSurface};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shm::slot::SlotPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{
    delegate_compositor, delegate_layer, delegate_output, delegate_pointer, delegate_registry,
    delegate_seat, delegate_shm, delegate_xdg_shell, delegate_xdg_window, registry_handlers,
};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self, ZwlrForeignToplevelHandleV1},
    zwlr_foreign_toplevel_manager_v1::{self, ZwlrForeignToplevelManagerV1},
};

enum SurfaceKind {
    Layer(LayerSurface),
    PreviewWindow(Window),
}

struct TrackedToplevel {
    handle_id: u64,
    handle: ZwlrForeignToplevelHandleV1,
    app_id: String,
    title: String,
    activated: bool,
    minimized: bool,
}

struct EonApp {
    qh: QueueHandle<EonApp>,
    registry_state: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
    shm: Shm,
    pool: SlotPool,
    surface_kind: Option<SurfaceKind>,
    bg_layer: Option<LayerSurface>,
    bg_pool: Option<SlotPool>,
    bg_width: u32,
    bg_height: u32,
    seat: Option<wl_seat::WlSeat>,
    pointer: Option<wl_pointer::WlPointer>,
    _toplevel_manager: Option<ZwlrForeignToplevelManagerV1>,
    toplevels: Vec<TrackedToplevel>,
    next_toplevel_id: u64,
    renderer: ShellRenderer,
    shell: ShellState,
    service_tx: mpsc::Sender<ServiceCommand>,
    width: u32,
    height: u32,
    height_override: Option<u32>,
    configured: bool,
    exit: bool,
}

impl EonApp {
    fn sync_running_windows(&mut self) {
        let windows = self
            .toplevels
            .iter()
            .map(|t| RunningAppWindow {
                handle_id: t.handle_id,
                app_id: t.app_id.clone(),
                title: t.title.clone(),
                activated: t.activated,
                minimized: t.minimized,
            })
            .collect();
        self.shell.set_running_windows(windows);
    }
    fn wl_surface(&self) -> Option<&wl_surface::WlSurface> {
        match self.surface_kind.as_ref()? {
            SurfaceKind::Layer(l) => Some(l.wl_surface()),
            SurfaceKind::PreviewWindow(w) => Some(w.wl_surface()),
        }
    }

    fn is_bg_surface(&self, surface: &wl_surface::WlSurface) -> bool {
        self.bg_layer
            .as_ref()
            .is_some_and(|bg| bg.wl_surface() == surface)
    }

    fn draw_wallpaper(&mut self, w: u32, h: u32) {
        let w = w.max(1);
        let h = h.max(1);
        if w == self.bg_width && h == self.bg_height && self.bg_pool.is_some() {
            return;
        }
        let byte_len = (w * h * 4) as usize;
        if self.bg_pool.is_none() {
            match SlotPool::new(byte_len.max(1024 * 64), &self.shm) {
                Ok(pool) => self.bg_pool = Some(pool),
                Err(e) => {
                    log::warn!("Failed to create wallpaper wl_shm pool: {e}");
                    return;
                }
            }
        }
        let Some(pool) = self.bg_pool.as_mut() else {
            return;
        };
        if pool.len() < byte_len {
            let _ = pool.resize(byte_len);
        }
        let Ok((buffer, canvas)) =
            pool.create_buffer(w as i32, h as i32, (w * 4) as i32, wl_shm::Format::Argb8888)
        else {
            log::warn!("Failed to allocate wallpaper buffer ({w}x{h})");
            return;
        };

        let pixmap = render_desktop_wallpaper(w, h);
        rgba_to_bgra_into(&pixmap, canvas);

        if let Some(bg) = self.bg_layer.as_ref() {
            let surface = bg.wl_surface();
            surface.attach(Some(buffer.wl_buffer()), 0, 0);
            surface.damage_buffer(0, 0, w as i32, h as i32);
            surface.commit();
            self.bg_width = w;
            self.bg_height = h;
        }
    }

    fn sync_surface_size(&mut self) {
        let (target_w, target_h) = self.renderer.preferred_size(&self.shell, self.height);
        if target_w == self.width && target_h == self.height {
            return;
        }
        self.width = target_w;
        self.height = target_h;
        match self.surface_kind.as_ref() {
            Some(SurfaceKind::Layer(layer)) => {
                layer.set_size(target_w, target_h);
                let dock_w = (Theme::DOCK_WIDTH * Theme::scale_for_height(target_h)).round() as i32;
                layer.set_exclusive_zone(dock_w);
                layer.commit();
            }
            Some(SurfaceKind::PreviewWindow(window)) => {
                window.set_min_size(Some((target_w, target_h)));
                window
                    .xdg_surface()
                    .set_window_geometry(0, 0, target_w as i32, target_h as i32);
            }
            None => {}
        }
        self.shell.dirty = true;
    }

    fn draw_if_dirty(&mut self) {
        if !self.configured || !self.shell.dirty {
            return;
        }
        self.sync_surface_size();
        let w = self.width.max(1);
        let h = self.height.max(1);
        let byte_len = (w * h * 4) as usize;
        if self.pool.len() < byte_len {
            let _ = self.pool.resize(byte_len);
        }

        let Ok((buffer, canvas)) =
            self.pool
                .create_buffer(w as i32, h as i32, (w * 4) as i32, wl_shm::Format::Argb8888)
        else {
            log::warn!("Failed to allocate wl_shm slot buffer ({w}x{h})");
            return;
        };

        let pixmap = self.renderer.render(&self.shell, w, h);
        rgba_to_bgra_into(&pixmap, canvas);

        if let Some(surface) = self.wl_surface() {
            if self.shell.is_animating() {
                surface.frame(&self.qh, surface.clone());
            }
            surface.attach(Some(buffer.wl_buffer()), 0, 0);
            surface.damage_buffer(0, 0, w as i32, h as i32);
            surface.commit();
        }
        self.shell.dirty = false;
    }

    fn handle_action(&mut self, action: ShellAction) {
        match action {
            ShellAction::PanelChanged(panel) => {
                log::info!("Switched active panel to {panel:?}");
                self.sync_surface_size();
            }
            ShellAction::ContextMenuChanged => {
                self.sync_surface_size();
            }
            ShellAction::LaunchAppEntry(app) => {
                log::info!("Launching application: {} ({})", app.name, app.exec);
                if let Err(e) = launch_app_entry(&app) {
                    log::warn!("Failed to launch '{}': {e}", app.exec);
                }
                self.sync_surface_size();
            }
            ShellAction::ActivateToplevel(handle_id) => {
                if let Some(t) = self.toplevels.iter().find(|t| t.handle_id == handle_id) {
                    if t.minimized {
                        t.handle.unset_minimized();
                        if let Some(seat) = self.seat.as_ref() {
                            t.handle.activate(seat);
                        }
                    } else if t.activated {
                        t.handle.set_minimized();
                    } else if let Some(seat) = self.seat.as_ref() {
                        t.handle.activate(seat);
                    }
                }
                self.sync_surface_size();
            }
            ShellAction::SavePinnedApps(apps) => {
                log::info!("Saving {} pinned Dock app(s)", apps.len());
                if let Err(e) = save_pinned_apps(&apps) {
                    log::warn!("Failed to save dock config: {e}");
                }
                self.sync_surface_size();
            }
            ShellAction::ToggleChanged(idx, on) => {
                log::info!("Quick toggle #{idx} -> {on}");
                match idx {
                    0 => {
                        let _ = self.service_tx.send(ServiceCommand::SetWifi(on));
                    }
                    1 => {
                        let _ = self.service_tx.send(ServiceCommand::SetBluetooth(on));
                    }
                    4 => {
                        let _ = self.service_tx.send(ServiceCommand::SetPowerProfile(on));
                    }
                    _ => {}
                }
            }
            ShellAction::SetBrightness(val) => {
                let _ = self.service_tx.send(ServiceCommand::SetBrightness(val));
            }
            ShellAction::SetVolume(val) => {
                let _ = self.service_tx.send(ServiceCommand::SetVolume(val));
            }
            ShellAction::ToggleMute(muted) => {
                let _ = self.service_tx.send(ServiceCommand::SetMute(muted));
            }
            ShellAction::DismissNotification(id) => {
                log::debug!("Dismissed notification #{id}");
            }
            ShellAction::ClearNotifications => {
                log::debug!("Cleared all notifications");
            }
            ShellAction::PowerPrompted => {
                log::info!("Power confirmation armed (click again to power off)");
            }
            ShellAction::RequestPowerOff => {
                log::info!("Requesting systemd-logind PowerOff");
                let _ = self.service_tx.send(ServiceCommand::RequestPowerOff);
            }
            ShellAction::RequestReboot => {
                log::info!("Requesting systemd-logind Reboot");
                let _ = self.service_tx.send(ServiceCommand::RequestReboot);
            }
            ShellAction::RequestLogout => {
                log::info!("Requesting session Logout back to Login screen");
                let _ = self.service_tx.send(ServiceCommand::RequestLogout);
            }
        }
    }

    fn handle_service_event(&mut self, event: ServiceEvent) {
        match event {
            ServiceEvent::NotificationBusReady(name) => {
                log::info!("Notification server registered on session D-Bus as '{name}'");
                self.shell.snapshot.notification_bus_name = Some(name);
            }
            ServiceEvent::Notification(NotificationEvent::Received(item)) => {
                log::info!(
                    "Notification #{} from {}: {}",
                    item.id,
                    item.app_name,
                    item.summary
                );
                self.shell.push_notification(item);
            }
            ServiceEvent::Notification(NotificationEvent::Closed(id)) => {
                self.shell.dismiss_notification(id);
            }
            ServiceEvent::DbusUpdated(dbus, audio) => {
                self.shell.sync_dbus_and_audio(&dbus, &audio);
            }
        }
    }
}

fn spawn_dbus_worker(
    evt_tx: calloop_channel::Sender<ServiceEvent>,
) -> mpsc::Sender<ServiceCommand> {
    let (cmd_tx, cmd_rx) = mpsc::channel::<ServiceCommand>();

    thread::Builder::new()
        .name("eon-dbus".into())
        .spawn(move || {
            let client = SystemBusClient::connect();
            let init_dbus = client.read_status();
            let init_audio = read_audio();
            let _ = evt_tx.send(ServiceEvent::DbusUpdated(init_dbus, init_audio));

            // Keep the session notification connection alive inside this thread.
            let notif_tx = evt_tx.clone();
            let _notif_conn = match start_notification_server(Arc::new(move |ev| {
                let _ = notif_tx.send(ServiceEvent::Notification(ev));
            })) {
                Ok((conn, bus_name)) => {
                    let _ = evt_tx.send(ServiceEvent::NotificationBusReady(bus_name));
                    Some(conn)
                }
                Err(e) => {
                    log::warn!("Failed to start D-Bus notification server: {e}");
                    None
                }
            };

            while let Ok(cmd) = cmd_rx.recv() {
                let mut should_refresh = false;
                let res = match cmd {
                    ServiceCommand::SetWifi(on) => {
                        should_refresh = true;
                        client.set_wifi_enabled(on)
                    }
                    ServiceCommand::SetBluetooth(on) => {
                        should_refresh = true;
                        client.set_bluetooth_powered(on)
                    }
                    ServiceCommand::SetPowerProfile(perf) => {
                        should_refresh = true;
                        client.set_power_profile(perf)
                    }
                    ServiceCommand::SetBrightness(val) => client.set_brightness(val),
                    ServiceCommand::SetVolume(val) => set_volume(val),
                    ServiceCommand::SetMute(muted) => set_mute(muted),
                    ServiceCommand::RequestPowerOff => client.request_power_off(),
                    ServiceCommand::RequestReboot => client.request_reboot(),
                    ServiceCommand::RequestLogout => client.request_logout(),
                    ServiceCommand::RefreshDbus => {
                        should_refresh = true;
                        Ok(())
                    }
                };
                if let Err(e) = res {
                    log::warn!("D-Bus/audio command error: {e}");
                }
                if should_refresh {
                    let dbus = client.read_status();
                    let audio = read_audio();
                    let _ = evt_tx.send(ServiceEvent::DbusUpdated(dbus, audio));
                }
            }
        })
        .expect("spawn eon-dbus worker thread");

    cmd_tx
}

pub fn run_wayland(
    mode: SurfaceMode,
    height_override: Option<u32>,
    shell: ShellState,
    renderer: ShellRenderer,
) -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env()?;
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh = event_queue.handle();

    let compositor = CompositorState::bind(&globals, &qh)?;
    let shm = Shm::bind(&globals, &qh)?;
    let seat_state = SeatState::new(&globals, &qh);
    let output_state = OutputState::new(&globals, &qh);
    let registry_state = RegistryState::new(&globals);
    let toplevel_manager = globals
        .bind::<ZwlrForeignToplevelManagerV1, _, _>(&qh, 1..=3, ())
        .ok();

    let initial_h = height_override.unwrap_or(900);
    let (initial_w, initial_h) = renderer.preferred_size(&shell, initial_h);
    let pool = SlotPool::new((initial_w * initial_h * 4).max(1024 * 64) as usize, &shm)?;

    let (evt_tx, evt_rx) = calloop_channel::channel::<ServiceEvent>();
    let service_tx = spawn_dbus_worker(evt_tx);

    let mut app = EonApp {
        qh: qh.clone(),
        registry_state,
        seat_state,
        output_state,
        shm,
        pool,
        surface_kind: None,
        bg_layer: None,
        bg_pool: None,
        bg_width: 0,
        bg_height: 0,
        seat: None,
        pointer: None,
        _toplevel_manager: toplevel_manager,
        toplevels: Vec::new(),
        next_toplevel_id: 1,
        renderer,
        shell,
        service_tx: service_tx.clone(),
        width: initial_w,
        height: initial_h,
        height_override,
        configured: false,
        exit: false,
    };

    let wl_surface = compositor.create_surface(&qh);

    let use_layer_shell = match mode {
        SurfaceMode::Preview => false,
        SurfaceMode::LayerShell => true,
        SurfaceMode::Auto => true,
    };

    if use_layer_shell {
        match LayerShell::bind(&globals, &qh) {
            Ok(layer_shell) => {
                let bg_surface = compositor.create_surface(&qh);
                let bg_layer = layer_shell.create_layer_surface(
                    &qh,
                    bg_surface,
                    Layer::Background,
                    Some("eon-wallpaper"),
                    None,
                );
                bg_layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
                bg_layer.set_keyboard_interactivity(KeyboardInteractivity::None);
                bg_layer.set_exclusive_zone(-1);
                bg_layer.commit();
                app.bg_layer = Some(bg_layer);

                let layer = layer_shell.create_layer_surface(
                    &qh,
                    wl_surface,
                    Layer::Top,
                    Some("eon-shell"),
                    None,
                );
                layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT);
                layer.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
                let dock_w =
                    (Theme::DOCK_WIDTH * Theme::scale_for_height(initial_h)).round() as i32;
                layer.set_exclusive_zone(dock_w);
                layer.set_size(initial_w, 0);
                layer.commit();
                app.surface_kind = Some(SurfaceKind::Layer(layer));
                log::info!("Running Eon-Shell in native wlr-layer-shell mode");
            }
            Err(e) if mode == SurfaceMode::LayerShell => {
                return Err(format!("zwlr_layer_shell_v1 required but unavailable: {e}").into());
            }
            Err(_) => {
                log::info!(
                    "Compositor does not expose wlr-layer-shell (e.g. GNOME); starting xdg-shell preview window"
                );
                init_preview_window(&globals, &qh, wl_surface, &mut app)?;
            }
        }
    } else {
        log::info!("Running Eon-Shell in xdg-shell preview window mode");
        init_preview_window(&globals, &qh, wl_surface, &mut app)?;
    }

    let mut event_loop: EventLoop<EonApp> = EventLoop::try_new()?;
    let loop_handle = event_loop.handle();
    WaylandSource::new(conn, event_queue).insert(loop_handle.clone())?;

    // Receive live notifications & D-Bus state updates with zero polling.
    loop_handle.insert_source(evt_rx, |event, _, state| {
        if let calloop_channel::Event::Msg(svc_event) = event {
            state.handle_service_event(svc_event);
            state.draw_if_dirty();
        }
    })?;

    // Refresh clock / battery / network / D-Bus telemetry every 15s (0% CPU between ticks).
    loop_handle.insert_source(
        Timer::from_duration(Duration::from_secs(15)),
        move |_deadline, _meta, state| {
            let prev_time = state.shell.snapshot.time_hhmm.clone();
            let prev_bat = state.shell.snapshot.battery;
            let prev_net = state.shell.snapshot.network;
            state.shell.snapshot.refresh();
            let _ = state.service_tx.send(ServiceCommand::RefreshDbus);
            if state.shell.snapshot.time_hhmm != prev_time
                || state.shell.snapshot.battery != prev_bat
                || state.shell.snapshot.network != prev_net
            {
                state.shell.dirty = true;
                state.draw_if_dirty();
            }
            TimeoutAction::ToDuration(Duration::from_secs(15))
        },
    )?;

    while !app.exit {
        if app.shell.is_animating() {
            app.shell.step_animation(Instant::now());
        }
        app.draw_if_dirty();
        let timeout = if app.shell.is_animating() {
            Some(Duration::from_millis(16))
        } else {
            None
        };
        event_loop.dispatch(timeout, &mut app)?;
    }

    Ok(())
}

fn init_preview_window(
    globals: &smithay_client_toolkit::reexports::client::globals::GlobalList,
    qh: &QueueHandle<EonApp>,
    wl_surface: wl_surface::WlSurface,
    app: &mut EonApp,
) -> Result<(), Box<dyn std::error::Error>> {
    let xdg_shell = XdgShell::bind(globals, qh)?;
    let window = xdg_shell.create_window(wl_surface, WindowDecorations::RequestServer, qh);
    window.set_title("Eon-Shell Preview");
    window.set_app_id("dev.eon.shell");
    window.set_min_size(Some((app.width, app.height)));
    window.commit();
    app.surface_kind = Some(SurfaceKind::PreviewWindow(window));
    Ok(())
}

// --- SCTK Handlers ---

impl CompositorHandler for EonApp {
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
        if self.shell.step_animation(Instant::now()) {
            self.draw_if_dirty();
        }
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

impl OutputHandler for EonApp {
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

impl LayerShellHandler for EonApp {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, layer: &LayerSurface) {
        if self.is_bg_surface(layer.wl_surface()) {
            self.bg_layer = None;
            return;
        }
        self.exit = true;
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        if self.is_bg_surface(layer.wl_surface()) {
            self.draw_wallpaper(configure.new_size.0.max(1), configure.new_size.1.max(1));
            return;
        }
        if configure.new_size.1 > 0 {
            self.height = self.height_override.unwrap_or(configure.new_size.1);
        }
        let (pref_w, pref_h) = self.renderer.preferred_size(&self.shell, self.height);
        self.width = pref_w;
        self.height = pref_h;
        self.configured = true;
        self.shell.dirty = true;
        self.draw_if_dirty();
    }
}

impl WindowHandler for EonApp {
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
        if let Some(h) = configure.new_size.1 {
            if self.height_override.is_none() {
                self.height = h.get().max(480);
            }
        }
        let (pref_w, pref_h) = self.renderer.preferred_size(&self.shell, self.height);
        self.width = pref_w;
        self.height = pref_h;
        self.configured = true;
        self.shell.dirty = true;
        self.draw_if_dirty();
    }
}

impl SeatHandler for EonApp {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        if self.seat.is_none() {
            self.seat = Some(seat);
        }
    }

    fn new_capability(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if self.seat.is_none() {
            self.seat = Some(seat.clone());
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            if let Ok(ptr) = self.seat_state.get_pointer(qh, &seat) {
                self.pointer = Some(ptr);
            }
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
    }

    fn remove_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        if self.seat.as_ref().is_some_and(|s| *s == seat) {
            self.seat = None;
        }
    }
}

impl PointerHandler for EonApp {
    fn pointer_frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            if self.is_bg_surface(&event.surface) {
                if matches!(event.kind, PointerEventKind::Press { button, .. } if button == BTN_LEFT)
                {
                    let mut changed = self.shell.context_menu.take().is_some();
                    if self.shell.active_panel != ActivePanel::DockOnly {
                        self.shell.set_panel(ActivePanel::DockOnly);
                        changed = true;
                    }
                    if changed {
                        self.shell.dirty = true;
                        self.sync_surface_size();
                    }
                }
                continue;
            }
            let (x, y) = (event.position.0 as f32, event.position.1 as f32);
            match event.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    self.renderer.handle_hover(&mut self.shell, x, y);
                }
                PointerEventKind::Leave { .. } => {
                    if self.shell.hovered.take().is_some() {
                        self.shell.dirty = true;
                    }
                }
                PointerEventKind::Press { button, .. } if button == BTN_LEFT => {
                    if let Some(action) = self.renderer.handle_click(&mut self.shell, x, y) {
                        self.handle_action(action);
                    }
                }
                PointerEventKind::Press { button, .. } if button == BTN_RIGHT => {
                    if let Some(action) = self.renderer.handle_right_click(&mut self.shell, x, y) {
                        self.handle_action(action);
                    }
                }
                _ => {}
            }
        }
        self.draw_if_dirty();
    }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for EonApp {
    fn event(
        state: &mut Self,
        _proxy: &ZwlrForeignToplevelManagerV1,
        event: zwlr_foreign_toplevel_manager_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let zwlr_foreign_toplevel_manager_v1::Event::Toplevel { toplevel } = event {
            let handle_id = state.next_toplevel_id;
            state.next_toplevel_id += 1;
            state.toplevels.push(TrackedToplevel {
                handle_id,
                handle: toplevel,
                app_id: String::new(),
                title: String::new(),
                activated: false,
                minimized: false,
            });
        }
    }

    event_created_child!(EonApp, ZwlrForeignToplevelManagerV1, [
        zwlr_foreign_toplevel_manager_v1::EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ())
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for EonApp {
    fn event(
        state: &mut Self,
        proxy: &ZwlrForeignToplevelHandleV1,
        event: zwlr_foreign_toplevel_handle_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_foreign_toplevel_handle_v1::Event::Title { title } => {
                if let Some(entry) = state.toplevels.iter_mut().find(|t| &t.handle == proxy) {
                    entry.title = title;
                }
            }
            zwlr_foreign_toplevel_handle_v1::Event::AppId { app_id } => {
                if let Some(entry) = state.toplevels.iter_mut().find(|t| &t.handle == proxy) {
                    entry.app_id = app_id;
                }
            }
            zwlr_foreign_toplevel_handle_v1::Event::State { state: raw } => {
                let mut activated = false;
                let mut minimized = false;
                for chunk in raw.chunks_exact(4) {
                    let val = u32::from_ne_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                    if val == 1 {
                        minimized = true;
                    } else if val == 2 {
                        activated = true;
                    }
                }
                if let Some(entry) = state.toplevels.iter_mut().find(|t| &t.handle == proxy) {
                    entry.activated = activated;
                    entry.minimized = minimized;
                }
            }
            zwlr_foreign_toplevel_handle_v1::Event::Done => {
                state.sync_running_windows();
            }
            zwlr_foreign_toplevel_handle_v1::Event::Closed => {
                state.toplevels.retain(|t| &t.handle != proxy);
                proxy.destroy();
                state.sync_running_windows();
            }
            _ => {}
        }
    }
}

impl ShmHandler for EonApp {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for EonApp {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }

    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(EonApp);
delegate_output!(EonApp);
delegate_shm!(EonApp);
delegate_seat!(EonApp);
delegate_pointer!(EonApp);
delegate_layer!(EonApp);
delegate_xdg_shell!(EonApp);
delegate_xdg_window!(EonApp);
delegate_registry!(EonApp);
