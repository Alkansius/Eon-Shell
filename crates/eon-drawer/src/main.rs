//! EON Drawer: standalone slide-out 5-column Applications launcher daemon.
//! Stays resident via `app.hold()` and listens on `$XDG_RUNTIME_DIR/eon-drawer.sock`.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use eon_core::ipc;
use eon_core::menu::{ContextMenuItem, show_context_menu};
use eon_core::pins;
use gtk4::gdk::Key;
use gtk4::gio::prelude::AppInfoExt;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Button, Entry, EventControllerKey, EventSequenceState, FlowBox, GestureClick, Image,
    Label, Orientation, PolicyType, PositionType, Revealer, RevealerTransitionType, ScrolledWindow,
    SelectionMode, Window, gio, pango,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use libadwaita as adw;

const APP_ID: &str = "org.eonos.Drawer";
const DRAWER_WIDTH: i32 = 340;
const SLIDE_DURATION_MS: u32 = 240;
const DRAWER_CSS: &str = include_str!("../style.css");

#[derive(Clone)]
struct AppEntry {
    search_key: String,
    info: gio::AppInfo,
    tile: gtk4::FlowBoxChild,
}

#[derive(Clone)]
struct DrawerApp {
    window: Window,
    revealer: Revealer,
    flow: FlowBox,
    search: Entry,
    empty_label: Label,
    entries: Rc<RefCell<Vec<AppEntry>>>,
}

impl DrawerApp {
    fn new(app: &adw::Application) -> Self {
        let window = Window::builder()
            .application(app)
            .decorated(false)
            .visible(false)
            .build();
        window.add_css_class("eon-drawer-backdrop-window");

        if gtk4_layer_shell::is_supported() {
            window.init_layer_shell();
            window.set_namespace(Some("eon-drawer"));
            window.set_layer(Layer::Overlay);
            window.set_anchor(Edge::Top, true);
            window.set_anchor(Edge::Bottom, true);
            window.set_anchor(Edge::Left, true);
            window.set_anchor(Edge::Right, true);
            window.set_exclusive_zone(0);
            window.set_keyboard_mode(KeyboardMode::None);
        } else {
            window.set_default_size(DRAWER_WIDTH, 720);
        }

        let title = Label::new(Some("Applications"));
        title.add_css_class("eon-drawer-title");
        title.set_halign(Align::Center);

        let flow = FlowBox::builder()
            .homogeneous(true)
            .min_children_per_line(4)
            .max_children_per_line(4)
            .column_spacing(10)
            .row_spacing(16)
            .selection_mode(SelectionMode::None)
            .valign(Align::Start)
            .build();
        flow.add_css_class("eon-drawer-grid");

        let empty_label = Label::new(Some("No matching applications"));
        empty_label.add_css_class("eon-drawer-empty");
        empty_label.set_halign(Align::Center);
        empty_label.set_valign(Align::Center);
        empty_label.set_vexpand(true);
        empty_label.set_visible(false);

        let scroll_content = gtk4::Box::new(Orientation::Vertical, 0);
        scroll_content.set_vexpand(true);
        scroll_content.append(&flow);
        scroll_content.append(&empty_label);

        let scroller = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .vscrollbar_policy(PolicyType::Automatic)
            .vexpand(true)
            .child(&scroll_content)
            .build();
        scroller.add_css_class("eon-drawer-scroll");

        let search = Entry::builder()
            .placeholder_text("Search anywhere")
            .xalign(0.5)
            .hexpand(true)
            .build();
        search.add_css_class("eon-drawer-search");

        let panel = gtk4::Box::new(Orientation::Vertical, 0);
        panel.add_css_class("eon-drawer-panel");
        panel.set_size_request(DRAWER_WIDTH, -1);
        panel.set_vexpand(true);
        panel.append(&title);
        panel.append(&scroller);
        panel.append(&search);

        let revealer = Revealer::builder()
            .transition_type(RevealerTransitionType::SlideRight)
            .transition_duration(SLIDE_DURATION_MS)
            .reveal_child(false)
            .halign(Align::Start)
            .vexpand(true)
            .child(&panel)
            .build();

        let backdrop = gtk4::Box::new(Orientation::Horizontal, 0);
        backdrop.add_css_class("eon-drawer-backdrop");
        backdrop.set_hexpand(true);
        backdrop.set_vexpand(true);
        backdrop.set_can_target(true);

        let container = gtk4::Box::new(Orientation::Horizontal, 0);
        container.set_hexpand(true);
        container.set_vexpand(true);
        container.append(&revealer);
        container.append(&backdrop);
        window.set_child(Some(&container));

        let drawer = Self {
            window,
            revealer,
            flow,
            search,
            empty_label,
            entries: Rc::new(RefCell::new(Vec::new())),
        };

        let win_hide = drawer.window.clone();
        drawer.revealer.connect_child_revealed_notify(move |rev| {
            if !rev.is_child_revealed() && !rev.reveals_child() {
                if gtk4_layer_shell::is_supported() {
                    win_hide.set_keyboard_mode(KeyboardMode::None);
                }
                win_hide.set_visible(false);
            }
        });

        let click_out = GestureClick::new();
        click_out.set_button(0);
        click_out.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let d_out = drawer.clone();
        click_out.connect_pressed(move |_, _, _, _| d_out.close());
        backdrop.add_controller(click_out);

        // Fallback capture on the full overlay container in case backdrop shrinks during reveal
        let win_click = GestureClick::new();
        win_click.set_button(0);
        win_click.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let d_win = drawer.clone();
        let rev_w = drawer.revealer.clone();
        win_click.connect_pressed(move |_, _, x, _| {
            let panel_w = rev_w.width().max(DRAWER_WIDTH) as f64;
            if x > panel_w {
                d_win.close();
            }
        });
        container.add_controller(win_click);

        let keys = EventControllerKey::new();
        let super_only = Rc::new(std::cell::Cell::new(false));
        let super_p = Rc::clone(&super_only);
        let d_key = drawer.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == Key::Escape {
                super_p.set(false);
                d_key.close();
                return glib::Propagation::Stop;
            }
            if matches!(key, Key::Super_L | Key::Super_R) {
                super_p.set(true);
                return glib::Propagation::Proceed;
            }
            super_p.set(false);
            glib::Propagation::Proceed
        });
        let super_r = Rc::clone(&super_only);
        let d_rel = drawer.clone();
        keys.connect_key_released(move |_, key, _, _| {
            if matches!(key, Key::Super_L | Key::Super_R) && super_r.replace(false) {
                d_rel.close();
            }
        });
        drawer.window.add_controller(keys);

        let d_filter = drawer.clone();
        drawer.search.connect_changed(move |entry| {
            d_filter.apply_filter(entry.text().as_str());
        });

        let d_activate = drawer.clone();
        drawer.search.connect_activate(move |_| {
            let first = d_activate
                .entries
                .borrow()
                .iter()
                .find(|e| e.tile.is_visible())
                .map(|e| e.info.clone());
            if let Some(info) = first {
                launch_app(&info);
                d_activate.close();
            }
        });

        drawer.reload_apps();
        drawer
    }

    fn is_open(&self) -> bool {
        self.revealer.reveals_child()
    }

    fn toggle(&self) {
        if self.is_open() {
            self.close();
        } else {
            self.open();
        }
    }

    fn open(&self) {
        ipc::send(ipc::SOCK_CONTROL, "close");
        self.reload_apps();
        self.search.set_text("");
        self.apply_filter("");

        if gtk4_layer_shell::is_supported() {
            self.window.set_keyboard_mode(KeyboardMode::Exclusive);
        }
        self.window.set_visible(true);
        self.window.present();
        let rev = self.revealer.clone();
        let search = self.search.clone();
        glib::idle_add_local_once(move || {
            rev.set_reveal_child(true);
            search.grab_focus();
        });
        ipc::send(ipc::SOCK_DOCK, "drawer:open");
    }

    fn close(&self) {
        if !self.revealer.reveals_child() && !self.window.is_visible() {
            return;
        }
        self.revealer.set_reveal_child(false);
        ipc::send(ipc::SOCK_DOCK, "drawer:closed");
    }

    fn reload_apps(&self) {
        while let Some(child) = self.flow.first_child() {
            self.flow.remove(&child);
        }
        self.entries.borrow_mut().clear();

        let mut seen = HashSet::new();
        let mut infos: Vec<gio::AppInfo> = gio::AppInfo::all()
            .into_iter()
            .filter(|info| info.should_show())
            .filter(|info| {
                let id = info
                    .id()
                    .map(|s| s.to_string().to_ascii_lowercase())
                    .unwrap_or_default();
                !matches!(
                    id.as_str(),
                    "com.system76.cosmicsettings.desktop"
                        | "eon-settings.desktop"
                        | "org.freedesktop.ibus.setup.desktop"
                        | "nm-connection-editor.desktop"
                        | "org.freedesktop.malcontentcontrol.desktop"
                )
            })
            .filter(|info| {
                let key = info.name().to_string().to_ascii_lowercase();
                !key.is_empty() && seen.insert(key)
            })
            .collect();

        infos.sort_by_key(|info| info.name().to_string().to_ascii_lowercase());

        for info in infos {
            let name = info.name().to_string();
            let desc = info
                .description()
                .map(|d| d.to_string())
                .unwrap_or_default();
            let search_key = format!("{} {}", name, desc).to_ascii_lowercase();

            let tile = build_app_tile(&info, &name, self.clone());
            self.flow.append(&tile);
            self.entries.borrow_mut().push(AppEntry {
                search_key,
                info,
                tile,
            });
        }
    }

    fn apply_filter(&self, query: &str) {
        let q = query.trim().to_ascii_lowercase();
        let mut visible_count = 0usize;
        for entry in self.entries.borrow().iter() {
            let matches = q.is_empty() || entry.search_key.contains(&q);
            entry.tile.set_visible(matches);
            if matches {
                visible_count += 1;
            }
        }
        self.empty_label.set_visible(visible_count == 0);
    }
}

fn build_app_tile(info: &gio::AppInfo, name: &str, drawer: DrawerApp) -> gtk4::FlowBoxChild {
    let icon = match info.icon() {
        Some(gicon) => Image::from_gicon(&gicon),
        None => Image::from_icon_name("application-x-executable"),
    };
    icon.set_pixel_size(36);
    icon.set_halign(Align::Center);
    icon.set_valign(Align::Center);
    icon.set_vexpand(true);

    let circle = gtk4::Box::new(Orientation::Vertical, 0);
    circle.add_css_class("eon-drawer-icon-circle");
    circle.set_halign(Align::Center);
    circle.set_valign(Align::Center);
    circle.append(&icon);

    let label = Label::new(Some(name));
    label.add_css_class("eon-drawer-app-label");
    label.set_halign(Align::Center);
    label.set_ellipsize(pango::EllipsizeMode::End);
    label.set_max_width_chars(11);
    label.set_lines(1);

    let vbox = gtk4::Box::new(Orientation::Vertical, 5);
    vbox.set_halign(Align::Center);
    vbox.append(&circle);
    vbox.append(&label);

    let btn = Button::builder()
        .child(&vbox)
        .tooltip_text(name)
        .has_frame(false)
        .build();
    btn.add_css_class("eon-drawer-tile-btn");

    let info_clone = info.clone();
    let drawer_click = drawer.clone();
    btn.connect_clicked(move |_| {
        launch_app(&info_clone);
        drawer_click.close();
    });

    // Right-click context menu on every Applications drawer icon
    let rclick = GestureClick::new();
    rclick.set_button(3);
    let btn_ctx = btn.clone();
    let info_ctx = info.clone();
    let name_ctx = name.to_string();
    let drawer_ctx = drawer.clone();
    rclick.connect_pressed(move |gesture, _, _, _| {
        gesture.set_state(EventSequenceState::Claimed);
        let mut items = Vec::new();

        let info_open = info_ctx.clone();
        let drawer_open = drawer_ctx.clone();
        items.push(ContextMenuItem::new(
            "Open",
            "media-playback-start-symbolic",
            move || {
                launch_app(&info_open);
                drawer_open.close();
            },
        ));

        if let Some(desktop_id) = info_ctx.id().map(|s| s.to_string()) {
            let currently_pinned = pins::is_pinned(&pins::load_pins(), &desktop_id);
            if currently_pinned {
                items.push(ContextMenuItem::new(
                    "Unpin from Dock",
                    "list-remove-symbolic",
                    move || {
                        if pins::unpin(&desktop_id) {
                            ipc::send(ipc::SOCK_DOCK, "pins:reload");
                        }
                    },
                ));
            } else {
                items.push(ContextMenuItem::new(
                    "Pin to Dock",
                    "view-pin-symbolic",
                    move || {
                        if pins::pin(&desktop_id) {
                            ipc::send(ipc::SOCK_DOCK, "pins:reload");
                        }
                    },
                ));
            }
        }

        show_context_menu(&btn_ctx, &name_ctx, PositionType::Right, items);
    });
    btn.add_controller(rclick);

    let child = gtk4::FlowBoxChild::new();
    child.set_focusable(false);
    child.set_child(Some(&btn));
    child
}

fn launch_app(info: &gio::AppInfo) {
    if let Err(err) = info.launch(&[], None::<&gio::AppLaunchContext>) {
        eprintln!("[eon-drawer] failed to launch {}: {err}", info.name());
    }
}

fn build_ui(app: &adw::Application) {
    if !app.windows().is_empty() {
        return;
    }
    let _guard = app.hold();
    std::mem::forget(_guard);

    eon_core::init_dark_theme(DRAWER_CSS);
    let drawer = DrawerApp::new(app);

    let drawer_ipc = drawer.clone();
    ipc::listen(ipc::SOCK_DRAWER, move |msg| match msg.as_str() {
        "toggle" => drawer_ipc.toggle(),
        "open" => drawer_ipc.open(),
        "close" => drawer_ipc.close(),
        _ => {}
    });
}

fn main() -> glib::ExitCode {
    if let Some(arg) = std::env::args().nth(1) {
        match arg.as_str() {
            "--toggle" | "toggle" => {
                ipc::send(ipc::SOCK_DRAWER, "toggle");
                return glib::ExitCode::SUCCESS;
            }
            "--open" | "open" => {
                ipc::send(ipc::SOCK_DRAWER, "open");
                return glib::ExitCode::SUCCESS;
            }
            "--close" | "close" => {
                ipc::send(ipc::SOCK_DRAWER, "close");
                return glib::ExitCode::SUCCESS;
            }
            _ => {}
        }
    }
    let Some(_instance_lock) = ipc::acquire_single_instance("eon-drawer") else {
        return glib::ExitCode::SUCCESS;
    };

    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(build_ui);
    app.run()
}
