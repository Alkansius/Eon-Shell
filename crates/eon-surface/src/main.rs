//! EON Surface: standalone Wayland Layer::Background wallpaper daemon.

use std::path::{Path, PathBuf};

use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{ContentFit, Picture, Window};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use libadwaita as adw;

const APP_ID: &str = "org.eonos.Surface";
const SURFACE_CSS: &str = "window.eon-wallpaper-window { background-color: #000000; }";

const WALLPAPER_CANDIDATES: &[&str] = &[
    "/workspace/assets/wallpapers/default.png",
    "/usr/share/backgrounds/eon-os/default.png",
    "/usr/share/backgrounds/eon-os/1.png",
    "/usr/share/backgrounds/eon/1.png",
];

fn resolve_wallpaper() -> Option<PathBuf> {
    if let Ok(env_path) = std::env::var("EON_WALLPAPER") {
        let p = PathBuf::from(env_path);
        if p.is_file() {
            return Some(p);
        }
    }
    WALLPAPER_CANDIDATES
        .iter()
        .map(PathBuf::from)
        .find(|p| Path::new(p).is_file())
}

fn build_ui(app: &adw::Application) {
    eon_core::init_dark_theme(SURFACE_CSS);

    let win = Window::builder()
        .application(app)
        .decorated(false)
        .build();
    win.add_css_class("eon-wallpaper-window");

    if gtk4_layer_shell::is_supported() {
        win.init_layer_shell();
        win.set_namespace(Some("eon-surface"));
        win.set_layer(Layer::Background);
        win.set_anchor(Edge::Top, true);
        win.set_anchor(Edge::Bottom, true);
        win.set_anchor(Edge::Left, true);
        win.set_anchor(Edge::Right, true);
        win.set_exclusive_zone(-1);
        win.set_keyboard_mode(KeyboardMode::None);
    }

    if let Some(path) = resolve_wallpaper() {
        let picture = Picture::for_filename(path);
        picture.set_content_fit(ContentFit::Cover);
        picture.set_can_shrink(true);
        picture.set_hexpand(true);
        picture.set_vexpand(true);
        win.set_child(Some(&picture));
    }

    win.present();
}

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(build_ui);
    app.run()
}
