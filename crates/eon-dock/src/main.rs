mod dock_ring;
mod ring;
mod toplevel;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::Duration;

use eon_core::ipc;
use eon_core::telemetry::{self, TelemetrySnapshot};
use gtk4::gdk::Display;
use gtk4::gio::prelude::AppInfoExt;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Button, GestureClick, IconTheme, Image, Orientation, Overlay, Revealer,
    RevealerTransitionType, gio,
};
use gtk4_layer_shell::{Edge, Layer, LayerShell};
use libadwaita as adw;
use libadwaita::prelude::AdwApplicationWindowExt;

use dock_ring::{DockRingKind, DockRingOverlay, RING_SLOT_SIZE, TileSide};
use ring::TelemetryRingWidget;
use toplevel::{ToplevelClient, ToplevelCmd, ToplevelInfo};

const APP_ID: &str = "org.eonos.Dock";
const DOCK_WIDTH: i32 = 62;
const RING_SIZE: i32 = 46;
const DOCK_CSS: &str = include_str!("../style.css");

struct DockApp {
    icon: &'static str,
    tooltip: &'static str,
    commands: &'static [&'static str],
    app_id_matches: &'static [&'static str],
}

const PINNED_APPS: &[DockApp] = &[
    DockApp {
        icon: "internet-web-browser",
        tooltip: "Browser",
        commands: &["firefox", "chromium", "google-chrome", "epiphany"],
        app_id_matches: &[
            "firefox",
            "chromium",
            "google-chrome",
            "chrome",
            "epiphany",
            "brave",
        ],
    },
    DockApp {
        icon: "system-file-manager",
        tooltip: "Files",
        commands: &["nautilus", "thunar", "pcmanfm-qt", "dolphin"],
        app_id_matches: &[
            "nautilus",
            "org.gnome.nautilus",
            "thunar",
            "pcmanfm",
            "dolphin",
        ],
    },
    DockApp {
        icon: "internet-chat",
        tooltip: "Messages",
        commands: &["telegram-desktop", "signal-desktop", "element-desktop"],
        app_id_matches: &[
            "telegram",
            "org.telegram.desktop",
            "signal",
            "element",
            "discord",
        ],
    },
    DockApp {
        icon: "utilities-terminal",
        tooltip: "Terminal",
        commands: &["foot", "alacritty", "kitty", "xterm"],
        app_id_matches: &[
            "foot",
            "footclient",
            "alacritty",
            "kitty",
            "xterm",
            "cosmic-term",
        ],
    },
];

fn matches_pinned(entry: &DockApp, app_id: &str) -> bool {
    let lower = app_id.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    entry
        .app_id_matches
        .iter()
        .any(|m| lower == *m || lower.contains(m))
}

fn spawn_first_available(commands: &[&str]) {
    for &cmd in commands {
        if Command::new(cmd)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
        {
            return;
        }
    }
    eprintln!("[eon-dock] none of the commands found: {commands:?}");
}

fn resolve_icon_for_app(app_id: &str) -> Image {
    let lower = app_id.trim().to_ascii_lowercase();
    if !lower.is_empty() {
        for info in gio::AppInfo::all() {
            let id_match = info
                .id()
                .map(|s| s.to_string().to_ascii_lowercase())
                .is_some_and(|id| {
                    let stem = id.strip_suffix(".desktop").unwrap_or(&id);
                    stem == lower || stem.ends_with(&format!(".{lower}"))
                });
            let exec_match = info
                .executable()
                .as_deref()
                .and_then(|p| p.file_name())
                .map(|s| s.to_string_lossy().to_ascii_lowercase())
                .is_some_and(|ex| ex == lower);
            if (id_match || exec_match)
                && let Some(gicon) = info.icon()
            {
                let img = Image::from_gicon(&gicon);
                img.set_pixel_size(26);
                return img;
            }
        }
        if let Some(display) = Display::default() {
            let theme = IconTheme::for_display(&display);
            if theme.has_icon(&lower) {
                let img = Image::from_icon_name(&lower);
                img.set_pixel_size(26);
                return img;
            }
        }
    }
    let img = Image::from_icon_name("application-x-executable");
    img.set_pixel_size(26);
    img
}

fn make_dock_button(icon_name: &str, tooltip: &str, pixel_size: i32, css_class: &str) -> Button {
    let icon = Image::from_icon_name(icon_name);
    icon.set_pixel_size(pixel_size);
    make_dock_button_with_image(icon, tooltip, css_class)
}

fn make_dock_button_with_image(icon: Image, tooltip: &str, css_class: &str) -> Button {
    let btn = Button::builder()
        .child(&icon)
        .tooltip_text(tooltip)
        .halign(Align::Center)
        .valign(Align::Center)
        .build();
    btn.add_css_class(css_class);
    btn
}

fn read_tiled_sides() -> HashMap<String, Vec<TileSide>> {
    let mut map: HashMap<String, Vec<TileSide>> = HashMap::new();
    let Ok(runtime) = std::env::var("XDG_RUNTIME_DIR") else {
        return map;
    };
    let Ok(content) = fs::read_to_string(Path::new(&runtime).join("eon-tiled.state")) else {
        return map;
    };
    for line in content.lines() {
        let Some((app_id, side_str)) = line.split_once('\t') else {
            continue;
        };
        let side = match side_str.trim() {
            "left" => TileSide::Left,
            "right" => TileSide::Right,
            _ => continue,
        };
        map.entry(app_id.trim().to_ascii_lowercase())
            .or_default()
            .push(side);
    }
    map
}

fn wrap_with_ring(btn: &Button) -> (Overlay, DockRingOverlay) {
    let ring = DockRingOverlay::new();
    let overlay = Overlay::new();
    overlay.set_size_request(RING_SLOT_SIZE, RING_SLOT_SIZE);
    overlay.set_halign(Align::Center);
    overlay.set_valign(Align::Center);
    overlay.set_child(Some(btn));
    overlay.add_overlay(ring.widget());
    (overlay, ring)
}

fn update_slot_visuals(
    btn: &Button,
    ring: &DockRingOverlay,
    wins: &[&ToplevelInfo],
    tiled: &HashMap<String, Vec<TileSide>>,
) {
    btn.remove_css_class("is-running");
    btn.remove_css_class("is-active");
    btn.remove_css_class("is-minimized");

    if wins.is_empty() {
        ring.set_kind(DockRingKind::Idle);
        return;
    }

    let any_active = wins.iter().any(|w| w.activated && !w.minimized);
    let all_minimized = wins.iter().all(|w| w.minimized);

    btn.add_css_class("is-running");
    if any_active {
        btn.add_css_class("is-active");
    } else if all_minimized {
        btn.add_css_class("is-minimized");
        ring.set_kind(DockRingKind::Minimized);
        return;
    }

    let mut has_left = false;
    let mut has_right = false;
    for w in wins.iter().filter(|w| !w.minimized) {
        let key = w.app_id.trim().to_ascii_lowercase();
        if let Some(sides) = tiled.get(&key) {
            for &s in sides {
                match s {
                    TileSide::Left => has_left = true,
                    TileSide::Right => has_right = true,
                }
            }
        }
    }

    let kind = match (has_left, has_right) {
        (true, false) => DockRingKind::Tiled {
            side: TileSide::Left,
            active: any_active,
        },
        (false, true) => DockRingKind::Tiled {
            side: TileSide::Right,
            active: any_active,
        },
        _ => DockRingKind::Running { active: any_active },
    };
    ring.set_kind(kind);
}

fn dismiss_panels() {
    ipc::send(ipc::SOCK_CONTROL, "close");
    ipc::send(ipc::SOCK_DRAWER, "close");
}

fn handle_app_click(
    wins: &[ToplevelInfo],
    client: &Option<ToplevelClient>,
    fallback_commands: Option<&[&str]>,
) {
    dismiss_panels();

    if let Some(tl) = client
        && !wins.is_empty()
    {
        if let Some(active) = wins.iter().find(|w| w.activated && !w.minimized) {
            tl.send(ToplevelCmd::Minimize(active.id));
        } else if let Some(visible) = wins.iter().find(|w| !w.minimized) {
            tl.send(ToplevelCmd::Activate(visible.id));
        } else if let Some(min) = wins.first() {
            tl.send(ToplevelCmd::Activate(min.id));
        }
        return;
    }

    if let Some(cmds) = fallback_commands {
        spawn_first_available(cmds);
    }
}

#[derive(Clone)]
struct PinnedSlot {
    entry: &'static DockApp,
    btn: Button,
    ring: DockRingOverlay,
}

fn build_ui(app: &adw::Application) {
    eon_core::init_dark_theme(DOCK_CSS);

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("EON Dock")
        .default_width(DOCK_WIDTH)
        .build();
    window.add_css_class("eon-dock-window");

    if gtk4_layer_shell::is_supported() {
        window.init_layer_shell();
        window.set_namespace(Some("eon-dock"));
        window.set_layer(Layer::Top);
        window.set_anchor(Edge::Top, true);
        window.set_anchor(Edge::Bottom, true);
        window.set_anchor(Edge::Left, true);
        window.set_size_request(DOCK_WIDTH, -1);
        window.auto_exclusive_zone_enable();
    } else {
        window.set_default_size(DOCK_WIDTH, 720);
    }

    let root = gtk4::Box::new(Orientation::Vertical, 0);
    root.add_css_class("eon-dock-bar");
    root.set_halign(Align::Fill);
    root.set_vexpand(true);

    // Top: Eon OS 3-zone telemetry ring, morphing smoothly into 34px Power button.
    let ring = TelemetryRingWidget::new(RING_SIZE);
    ring.set_on_click(|| ipc::send(ipc::SOCK_CONTROL, "toggle"));
    ring.set_on_power_click(|| telemetry::run_power_shutdown());

    let reboot_btn = make_dock_button("system-reboot-symbolic", "Reboot", 16, "eon-power-sub-btn");
    reboot_btn.connect_clicked(|_| telemetry::run_power_reboot());

    let lock_btn = make_dock_button("system-lock-screen-symbolic", "Lock", 16, "eon-power-sub-btn");
    lock_btn.connect_clicked(|_| {
        dismiss_panels();
        telemetry::run_power_lock();
    });

    let power_sub_box = gtk4::Box::new(Orientation::Vertical, 10);
    power_sub_box.set_halign(Align::Center);
    power_sub_box.append(&reboot_btn);
    power_sub_box.append(&lock_btn);

    let reboot_rev = Revealer::builder()
        .transition_type(RevealerTransitionType::SlideDown)
        .transition_duration(220)
        .reveal_child(false)
        .child(&power_sub_box)
        .build();

    let ring_wrap = gtk4::Box::new(Orientation::Vertical, 6);
    ring_wrap.add_css_class("eon-dock-top");
    ring_wrap.set_halign(Align::Center);
    ring_wrap.append(ring.widget());
    ring_wrap.append(&reboot_rev);
    root.append(&ring_wrap);

    // Poll clock & telemetry every 2 seconds for the ring.
    let ring_poll = ring.clone();
    glib::timeout_add_seconds_local(2, move || {
        ring_poll.update_snapshot(TelemetrySnapshot::collect());
        glib::ControlFlow::Continue
    });

    // Flexible empty middle spacer (clicking dismisses open Control Center / Drawer).
    let spacer = gtk4::Box::new(Orientation::Vertical, 0);
    spacer.set_vexpand(true);
    spacer.set_hexpand(true);
    spacer.set_can_target(true);
    let spacer_click = GestureClick::new();
    spacer_click.set_button(0);
    spacer_click.connect_pressed(|_, _, _, _| dismiss_panels());
    spacer.add_controller(spacer_click);
    root.append(&spacer);

    // Wayland foreign-toplevel tracker (Ubuntu-style live running windows + split-screen).
    let (tl_client, tl_rx) = match ToplevelClient::spawn() {
        Some((c, rx)) => (Some(c), Some(rx)),
        None => (None, None),
    };
    let current_windows: Rc<RefCell<Vec<ToplevelInfo>>> = Rc::new(RefCell::new(Vec::new()));

    let running_box = gtk4::Box::new(Orientation::Vertical, 10);
    running_box.add_css_class("eon-dock-running");
    running_box.set_halign(Align::Fill);
    running_box.set_visible(false);
    root.append(&running_box);

    let divider = gtk4::Box::new(Orientation::Horizontal, 0);
    divider.add_css_class("eon-dock-divider");
    divider.set_halign(Align::Center);
    divider.set_visible(false);
    root.append(&divider);

    let pinned_box = gtk4::Box::new(Orientation::Vertical, 10);
    pinned_box.add_css_class("eon-dock-apps");
    pinned_box.set_halign(Align::Fill);

    let mut pinned_slots = Vec::new();
    for entry in PINNED_APPS {
        let btn = make_dock_button(entry.icon, entry.tooltip, 26, "eon-dock-btn");
        let (overlay, ring_ov) = wrap_with_ring(&btn);

        let wins_ref = Rc::clone(&current_windows);
        let client_ref = tl_client.clone();
        btn.connect_clicked(move |_| {
            let matched: Vec<ToplevelInfo> = wins_ref
                .borrow()
                .iter()
                .filter(|w| matches_pinned(entry, &w.app_id))
                .cloned()
                .collect();
            handle_app_click(&matched, &client_ref, Some(entry.commands));
        });

        pinned_box.append(&overlay);
        pinned_slots.push(PinnedSlot {
            entry,
            btn,
            ring: ring_ov,
        });
    }
    root.append(&pinned_box);

    if let Some(rx) = tl_rx {
        let wins_store = Rc::clone(&current_windows);
        let last_tiled: Rc<RefCell<HashMap<String, Vec<TileSide>>>> =
            Rc::new(RefCell::new(HashMap::new()));
        let client_for_unpinned = tl_client.clone();
        let running_ref = running_box.clone();
        let divider_ref = divider.clone();

        glib::timeout_add_local(Duration::from_millis(40), move || {
            let mut latest = None;
            while let Ok(snap) = rx.try_recv() {
                latest = Some(snap);
            }
            let tiled = read_tiled_sides();
            let tiled_changed = *last_tiled.borrow() != tiled;
            let wins_changed = latest.as_ref().is_some_and(|s| *wins_store.borrow() != *s);

            if !wins_changed && !tiled_changed {
                return glib::ControlFlow::Continue;
            }
            if let Some(snap) = latest {
                *wins_store.borrow_mut() = snap;
            }
            *last_tiled.borrow_mut() = tiled.clone();
            let snap = wins_store.borrow().clone();

            for slot in &pinned_slots {
                let matched: Vec<&ToplevelInfo> = snap
                    .iter()
                    .filter(|w| matches_pinned(slot.entry, &w.app_id))
                    .collect();
                update_slot_visuals(&slot.btn, &slot.ring, &matched, &tiled);
            }

            while let Some(child) = running_ref.first_child() {
                running_ref.remove(&child);
            }
            let mut groups: Vec<(String, Vec<ToplevelInfo>)> = Vec::new();
            for win in &snap {
                if PINNED_APPS.iter().any(|e| matches_pinned(e, &win.app_id)) {
                    continue;
                }
                let key = if win.app_id.trim().is_empty() {
                    format!("win-{}", win.id)
                } else {
                    win.app_id.trim().to_ascii_lowercase()
                };
                if let Some((_, list)) = groups.iter_mut().find(|(k, _)| k == &key) {
                    list.push(win.clone());
                } else {
                    groups.push((key, vec![win.clone()]));
                }
            }

            let has_unpinned = !groups.is_empty();
            running_ref.set_visible(has_unpinned);
            divider_ref.set_visible(has_unpinned);

            for (_, group_wins) in groups {
                let first = &group_wins[0];
                let tooltip = if first.title.trim().is_empty() {
                    first.app_id.clone()
                } else {
                    first.title.clone()
                };
                let icon = resolve_icon_for_app(&first.app_id);
                let btn = make_dock_button_with_image(icon, &tooltip, "eon-dock-btn");
                let (overlay, ring_ov) = wrap_with_ring(&btn);
                let refs: Vec<&ToplevelInfo> = group_wins.iter().collect();
                update_slot_visuals(&btn, &ring_ov, &refs, &tiled);

                let wins_click = group_wins.clone();
                let tl = client_for_unpinned.clone();
                btn.connect_clicked(move |_| handle_app_click(&wins_click, &tl, None));
                running_ref.append(&overlay);
            }

            glib::ControlFlow::Continue
        });
    }

    // Bottom: circular App Launcher button triggering `eon-drawer` over IPC.
    let launcher_wrap = gtk4::Box::new(Orientation::Vertical, 0);
    launcher_wrap.add_css_class("eon-dock-bottom");
    launcher_wrap.set_halign(Align::Center);
    let launcher =
        make_dock_button("view-app-grid-symbolic", "Applications", 20, "eon-launcher-btn");
    launcher.connect_clicked(|_| ipc::send(ipc::SOCK_DRAWER, "toggle"));
    launcher_wrap.append(&launcher);
    root.append(&launcher_wrap);

    // Listen for state updates from `eon-control` and `eon-drawer`.
    let ring_ipc = ring.clone();
    let reboot_ipc = reboot_rev.clone();
    let launcher_ipc = launcher.clone();
    ipc::listen(ipc::SOCK_DOCK, move |msg| match msg.as_str() {
        "control:open" => {
            ring_ipc.set_power_mode(true);
            reboot_ipc.set_reveal_child(true);
        }
        "control:closed" => {
            ring_ipc.set_power_mode(false);
            reboot_ipc.set_reveal_child(false);
        }
        "drawer:open" => {
            launcher_ipc.add_css_class("is-open");
        }
        "drawer:closed" => {
            launcher_ipc.remove_css_class("is-open");
        }
        _ => {}
    });

    window.set_content(Some(&root));
    window.present();
}

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(build_ui);
    app.run()
}
