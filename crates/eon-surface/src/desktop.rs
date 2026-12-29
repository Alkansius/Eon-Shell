//! Free-positioned `~/Desktop` files/folders canvas, drag-and-drop,
//! right-click context menus, and Cut/Copy/Paste support for EON Surface.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;

use eon_core::clipboard::{ClipboardService, FileClipOp, FileClipboard};
use eon_core::menu::{ContextMenuItem, show_context_menu, show_context_menu_at};
use gtk4::gdk::{Key, ModifierType};
use gtk4::gio::prelude::{FileExt, FileMonitorExt};
use gtk4::glib;
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, Entry, EventControllerKey, EventSequenceState, Fixed,
    GestureClick, GestureDrag, Image, Label, Orientation, PositionType, Window, gio,
};
use libadwaita as adw;
use serde::{Deserialize, Serialize};

const ITEM_W: f64 = 92.0;
const ITEM_H: f64 = 96.0;
const MIN_X: f64 = 78.0; // Clears 62px eon-dock + 16px margin
const MIN_Y: f64 = 18.0;
const EDGE_PAD: f64 = 16.0;
const GRID_START_X: f64 = 84.0;
const GRID_START_Y: f64 = 22.0;
const GRID_STEP_X: f64 = 104.0;
const GRID_STEP_Y: f64 = 108.0;
const DRAG_THRESHOLD: f64 = 6.0;
const BADGE_CENTER_Y: f64 = 33.0;
const DROP_RADIUS: f64 = 24.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DesktopPos {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lang {
    En,
    Uk,
    Pl,
    De,
    Fr,
    Cs,
    PtBr,
}

fn detect_lang() -> Lang {
    for var in ["LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG"] {
        if let Ok(val) = std::env::var(var) {
            let low = val.trim().to_ascii_lowercase();
            if low.is_empty() || low == "c" || low == "posix" {
                continue;
            }
            if low.starts_with("uk") {
                return Lang::Uk;
            }
            if low.starts_with("pl") {
                return Lang::Pl;
            }
            if low.starts_with("de") {
                return Lang::De;
            }
            if low.starts_with("fr") {
                return Lang::Fr;
            }
            if low.starts_with("cs") {
                return Lang::Cs;
            }
            if low.starts_with("pt") {
                return Lang::PtBr;
            }
            if low.starts_with("en") {
                return Lang::En;
            }
        }
    }
    Lang::En
}

pub fn tr(key: &'static str) -> &'static str {
    match detect_lang() {
        Lang::Uk => match key {
            "New Text File" => "Новий текстовий файл",
            "New Folder" => "Нова тека",
            "Display Settings" => "Налаштування дисплея",
            "Personalization" => "Персоналізація",
            "New Document" => "Новий документ",
            "Create" => "Створити",
            "Cancel" => "Скасувати",
            "Rename" => "Перейменувати",
            "Rename..." => "Перейменувати…",
            "Open" => "Відкрити",
            "Move to Trash" => "У кошик",
            "File name" => "Назва файлу",
            "Folder name" => "Назва теки",
            "Cut" => "Вирізати",
            "Copy" => "Копіювати",
            "Paste" => "Вставити",
            "Paste into Folder" => "Вставити в теку",
            "Arrange Icons" => "Упорядкувати іконки",
            "copy" => "копія",
            _ => key,
        },
        Lang::Pl => match key {
            "New Text File" => "Nowy plik tekstowy",
            "New Folder" => "Nowy folder",
            "Display Settings" => "Ustawienia ekranu",
            "Personalization" => "Personalizacja",
            "New Document" => "Nowy dokument",
            "Create" => "Utwórz",
            "Cancel" => "Anuluj",
            "Rename" => "Zmień nazwę",
            "Rename..." => "Zmień nazwę…",
            "Open" => "Otwórz",
            "Move to Trash" => "Przenieś do kosza",
            "File name" => "Nazwa pliku",
            "Folder name" => "Nazwa folderu",
            "Cut" => "Wytnij",
            "Copy" => "Kopiuj",
            "Paste" => "Wklej",
            "Paste into Folder" => "Wklej do folderu",
            "Arrange Icons" => "Uporządkuj ikony",
            "copy" => "kopia",
            _ => key,
        },
        Lang::De => match key {
            "New Text File" => "Neue Textdatei",
            "New Folder" => "Neuer Ordner",
            "Display Settings" => "Anzeigeeinstellungen",
            "Personalization" => "Personalisierung",
            "New Document" => "Neues Dokument",
            "Create" => "Erstellen",
            "Cancel" => "Abbrechen",
            "Rename" => "Umbenennen",
            "Rename..." => "Umbenennen…",
            "Open" => "Öffnen",
            "Move to Trash" => "In den Papierkorb",
            "File name" => "Dateiname",
            "Folder name" => "Ordnername",
            "Cut" => "Ausschneiden",
            "Copy" => "Kopieren",
            "Paste" => "Einfügen",
            "Paste into Folder" => "In Ordner einfügen",
            "Arrange Icons" => "Symbole anordnen",
            "copy" => "Kopie",
            _ => key,
        },
        Lang::Fr => match key {
            "New Text File" => "Nouveau fichier texte",
            "New Folder" => "Nouveau dossier",
            "Display Settings" => "Paramètres d'affichage",
            "Personalization" => "Personnalisation",
            "New Document" => "Nouveau document",
            "Create" => "Créer",
            "Cancel" => "Annuler",
            "Rename" => "Renommer",
            "Rename..." => "Renommer…",
            "Open" => "Ouvrir",
            "Move to Trash" => "Mettre à la corbeille",
            "File name" => "Nom du fichier",
            "Folder name" => "Nom du dossier",
            "Cut" => "Couper",
            "Copy" => "Copier",
            "Paste" => "Coller",
            "Paste into Folder" => "Coller dans le dossier",
            "Arrange Icons" => "Organiser les icônes",
            "copy" => "copie",
            _ => key,
        },
        Lang::Cs => match key {
            "New Text File" => "Nový textový soubor",
            "New Folder" => "Nová složka",
            "Display Settings" => "Nastavení displeje",
            "Personalization" => "Přizpůsobení",
            "New Document" => "Nový dokument",
            "Create" => "Vytvořit",
            "Cancel" => "Zrušit",
            "Rename" => "Přejmenovat",
            "Rename..." => "Přejmenovat…",
            "Open" => "Otevřít",
            "Move to Trash" => "Přesunout do koše",
            "File name" => "Název souboru",
            "Folder name" => "Název složky",
            "Cut" => "Vyjmout",
            "Copy" => "Kopírovat",
            "Paste" => "Vložit",
            "Paste into Folder" => "Vložit do složky",
            "Arrange Icons" => "Seřadit ikony",
            "copy" => "kopie",
            _ => key,
        },
        Lang::PtBr => match key {
            "New Text File" => "Novo arquivo de texto",
            "New Folder" => "Nova pasta",
            "Display Settings" => "Configurações de tela",
            "Personalization" => "Personalização",
            "New Document" => "Novo documento",
            "Create" => "Criar",
            "Cancel" => "Cancelar",
            "Rename" => "Renomear",
            "Rename..." => "Renomear…",
            "Open" => "Abrir",
            "Move to Trash" => "Mover para a lixeira",
            "File name" => "Nome do arquivo",
            "Folder name" => "Nome da pasta",
            "Cut" => "Recortar",
            "Copy" => "Copiar",
            "Paste" => "Colar",
            "Paste into Folder" => "Colar na pasta",
            "Arrange Icons" => "Organizar ícones",
            "copy" => "cópia",
            _ => key,
        },
        Lang::En => match key {
            "Rename..." => "Rename…",
            _ => key,
        },
    }
}

fn xdg_config_home() -> PathBuf {
    if let Ok(cfg) = std::env::var("XDG_CONFIG_HOME")
        && !cfg.trim().is_empty()
    {
        return PathBuf::from(cfg);
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return PathBuf::from(home).join(".config");
    }
    PathBuf::from("/tmp")
}

fn positions_file_path() -> PathBuf {
    xdg_config_home()
        .join("eon-de")
        .join("desktop-positions.json")
}

fn load_positions() -> HashMap<String, DesktopPos> {
    let path = positions_file_path();
    let Ok(raw) = fs::read_to_string(path) else {
        return HashMap::new();
    };
    serde_json::from_str::<HashMap<String, DesktopPos>>(&raw).unwrap_or_default()
}

fn save_positions(map: &HashMap<String, DesktopPos>) {
    let path = positions_file_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    if let Ok(json) = serde_json::to_string_pretty(map)
        && fs::write(&tmp, json).is_ok()
    {
        let _ = fs::rename(&tmp, &path);
    }
}

pub fn clamp_pos(pos: DesktopPos, canvas_w: f64, canvas_h: f64) -> DesktopPos {
    let x = if canvas_w < 200.0 {
        pos.x.max(MIN_X)
    } else {
        let max_x = (canvas_w - ITEM_W - EDGE_PAD).max(MIN_X);
        pos.x.clamp(MIN_X, max_x)
    };
    let y = if canvas_h < 200.0 {
        pos.y.max(MIN_Y)
    } else {
        let max_y = (canvas_h - ITEM_H - EDGE_PAD).max(MIN_Y);
        pos.y.clamp(MIN_Y, max_y)
    };
    DesktopPos { x, y }
}

pub fn next_free_slot(occupied: &[DesktopPos], canvas_w: f64, canvas_h: f64) -> DesktopPos {
    let rows = if canvas_h >= 200.0 {
        (((canvas_h - GRID_START_Y - EDGE_PAD) / GRID_STEP_Y).floor() as usize).max(4)
    } else {
        6
    };
    let max_cols = if canvas_w >= 200.0 {
        (((canvas_w - GRID_START_X - EDGE_PAD) / GRID_STEP_X).floor() as usize).max(1)
    } else {
        16
    };

    for col in 0..max_cols {
        for row in 0..rows {
            let sx = GRID_START_X + (col as f64) * GRID_STEP_X;
            let sy = GRID_START_Y + (row as f64) * GRID_STEP_Y;
            let taken = occupied
                .iter()
                .any(|o| (o.x - sx).abs() < 74.0 && (o.y - sy).abs() < 78.0);
            if !taken {
                return clamp_pos(DesktopPos { x: sx, y: sy }, canvas_w, canvas_h);
            }
        }
    }

    let fallback_col = occupied.len() / rows;
    let fallback_row = occupied.len() % rows;
    clamp_pos(
        DesktopPos {
            x: GRID_START_X + (fallback_col as f64) * GRID_STEP_X,
            y: GRID_START_Y + (fallback_row as f64) * GRID_STEP_Y,
        },
        canvas_w,
        canvas_h,
    )
}

pub fn unique_copy_destination(target_dir: &Path, name: &str, copy_word: &str) -> PathBuf {
    let direct = target_dir.join(name);
    if !direct.exists() && fs::symlink_metadata(&direct).is_err() {
        return direct;
    }

    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    };

    let first = target_dir.join(format!("{stem} ({copy_word}){ext}"));
    if !first.exists() && fs::symlink_metadata(&first).is_err() {
        return first;
    }

    for n in 2..=999 {
        let candidate = target_dir.join(format!("{stem} ({copy_word} {n}){ext}"));
        if !candidate.exists() && fs::symlink_metadata(&candidate).is_err() {
            return candidate;
        }
    }
    direct
}

fn copy_path_recursive(src: &Path, dst: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        let target = fs::read_link(src)?;
        std::os::unix::fs::symlink(target, dst)?;
        return Ok(());
    }
    if meta.is_file() {
        fs::copy(src, dst)?;
        return Ok(());
    }
    if meta.is_dir() {
        // Guard against copying a directory into itself or one of its descendants.
        if let (Ok(canon_src), Some(dst_parent)) = (fs::canonicalize(src), dst.parent())
            && let Ok(canon_dst_parent) = fs::canonicalize(dst_parent)
            && canon_dst_parent.starts_with(&canon_src)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "cannot copy directory into itself",
            ));
        }
        fs::create_dir_all(dst)?;
        for ent in fs::read_dir(src)? {
            let ent = ent?;
            copy_path_recursive(&ent.path(), &dst.join(ent.file_name()))?;
        }
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "unsupported file type",
    ))
}

fn move_path_to(src: &Path, dst: &Path) -> io::Result<()> {
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(err) if err.raw_os_error() == Some(libc::EXDEV) => {
            copy_path_recursive(src, dst)?;
            if fs::symlink_metadata(src)?.is_dir() {
                fs::remove_dir_all(src)?;
            } else {
                fs::remove_file(src)?;
            }
            Ok(())
        }
        Err(err) => Err(err),
    }
}

pub fn paste_files_into(clip: &FileClipboard, target_dir: &Path, copy_word: &str) -> Vec<PathBuf> {
    let _ = fs::create_dir_all(target_dir);
    let mut created = Vec::new();
    for src in &clip.paths {
        let Ok(meta) = fs::symlink_metadata(src) else {
            continue;
        };
        let Some(name) = src.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        match clip.op {
            FileClipOp::Copy => {
                let dst = unique_copy_destination(target_dir, name, copy_word);
                if copy_path_recursive(src, &dst).is_ok() {
                    created.push(dst);
                }
            }
            FileClipOp::Cut => {
                if src.parent() == Some(target_dir) {
                    // Safe no-op when cutting & pasting into the exact same folder.
                    continue;
                }
                if meta.is_dir()
                    && let (Ok(canon_src), Ok(canon_dst)) =
                        (fs::canonicalize(src), fs::canonicalize(target_dir))
                    && canon_dst.starts_with(&canon_src)
                {
                    continue;
                }
                let dst = unique_copy_destination(target_dir, name, copy_word);
                if move_path_to(src, &dst).is_ok() {
                    created.push(dst);
                }
            }
        }
    }
    created
}

pub fn xdg_desktop_dir() -> PathBuf {
    if let Ok(override_dir) = std::env::var("EON_DESKTOP_DIR")
        && !override_dir.trim().is_empty()
    {
        return PathBuf::from(override_dir);
    }

    let home = std::env::var("HOME")
        .ok()
        .filter(|h| !h.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));

    let config_home = xdg_config_home();

    if let Ok(content) = fs::read_to_string(config_home.join("user-dirs.dirs")) {
        for line in content.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("XDG_DESKTOP_DIR=") {
                let raw = rest.trim().trim_matches('"');
                if !raw.is_empty() {
                    let expanded = if let Some(rel) = raw.strip_prefix("$HOME/") {
                        home.join(rel)
                    } else if raw == "$HOME" {
                        home.clone()
                    } else {
                        PathBuf::from(raw)
                    };
                    if expanded != home {
                        return expanded;
                    }
                }
            }
        }
    }

    home.join("Desktop")
}

fn next_unique_name(dir: &Path, base: &str, ext: &str) -> String {
    let candidate = format!("{base}{ext}");
    if !dir.join(&candidate).exists() {
        return candidate;
    }
    for n in 2..=999 {
        let numbered = format!("{base} {n}{ext}");
        if !dir.join(&numbered).exists() {
            return numbered;
        }
    }
    format!("{base}{ext}")
}

fn spawn_detached(cmd: &str, args: &[&str]) {
    let _ = Command::new(cmd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn open_eon_settings(panel: &str) {
    for bin in [
        "eon-settings",
        "/usr/local/bin/eon-settings",
        "/workspace/build/bin/eon-settings",
    ] {
        if Command::new(bin)
            .arg(panel)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
        {
            return;
        }
    }
}

fn open_desktop_path(path: &Path) {
    if path.is_dir() {
        let s = path.to_string_lossy().to_string();
        spawn_detached("nautilus", &[&s]);
        return;
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(
        ext.as_str(),
        "txt" | "md" | "log" | "json" | "toml" | "yaml" | "yml" | "ini" | "conf" | "sh"
    ) {
        for editor in ["gnome-text-editor", "xdg-open"] {
            if Command::new(editor)
                .arg(path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .is_ok()
            {
                return;
            }
        }
    }

    let uri = gio::File::for_path(path).uri();
    if gio::AppInfo::launch_default_for_uri(uri.as_str(), gio::AppLaunchContext::NONE).is_err() {
        let s = path.to_string_lossy().to_string();
        spawn_detached("xdg-open", &[&s]);
    }
}

fn show_name_dialog<F>(
    app: &adw::Application,
    title: &str,
    placeholder: &str,
    initial_name: &str,
    confirm_label: &str,
    select_stem_only: bool,
    on_confirm: F,
) where
    F: Fn(String) + 'static,
{
    let dlg = Window::builder()
        .application(app)
        .title(title)
        .default_width(340)
        .resizable(false)
        .build();
    dlg.add_css_class("eon-desktop-dialog");

    let root = GtkBox::new(Orientation::Vertical, 12);
    root.add_css_class("eon-desktop-dialog-box");
    root.set_margin_top(16);
    root.set_margin_bottom(16);
    root.set_margin_start(18);
    root.set_margin_end(18);

    let title_lbl = Label::new(Some(title));
    title_lbl.add_css_class("eon-desktop-dialog-title");
    title_lbl.set_halign(Align::Start);

    let entry = Entry::new();
    entry.add_css_class("eon-desktop-dialog-entry");
    entry.set_placeholder_text(Some(placeholder));
    entry.set_text(initial_name);

    let actions = GtkBox::new(Orientation::Horizontal, 8);
    actions.set_halign(Align::End);
    actions.set_margin_top(4);

    let cancel_btn = Button::with_label(tr("Cancel"));
    cancel_btn.add_css_class("eon-desktop-dialog-btn");

    let ok_btn = Button::with_label(confirm_label);
    ok_btn.add_css_class("eon-desktop-dialog-btn");
    ok_btn.add_css_class("is-primary");

    actions.append(&cancel_btn);
    actions.append(&ok_btn);

    root.append(&title_lbl);
    root.append(&entry);
    root.append(&actions);
    dlg.set_child(Some(&root));

    let on_confirm = Rc::new(on_confirm);

    let submit = {
        let entry_s = entry.clone();
        let dlg_s = dlg.clone();
        let cb_s = Rc::clone(&on_confirm);
        Rc::new(move || {
            let name = entry_s.text().trim().to_string();
            if name.is_empty() || name == "." || name == ".." || name.contains('/') {
                return;
            }
            cb_s(name);
            dlg_s.close();
        })
    };

    {
        let dlg_c = dlg.clone();
        cancel_btn.connect_clicked(move |_| dlg_c.close());
    }
    {
        let submit_ok = Rc::clone(&submit);
        ok_btn.connect_clicked(move |_| submit_ok());
    }
    {
        let submit_ent = Rc::clone(&submit);
        entry.connect_activate(move |_| submit_ent());
    }
    {
        let key_ctrl = EventControllerKey::new();
        let dlg_k = dlg.clone();
        key_ctrl.connect_key_pressed(move |_, key, _, _| {
            if key == Key::Escape {
                dlg_k.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        dlg.add_controller(key_ctrl);
    }

    dlg.present();
    entry.grab_focus();
    if select_stem_only
        && let Some(dot) = initial_name.rfind('.')
        && dot > 0
    {
        let char_end = initial_name[..dot].chars().count() as i32;
        entry.select_region(0, char_end);
    } else {
        entry.select_region(0, -1);
    }
}

#[derive(Clone)]
struct DesktopEntry {
    path: PathBuf,
    name: String,
    is_dir: bool,
    icon: gio::Icon,
}

#[derive(Clone)]
struct PlacedItem {
    entry: DesktopEntry,
    widget: GtkBox,
    pos: DesktopPos,
}

struct DragState {
    name: String,
    item_start: DesktopPos,
    pointer_start: (f64, f64),
    active: bool,
    drop_target: Option<String>,
}

fn collect_desktop_entries(dir: &Path) -> Vec<DesktopEntry> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for ent in rd.flatten() {
        let path = ent.path();
        let Some(name) = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_string())
        else {
            continue;
        };
        if name.is_empty() || name.starts_with('.') {
            continue;
        }
        let is_dir = path.is_dir();
        let gfile = gio::File::for_path(&path);
        let icon = gfile
            .query_info(
                "standard::icon",
                gio::FileQueryInfoFlags::NONE,
                gio::Cancellable::NONE,
            )
            .ok()
            .and_then(|info| info.icon())
            .unwrap_or_else(|| {
                if is_dir {
                    gio::ThemedIcon::from_names(&["folder", "inode-directory"]).upcast()
                } else {
                    gio::ThemedIcon::from_names(&["text-x-generic", "application-octet-stream"])
                        .upcast()
                }
            });

        entries.push(DesktopEntry {
            path,
            name,
            is_dir,
            icon,
        });
    }

    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    entries
}

fn build_item_widget(entry: &DesktopEntry) -> GtkBox {
    let badge = GtkBox::new(Orientation::Vertical, 0);
    badge.add_css_class("eon-desktop-item-badge");
    badge.set_halign(Align::Center);
    badge.set_valign(Align::Center);

    let img = Image::from_gicon(&entry.icon);
    img.set_pixel_size(34);
    img.set_halign(Align::Center);
    img.set_valign(Align::Center);
    img.set_vexpand(true);
    badge.append(&img);

    let name_lbl = Label::new(Some(&entry.name));
    name_lbl.add_css_class("eon-desktop-drive-name");
    name_lbl.set_halign(Align::Center);
    name_lbl.set_justify(gtk4::Justification::Center);
    name_lbl.set_wrap(true);
    name_lbl.set_wrap_mode(pango::WrapMode::WordChar);
    name_lbl.set_lines(2);
    name_lbl.set_max_width_chars(12);
    name_lbl.set_ellipsize(pango::EllipsizeMode::End);

    let root = GtkBox::new(Orientation::Vertical, 4);
    root.add_css_class("eon-desktop-item");
    root.set_size_request(ITEM_W as i32, -1);
    root.set_halign(Align::Start);
    root.set_valign(Align::Start);
    root.set_tooltip_text(Some(&entry.name));
    root.append(&badge);
    root.append(&name_lbl);
    root
}

#[derive(Clone)]
pub struct DesktopController {
    canvas: Fixed,
    app: adw::Application,
    dir: PathBuf,
    clipboard: Option<ClipboardService>,
    items: Rc<RefCell<Vec<PlacedItem>>>,
    positions: Rc<RefCell<HashMap<String, DesktopPos>>>,
    selected: Rc<RefCell<Option<String>>>,
    drag: Rc<RefCell<Option<DragState>>>,
    suppress_next_click: Rc<Cell<bool>>,
    last_sig: Rc<RefCell<Vec<String>>>,
}

impl DesktopController {
    fn canvas_size(&self) -> (f64, f64) {
        (self.canvas.width() as f64, self.canvas.height() as f64)
    }

    fn hit_test(&self, x: f64, y: f64) -> Option<PlacedItem> {
        let items = self.items.borrow();
        for item in items.iter().rev() {
            let w = (item.widget.width() as f64).max(ITEM_W);
            let h = (item.widget.height() as f64).max(ITEM_H);
            if x >= item.pos.x && x <= item.pos.x + w && y >= item.pos.y && y <= item.pos.y + h {
                return Some(item.clone());
            }
        }
        None
    }

    fn find_item_by_name(&self, name: &str) -> Option<PlacedItem> {
        self.items
            .borrow()
            .iter()
            .find(|it| it.entry.name == name)
            .cloned()
    }

    fn set_selected(&self, name: Option<String>) {
        if *self.selected.borrow() == name {
            return;
        }
        *self.selected.borrow_mut() = name.clone();
        for item in self.items.borrow().iter() {
            if name.as_deref() == Some(item.entry.name.as_str()) {
                item.widget.add_css_class("is-selected");
            } else {
                item.widget.remove_css_class("is-selected");
            }
        }
    }

    fn selected_entry(&self) -> Option<DesktopEntry> {
        let name = self.selected.borrow().clone()?;
        self.items
            .borrow()
            .iter()
            .find(|it| it.entry.name == name)
            .map(|it| it.entry.clone())
    }

    pub fn sync_cut_styles(&self) {
        let cut: HashSet<PathBuf> = self
            .clipboard
            .as_ref()
            .map(|c| c.cut_paths())
            .unwrap_or_default();
        for item in self.items.borrow().iter() {
            if cut.contains(&item.entry.path) {
                item.widget.add_css_class("is-cut");
            } else {
                item.widget.remove_css_class("is-cut");
            }
        }
    }

    pub fn refresh(&self) {
        if self.drag.borrow().as_ref().is_some_and(|d| d.active) {
            return;
        }
        let entries = collect_desktop_entries(&self.dir);
        let sig: Vec<String> = entries
            .iter()
            .map(|e| format!("{}|{}", e.name, e.is_dir))
            .collect();
        if *self.last_sig.borrow() == sig && self.items.borrow().len() == entries.len() {
            self.sync_cut_styles();
            return;
        }
        *self.last_sig.borrow_mut() = sig;

        let (cw, ch) = self.canvas_size();
        let mut pos_map = self.positions.borrow_mut();
        let present: HashSet<String> = entries.iter().map(|e| e.name.clone()).collect();
        let before_len = pos_map.len();
        pos_map.retain(|k, _| present.contains(k));
        let mut dirty = pos_map.len() != before_len;

        let mut occupied: Vec<DesktopPos> = entries
            .iter()
            .filter_map(|e| pos_map.get(&e.name).copied())
            .map(|p| clamp_pos(p, cw, ch))
            .collect();

        let mut placed = Vec::with_capacity(entries.len());
        let old_items = self.items.borrow().clone();
        for old in old_items {
            self.canvas.remove(&old.widget);
        }

        let sel_name = self.selected.borrow().clone();
        for entry in entries {
            let pos = if let Some(saved) = pos_map.get(&entry.name).copied() {
                clamp_pos(saved, cw, ch)
            } else {
                let slot = next_free_slot(&occupied, cw, ch);
                pos_map.insert(entry.name.clone(), slot);
                occupied.push(slot);
                dirty = true;
                slot
            };

            let widget = build_item_widget(&entry);
            if sel_name.as_deref() == Some(entry.name.as_str()) {
                widget.add_css_class("is-selected");
            }
            self.canvas.put(&widget, pos.x, pos.y);
            placed.push(PlacedItem { entry, widget, pos });
        }

        if sel_name
            .as_deref()
            .is_some_and(|n| !present.contains(n))
        {
            *self.selected.borrow_mut() = None;
        }

        if dirty {
            save_positions(&pos_map);
        }
        drop(pos_map);

        *self.items.borrow_mut() = placed;
        self.sync_cut_styles();
    }

    pub fn clamp_existing_items(&self) {
        let (cw, ch) = self.canvas_size();
        if cw < 200.0 || ch < 200.0 {
            return;
        }
        let mut dirty = false;
        let mut pos_map = self.positions.borrow_mut();
        for item in self.items.borrow_mut().iter_mut() {
            let clamped = clamp_pos(item.pos, cw, ch);
            if (clamped.x - item.pos.x).abs() > 0.5 || (clamped.y - item.pos.y).abs() > 0.5 {
                item.pos = clamped;
                self.canvas.move_(&item.widget, clamped.x, clamped.y);
                pos_map.insert(item.entry.name.clone(), clamped);
                dirty = true;
            }
        }
        if dirty {
            save_positions(&pos_map);
        }
    }

    pub fn arrange_icons(&self) {
        let (cw, ch) = self.canvas_size();
        let mut entries = collect_desktop_entries(&self.dir);
        entries.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });

        let mut new_map: HashMap<String, DesktopPos> = HashMap::new();
        let mut occupied: Vec<DesktopPos> = Vec::new();
        for entry in &entries {
            let slot = next_free_slot(&occupied, cw, ch);
            new_map.insert(entry.name.clone(), slot);
            occupied.push(slot);
        }

        *self.positions.borrow_mut() = new_map.clone();
        save_positions(&new_map);

        let mut items = self.items.borrow_mut();
        items.sort_by(|a, b| {
            b.entry
                .is_dir
                .cmp(&a.entry.is_dir)
                .then_with(|| {
                    a.entry
                        .name
                        .to_lowercase()
                        .cmp(&b.entry.name.to_lowercase())
                })
        });
        for item in items.iter_mut() {
            if let Some(&pos) = new_map.get(&item.entry.name) {
                item.pos = pos;
                self.canvas.move_(&item.widget, pos.x, pos.y);
            }
        }
    }

    fn seed_position(&self, name: &str, pos: DesktopPos) {
        let (cw, ch) = self.canvas_size();
        let clamped = clamp_pos(
            DesktopPos {
                x: pos.x.round(),
                y: pos.y.round(),
            },
            cw,
            ch,
        );
        let mut map = self.positions.borrow_mut();
        map.insert(name.to_string(), clamped);
        save_positions(&map);
    }

    fn rename_entry(&self, entry: &DesktopEntry) {
        let src = entry.path.clone();
        let old_name = entry.name.clone();
        let is_dir = entry.is_dir;
        let ctrl = self.clone();
        show_name_dialog(
            &self.app,
            tr("Rename"),
            if is_dir {
                tr("Folder name")
            } else {
                tr("File name")
            },
            &entry.name,
            tr("Rename"),
            !is_dir,
            move |new_name| {
                if let Some(parent) = src.parent() {
                    let dst = parent.join(&new_name);
                    if dst != src && !dst.exists() {
                        {
                            let mut map = ctrl.positions.borrow_mut();
                            if let Some(pos) = map.remove(&old_name) {
                                map.insert(new_name.clone(), pos);
                                save_positions(&map);
                            }
                        }
                        if fs::rename(&src, &dst).is_ok() {
                            *ctrl.selected.borrow_mut() = Some(new_name);
                            ctrl.refresh();
                        }
                    }
                }
            },
        );
    }

    fn trash_entry(&self, path: &Path) {
        let gfile = gio::File::for_path(path);
        if gfile.trash(gio::Cancellable::NONE).is_err() {
            if path.is_dir() {
                let _ = fs::remove_dir_all(path);
            } else {
                let _ = fs::remove_file(path);
            }
        }
        self.refresh();
    }

    fn paste_into_desktop(&self, anchor_xy: Option<(f64, f64)>) {
        let Some(ref cb) = self.clipboard else {
            return;
        };
        let Some(clip) = cb.read_files() else {
            return;
        };
        let created = paste_files_into(&clip, &self.dir, tr("copy"));
        if !created.is_empty() {
            let (cw, ch) = self.canvas_size();
            let mut map = self.positions.borrow_mut();
            if let Some((ax, ay)) = anchor_xy {
                let mut cur_x = ax - ITEM_W * 0.5;
                let mut cur_y = ay - ITEM_H * 0.5;
                let max_y = if ch >= 200.0 {
                    (ch - ITEM_H - EDGE_PAD).max(MIN_Y)
                } else {
                    600.0
                };
                for p in &created {
                    if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                        let pos = clamp_pos(
                            DesktopPos {
                                x: cur_x.round(),
                                y: cur_y.round(),
                            },
                            cw,
                            ch,
                        );
                        map.insert(name.to_string(), pos);
                        cur_y += GRID_STEP_Y;
                        if cur_y > max_y {
                            cur_y = GRID_START_Y;
                            cur_x += GRID_STEP_X;
                        }
                    }
                }
                save_positions(&map);
            }
            drop(map);
            if clip.op == FileClipOp::Cut {
                cb.clear();
            }
            if let Some(first) = created.first().and_then(|p| p.file_name()).and_then(|n| n.to_str()) {
                *self.selected.borrow_mut() = Some(first.to_string());
            }
            self.refresh();
        }
    }

    fn paste_into_folder(&self, folder: &Path) {
        let Some(ref cb) = self.clipboard else {
            return;
        };
        let Some(clip) = cb.read_files() else {
            return;
        };
        let created = paste_files_into(&clip, folder, tr("copy"));
        if !created.is_empty() && clip.op == FileClipOp::Cut {
            cb.clear();
        }
        self.refresh();
    }

    pub fn show_empty_menu_at(&self, x: i32, y: i32) {
        let ctrl_file = self.clone();
        let new_file_item = ContextMenuItem::new(
            tr("New Text File"),
            "document-new-symbolic",
            move || {
                let dir = ctrl_file.dir.clone();
                let _ = fs::create_dir_all(&dir);
                let default_name = next_unique_name(&dir, tr("New Document"), ".txt");
                let ctrl_done = ctrl_file.clone();
                show_name_dialog(
                    &ctrl_file.app,
                    tr("New Text File"),
                    tr("File name"),
                    &default_name,
                    tr("Create"),
                    true,
                    move |raw_name| {
                        let final_name = if raw_name.contains('.') {
                            raw_name
                        } else {
                            format!("{raw_name}.txt")
                        };
                        let mut target = dir.join(&final_name);
                        if target.exists() {
                            let stem = target
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or("document");
                            let ext = target
                                .extension()
                                .and_then(|e| e.to_str())
                                .map(|e| format!(".{e}"))
                                .unwrap_or_else(|| ".txt".to_string());
                            target = dir.join(next_unique_name(&dir, stem, &ext));
                        }
                        if let Some(name) = target.file_name().and_then(|n| n.to_str()) {
                            ctrl_done.seed_position(
                                name,
                                DesktopPos {
                                    x: x as f64 - ITEM_W * 0.5,
                                    y: y as f64 - ITEM_H * 0.5,
                                },
                            );
                        }
                        let _ = fs::OpenOptions::new()
                            .create_new(true)
                            .write(true)
                            .open(&target);
                        ctrl_done.refresh();
                    },
                );
            },
        );

        let ctrl_folder = self.clone();
        let new_folder_item = ContextMenuItem::new(
            tr("New Folder"),
            "folder-new-symbolic",
            move || {
                let dir = ctrl_folder.dir.clone();
                let _ = fs::create_dir_all(&dir);
                let default_name = next_unique_name(&dir, tr("New Folder"), "");
                let ctrl_done = ctrl_folder.clone();
                show_name_dialog(
                    &ctrl_folder.app,
                    tr("New Folder"),
                    tr("Folder name"),
                    &default_name,
                    tr("Create"),
                    false,
                    move |name| {
                        let mut target = dir.join(&name);
                        if target.exists() {
                            target = dir.join(next_unique_name(&dir, &name, ""));
                        }
                        if let Some(final_name) = target.file_name().and_then(|n| n.to_str()) {
                            ctrl_done.seed_position(
                                final_name,
                                DesktopPos {
                                    x: x as f64 - ITEM_W * 0.5,
                                    y: y as f64 - ITEM_H * 0.5,
                                },
                            );
                        }
                        let _ = fs::create_dir_all(&target);
                        ctrl_done.refresh();
                    },
                );
            },
        );

        let has_files = self.clipboard.as_ref().is_some_and(|c| c.has_files());
        let ctrl_paste = self.clone();
        let paste_item = ContextMenuItem::new(tr("Paste"), "edit-paste-symbolic", move || {
            ctrl_paste.paste_into_desktop(Some((x as f64, y as f64)));
        })
        .with_separator()
        .sensitive(has_files);

        let ctrl_arrange = self.clone();
        let arrange_item =
            ContextMenuItem::new(tr("Arrange Icons"), "view-grid-symbolic", move || {
                ctrl_arrange.arrange_icons();
            });

        let display_item = ContextMenuItem::new(
            tr("Display Settings"),
            "preferences-desktop-display-symbolic",
            || open_eon_settings("displays"),
        )
        .with_separator();

        let personal_item = ContextMenuItem::new(
            tr("Personalization"),
            "preferences-desktop-wallpaper-symbolic",
            || open_eon_settings("desktop"),
        );

        show_context_menu_at(
            &self.canvas,
            x,
            y,
            "",
            vec![
                new_file_item,
                new_folder_item,
                paste_item,
                arrange_item,
                display_item,
                personal_item,
            ],
        );
    }

    fn show_item_menu(&self, item: &PlacedItem, click_x: f64) {
        let entry = item.entry.clone();
        let p_open = entry.path.clone();
        let open_item = ContextMenuItem::new(tr("Open"), "folder-open-symbolic", move || {
            open_desktop_path(&p_open);
        });

        let cb_cut = self.clipboard.clone();
        let p_cut = entry.path.clone();
        let cut_item = ContextMenuItem::new(tr("Cut"), "edit-cut-symbolic", move || {
            if let Some(ref cb) = cb_cut {
                cb.set_files(FileClipOp::Cut, &[p_cut.clone()]);
            }
        })
        .with_separator();

        let cb_copy = self.clipboard.clone();
        let p_copy = entry.path.clone();
        let copy_item = ContextMenuItem::new(tr("Copy"), "edit-copy-symbolic", move || {
            if let Some(ref cb) = cb_copy {
                cb.set_files(FileClipOp::Copy, &[p_copy.clone()]);
            }
        });

        let mut items = vec![open_item, cut_item, copy_item];

        if entry.is_dir {
            let has_files = self.clipboard.as_ref().is_some_and(|c| c.has_files());
            let ctrl_pf = self.clone();
            let dir_pf = entry.path.clone();
            items.push(
                ContextMenuItem::new(
                    tr("Paste into Folder"),
                    "edit-paste-symbolic",
                    move || {
                        ctrl_pf.paste_into_folder(&dir_pf);
                    },
                )
                .sensitive(has_files),
            );
        }

        let ctrl_ren = self.clone();
        let e_ren = entry.clone();
        items.push(
            ContextMenuItem::new(tr("Rename..."), "document-edit-symbolic", move || {
                ctrl_ren.rename_entry(&e_ren);
            })
            .with_separator(),
        );

        let ctrl_trash = self.clone();
        let p_trash = entry.path.clone();
        items.push(
            ContextMenuItem::new(tr("Move to Trash"), "user-trash-symbolic", move || {
                ctrl_trash.trash_entry(&p_trash);
            })
            .destructive()
            .with_separator(),
        );

        let (cw, _) = self.canvas_size();
        let pos = if cw >= 200.0 && click_x >= cw * 0.65 {
            PositionType::Left
        } else {
            PositionType::Right
        };
        show_context_menu(&item.widget, &entry.name, pos, items);
    }

    fn update_drop_target(&self, dragged_name: &str, cursor_x: f64, cursor_y: f64) -> Option<String> {
        let mut found: Option<String> = None;
        for item in self.items.borrow().iter() {
            if !item.entry.is_dir || item.entry.name == dragged_name {
                item.widget.remove_css_class("is-drop-target");
                continue;
            }
            let bx = item.pos.x + ITEM_W * 0.5;
            let by = item.pos.y + BADGE_CENTER_Y;
            let is_hit = (cursor_x - bx).hypot(cursor_y - by) <= DROP_RADIUS;
            if is_hit && found.is_none() {
                found = Some(item.entry.name.clone());
                item.widget.add_css_class("is-drop-target");
            } else {
                item.widget.remove_css_class("is-drop-target");
            }
        }
        found
    }

    fn clear_drop_targets(&self) {
        for item in self.items.borrow().iter() {
            item.widget.remove_css_class("is-drop-target");
        }
    }

    pub fn handle_key(&self, key: Key, keycode: u32, mods: ModifierType) -> glib::Propagation {
        let ctrl = mods.contains(ModifierType::CONTROL_MASK);
        let alt = mods.contains(ModifierType::ALT_MASK);

        if ctrl && !alt {
            let is_c = matches!(
                key,
                Key::c | Key::C | Key::Cyrillic_es | Key::Cyrillic_ES
            ) || keycode == 54;
            let is_x = matches!(
                key,
                Key::x | Key::X | Key::Cyrillic_che | Key::Cyrillic_CHE
            ) || keycode == 53;
            let is_v = matches!(
                key,
                Key::v | Key::V | Key::Cyrillic_em | Key::Cyrillic_EM
            ) || keycode == 55;

            if is_c {
                if let (Some(cb), Some(entry)) = (&self.clipboard, self.selected_entry()) {
                    cb.set_files(FileClipOp::Copy, &[entry.path]);
                    return glib::Propagation::Stop;
                }
            } else if is_x {
                if let (Some(cb), Some(entry)) = (&self.clipboard, self.selected_entry()) {
                    cb.set_files(FileClipOp::Cut, &[entry.path]);
                    return glib::Propagation::Stop;
                }
            } else if is_v {
                self.paste_into_desktop(None);
                return glib::Propagation::Stop;
            }
        } else if !ctrl && !alt {
            match key {
                Key::F2 => {
                    if let Some(entry) = self.selected_entry() {
                        self.rename_entry(&entry);
                        return glib::Propagation::Stop;
                    }
                }
                Key::Delete | Key::KP_Delete => {
                    if let Some(entry) = self.selected_entry() {
                        self.trash_entry(&entry.path);
                        return glib::Propagation::Stop;
                    }
                }
                Key::Return | Key::KP_Enter => {
                    if let Some(entry) = self.selected_entry() {
                        open_desktop_path(&entry.path);
                        return glib::Propagation::Stop;
                    }
                }
                Key::Escape => {
                    self.set_selected(None);
                    return glib::Propagation::Stop;
                }
                _ => {}
            }
        }
        glib::Propagation::Proceed
    }
}

/// Build the full-screen free-positioned `~/Desktop` canvas with drag-and-drop and Cut/Copy/Paste.
pub fn build_desktop_items_overlay(
    app: &adw::Application,
    clipboard: Option<ClipboardService>,
) -> (Fixed, DesktopController, Option<gio::FileMonitor>) {
    let dir = xdg_desktop_dir();
    let _ = fs::create_dir_all(&dir);

    let canvas = Fixed::new();
    canvas.add_css_class("eon-desktop-canvas");
    canvas.set_hexpand(true);
    canvas.set_vexpand(true);
    canvas.set_halign(Align::Fill);
    canvas.set_valign(Align::Fill);
    canvas.set_can_target(true);

    let ctrl = DesktopController {
        canvas: canvas.clone(),
        app: app.clone(),
        dir: dir.clone(),
        clipboard,
        items: Rc::new(RefCell::new(Vec::new())),
        positions: Rc::new(RefCell::new(load_positions())),
        selected: Rc::new(RefCell::new(None)),
        drag: Rc::new(RefCell::new(None)),
        suppress_next_click: Rc::new(Cell::new(false)),
        last_sig: Rc::new(RefCell::new(Vec::new())),
    };

    ctrl.refresh();

    // Button-1 drag-and-drop free positioning & drop-into-folder
    let drag_gesture = GestureDrag::new();
    drag_gesture.set_button(1);
    {
        let c = ctrl.clone();
        drag_gesture.connect_drag_begin(move |_, sx, sy| {
            if let Some(hit) = c.hit_test(sx, sy) {
                c.set_selected(Some(hit.entry.name.clone()));
                *c.drag.borrow_mut() = Some(DragState {
                    name: hit.entry.name,
                    item_start: hit.pos,
                    pointer_start: (sx, sy),
                    active: false,
                    drop_target: None,
                });
            } else {
                c.set_selected(None);
                *c.drag.borrow_mut() = None;
                eon_core::ipc::send(eon_core::ipc::SOCK_CONTROL, "close");
                eon_core::ipc::send(eon_core::ipc::SOCK_DRAWER, "close");
            }
        });
    }
    {
        let c = ctrl.clone();
        drag_gesture.connect_drag_update(move |_, ox, oy| {
            let (name, item_start, pointer_start, was_active) = {
                let st = c.drag.borrow();
                let Some(d) = st.as_ref() else {
                    return;
                };
                (d.name.clone(), d.item_start, d.pointer_start, d.active)
            };

            let became_active = !was_active && ox.hypot(oy) >= DRAG_THRESHOLD;
            if !was_active && !became_active {
                return;
            }

            let (cw, ch) = c.canvas_size();
            let clamped = clamp_pos(
                DesktopPos {
                    x: item_start.x + ox,
                    y: item_start.y + oy,
                },
                cw,
                ch,
            );

            if became_active {
                c.suppress_next_click.set(true);
                if let Some(d) = c.drag.borrow_mut().as_mut() {
                    d.active = true;
                }
                let mut items = c.items.borrow_mut();
                if let Some(idx) = items.iter().position(|it| it.entry.name == name) {
                    let mut moved = items.remove(idx);
                    moved.widget.add_css_class("is-dragging");
                    moved.widget.insert_before(&c.canvas, None::<&gtk4::Widget>);
                    moved.pos = clamped;
                    c.canvas.move_(&moved.widget, clamped.x, clamped.y);
                    items.push(moved);
                }
            } else if let Some(item) = c.items.borrow_mut().iter_mut().find(|it| it.entry.name == name) {
                item.pos = clamped;
                c.canvas.move_(&item.widget, clamped.x, clamped.y);
            }

            let drop_target =
                c.update_drop_target(&name, pointer_start.0 + ox, pointer_start.1 + oy);
            if let Some(d) = c.drag.borrow_mut().as_mut() {
                d.drop_target = drop_target;
            }
        });
    }
    {
        let c = ctrl.clone();
        drag_gesture.connect_drag_end(move |_, ox, oy| {
            let Some(st) = c.drag.borrow_mut().take() else {
                return;
            };
            if !st.active {
                return;
            }
            c.clear_drop_targets();
            if let Some(item) = c.find_item_by_name(&st.name) {
                item.widget.remove_css_class("is-dragging");
            }

            if let Some(folder_name) = st.drop_target
                && let (Some(src_item), Some(dst_folder)) = (
                    c.find_item_by_name(&st.name),
                    c.find_item_by_name(&folder_name),
                )
            {
                let dst = unique_copy_destination(&dst_folder.entry.path, &st.name, tr("copy"));
                if move_path_to(&src_item.entry.path, &dst).is_ok() {
                    let mut map = c.positions.borrow_mut();
                    map.remove(&st.name);
                    save_positions(&map);
                    drop(map);
                    c.refresh();
                }
                return;
            }

            let (cw, ch) = c.canvas_size();
            let final_pos = clamp_pos(
                DesktopPos {
                    x: (st.item_start.x + ox).round(),
                    y: (st.item_start.y + oy).round(),
                },
                cw,
                ch,
            );
            if let Some(item) = c.items.borrow_mut().iter_mut().find(|it| it.entry.name == st.name) {
                item.pos = final_pos;
                c.canvas.move_(&item.widget, final_pos.x, final_pos.y);
            }
            let mut map = c.positions.borrow_mut();
            map.insert(st.name, final_pos);
            save_positions(&map);
        });
    }
    canvas.add_controller(drag_gesture);

    // Button-1 single-click selection & double-click open
    let click_gesture = GestureClick::new();
    click_gesture.set_button(1);
    {
        let c = ctrl.clone();
        click_gesture.connect_released(move |_, n_press, x, y| {
            if c.suppress_next_click.replace(false) {
                return;
            }
            match c.hit_test(x, y) {
                Some(hit) if n_press == 2 => {
                    c.set_selected(Some(hit.entry.name.clone()));
                    open_desktop_path(&hit.entry.path);
                }
                Some(hit) if n_press == 1 => {
                    c.set_selected(Some(hit.entry.name));
                }
                None if n_press == 1 => {
                    c.set_selected(None);
                }
                _ => {}
            }
        });
    }
    canvas.add_controller(click_gesture);

    // Button-3 context menu (item or empty desktop)
    let rclick = GestureClick::new();
    rclick.set_button(3);
    {
        let c = ctrl.clone();
        rclick.connect_pressed(move |gesture, _, x, y| {
            gesture.set_state(EventSequenceState::Claimed);
            eon_core::ipc::send(eon_core::ipc::SOCK_CONTROL, "close");
            eon_core::ipc::send(eon_core::ipc::SOCK_DRAWER, "close");
            if let Some(hit) = c.hit_test(x, y) {
                c.set_selected(Some(hit.entry.name.clone()));
                c.show_item_menu(&hit, x);
            } else {
                c.set_selected(None);
                c.show_empty_menu_at(x.round() as i32, y.round() as i32);
            }
        });
    }
    canvas.add_controller(rclick);

    // Clamp icons inside visible bounds when monitor size shrinks
    {
        let c = ctrl.clone();
        canvas.connect_notify_local(Some("width"), move |_, _| {
            let c2 = c.clone();
            glib::idle_add_local_once(move || c2.clamp_existing_items());
        });
    }
    {
        let c = ctrl.clone();
        canvas.connect_notify_local(Some("height"), move |_, _| {
            let c2 = c.clone();
            glib::idle_add_local_once(move || c2.clamp_existing_items());
        });
    }

    let monitor = gio::File::for_path(&dir)
        .monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
        .ok();
    if let Some(ref mon) = monitor {
        let c = ctrl.clone();
        mon.connect_changed(move |_, _, _, _| {
            let c2 = c.clone();
            glib::idle_add_local_once(move || c2.refresh());
        });
    }

    (canvas, ctrl, monitor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_positions_inside_desktop_bounds() {
        let p_low = clamp_pos(DesktopPos { x: 10.0, y: -5.0 }, 1280.0, 720.0);
        assert_eq!(p_low, DesktopPos { x: MIN_X, y: MIN_Y });

        let p_high = clamp_pos(DesktopPos { x: 2000.0, y: 1200.0 }, 1280.0, 720.0);
        assert_eq!(
            p_high,
            DesktopPos {
                x: 1280.0 - ITEM_W - EDGE_PAD,
                y: 720.0 - ITEM_H - EDGE_PAD,
            }
        );
    }

    #[test]
    fn picks_next_free_slot_skipping_occupied() {
        let first = next_free_slot(&[], 1280.0, 720.0);
        assert_eq!(
            first,
            DesktopPos {
                x: GRID_START_X,
                y: GRID_START_Y,
            }
        );
        let second = next_free_slot(&[first], 1280.0, 720.0);
        assert_eq!(
            second,
            DesktopPos {
                x: GRID_START_X,
                y: GRID_START_Y + GRID_STEP_Y,
            }
        );
    }

    #[test]
    fn generates_unique_copy_destinations() {
        let dir = std::env::temp_dir().join(format!("eon-surface-copy-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        assert_eq!(
            unique_copy_destination(&dir, "note.txt", "copy"),
            dir.join("note.txt")
        );
        fs::write(dir.join("note.txt"), b"hello").unwrap();
        assert_eq!(
            unique_copy_destination(&dir, "note.txt", "copy"),
            dir.join("note (copy).txt")
        );
        fs::write(dir.join("note (copy).txt"), b"hello2").unwrap();
        assert_eq!(
            unique_copy_destination(&dir, "note.txt", "copy"),
            dir.join("note (copy 2).txt")
        );

        fs::create_dir_all(dir.join("Folder")).unwrap();
        assert_eq!(
            unique_copy_destination(&dir, "Folder", "копія"),
            dir.join("Folder (копія)")
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pastes_copy_and_cut_safely() {
        let base = std::env::temp_dir().join(format!("eon-surface-paste-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let src_dir = base.join("src");
        let dst_dir = base.join("dst");
        fs::create_dir_all(&src_dir).unwrap();
        fs::create_dir_all(&dst_dir).unwrap();

        let f1 = src_dir.join("alpha.txt");
        fs::write(&f1, b"abc").unwrap();

        // Copy into same directory duplicates with suffix
        let copy_same = FileClipboard {
            op: FileClipOp::Copy,
            paths: vec![f1.clone()],
        };
        let created = paste_files_into(&copy_same, &src_dir, "copy");
        assert_eq!(created, vec![src_dir.join("alpha (copy).txt")]);
        assert!(f1.exists());

        // Cut into same directory is a safe no-op
        let cut_same = FileClipboard {
            op: FileClipOp::Cut,
            paths: vec![f1.clone()],
        };
        assert!(paste_files_into(&cut_same, &src_dir, "copy").is_empty());
        assert!(f1.exists());

        // Cut into another directory moves file
        let moved = paste_files_into(&cut_same, &dst_dir, "copy");
        assert_eq!(moved, vec![dst_dir.join("alpha.txt")]);
        assert!(!f1.exists());
        assert_eq!(fs::read(dst_dir.join("alpha.txt")).unwrap(), b"abc");

        let _ = fs::remove_dir_all(&base);
    }
}
