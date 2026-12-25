//! Desktop right-click context menu and live `~/Desktop` files/folders overlay for EON Surface.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;

use eon_core::menu::{ContextMenuItem, show_context_menu, show_context_menu_at};
use gtk4::gdk::Key;
use gtk4::gio::prelude::{FileExt, FileMonitorExt};
use gtk4::glib;
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, Entry, EventControllerKey, EventSequenceState, GestureClick,
    Image, Label, Orientation, PositionType, Window, gio,
};
use libadwaita as adw;

const MAX_ITEMS_PER_COLUMN: usize = 6;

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
            _ => key,
        },
        Lang::En => match key {
            "Rename..." => "Rename…",
            _ => key,
        },
    }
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

    let config_home = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|c| !c.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));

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
                    // Guard against misconfigured XDG_DESKTOP_DIR pointing to $HOME itself.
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

pub fn show_desktop_context_menu(
    app: &adw::Application,
    anchor: &impl IsA<gtk4::Widget>,
    x: i32,
    y: i32,
    refresh_items: Rc<dyn Fn()>,
) {
    let app_file = app.clone();
    let refresh_file = Rc::clone(&refresh_items);
    let new_file_item = ContextMenuItem::new(
        tr("New Text File"),
        "document-new-symbolic",
        move || {
            let dir = xdg_desktop_dir();
            let _ = fs::create_dir_all(&dir);
            let default_name = next_unique_name(&dir, tr("New Document"), ".txt");
            let refresh_done = Rc::clone(&refresh_file);
            show_name_dialog(
                &app_file,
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
                    let _ = fs::OpenOptions::new()
                        .create_new(true)
                        .write(true)
                        .open(&target);
                    refresh_done();
                },
            );
        },
    );

    let app_folder = app.clone();
    let refresh_folder = Rc::clone(&refresh_items);
    let new_folder_item = ContextMenuItem::new(
        tr("New Folder"),
        "folder-new-symbolic",
        move || {
            let dir = xdg_desktop_dir();
            let _ = fs::create_dir_all(&dir);
            let default_name = next_unique_name(&dir, tr("New Folder"), "");
            let refresh_done = Rc::clone(&refresh_folder);
            show_name_dialog(
                &app_folder,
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
                    let _ = fs::create_dir_all(&target);
                    refresh_done();
                },
            );
        },
    );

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
        anchor,
        x,
        y,
        "",
        vec![new_file_item, new_folder_item, display_item, personal_item],
    );
}

#[derive(Clone)]
struct DesktopEntry {
    path: PathBuf,
    name: String,
    is_dir: bool,
    icon: gio::Icon,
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

fn build_desktop_item_button(
    app: &adw::Application,
    entry: &DesktopEntry,
    refresh_items: Rc<dyn Fn()>,
) -> Button {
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

    let inner = GtkBox::new(Orientation::Vertical, 4);
    inner.set_halign(Align::Center);
    inner.append(&badge);
    inner.append(&name_lbl);

    let btn = Button::builder()
        .child(&inner)
        .has_frame(false)
        .tooltip_text(&entry.name)
        .build();
    btn.add_css_class("eon-desktop-item");

    let open_path = entry.path.clone();
    btn.connect_clicked(move |_| open_desktop_path(&open_path));

    let rclick = GestureClick::new();
    rclick.set_button(3);
    let btn_ctx = btn.clone();
    let entry_ctx = entry.clone();
    let app_ctx = app.clone();
    let refresh_ctx = Rc::clone(&refresh_items);
    rclick.connect_pressed(move |gesture, _, _, _| {
        gesture.set_state(EventSequenceState::Claimed);

        let p_open = entry_ctx.path.clone();
        let open_item = ContextMenuItem::new(tr("Open"), "folder-open-symbolic", move || {
            open_desktop_path(&p_open);
        });

        let p_ren = entry_ctx.path.clone();
        let old_name = entry_ctx.name.clone();
        let is_dir = entry_ctx.is_dir;
        let app_ren = app_ctx.clone();
        let refresh_ren = Rc::clone(&refresh_ctx);
        let rename_item =
            ContextMenuItem::new(tr("Rename..."), "document-edit-symbolic", move || {
                let src = p_ren.clone();
                let refresh_done = Rc::clone(&refresh_ren);
                show_name_dialog(
                    &app_ren,
                    tr("Rename"),
                    if is_dir {
                        tr("Folder name")
                    } else {
                        tr("File name")
                    },
                    &old_name,
                    tr("Rename"),
                    !is_dir,
                    move |new_name| {
                        if let Some(parent) = src.parent() {
                            let dst = parent.join(&new_name);
                            if dst != src && !dst.exists() {
                                let _ = fs::rename(&src, &dst);
                                refresh_done();
                            }
                        }
                    },
                );
            });

        let p_trash = entry_ctx.path.clone();
        let refresh_trash = Rc::clone(&refresh_ctx);
        let trash_item =
            ContextMenuItem::new(tr("Move to Trash"), "user-trash-symbolic", move || {
                let gfile = gio::File::for_path(&p_trash);
                if gfile.trash(gio::Cancellable::NONE).is_err() {
                    if p_trash.is_dir() {
                        let _ = fs::remove_dir_all(&p_trash);
                    } else {
                        let _ = fs::remove_file(&p_trash);
                    }
                }
                refresh_trash();
            })
            .destructive()
            .with_separator();

        show_context_menu(
            &btn_ctx,
            &entry_ctx.name,
            PositionType::Right,
            vec![open_item, rename_item, trash_item],
        );
    });
    btn.add_controller(rclick);

    btn
}

/// Build the live `~/Desktop` files & folders overlay anchored top-left (clearing the 62px Dock).
pub fn build_desktop_items_overlay(
    app: &adw::Application,
) -> (GtkBox, Rc<dyn Fn()>, Option<gio::FileMonitor>) {
    let dir = xdg_desktop_dir();
    let _ = fs::create_dir_all(&dir);

    let grid = GtkBox::new(Orientation::Horizontal, 10);
    grid.add_css_class("eon-desktop-items-grid");
    grid.set_halign(Align::Start);
    grid.set_valign(Align::Start);
    grid.set_margin_top(22);
    grid.set_margin_start(84);

    let last_sig: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let refresh_slot: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));

    let refresh: Rc<dyn Fn()> = {
        let grid_r = grid.clone();
        let dir_r = dir.clone();
        let app_r = app.clone();
        let last_r = Rc::clone(&last_sig);
        let slot_r = Rc::clone(&refresh_slot);
        Rc::new(move || {
            let entries = collect_desktop_entries(&dir_r);
            let sig: Vec<String> = entries
                .iter()
                .map(|e| format!("{}|{}", e.name, e.is_dir))
                .collect();
            if *last_r.borrow() == sig && (entries.is_empty() == !grid_r.is_visible()) {
                return;
            }
            *last_r.borrow_mut() = sig;

            while let Some(child) = grid_r.first_child() {
                grid_r.remove(&child);
            }

            if entries.is_empty() {
                grid_r.set_visible(false);
                return;
            }
            grid_r.set_visible(true);

            let refresh_cb = slot_r
                .borrow()
                .clone()
                .unwrap_or_else(|| Rc::new(|| {}));
            for chunk in entries.chunks(MAX_ITEMS_PER_COLUMN) {
                let col = GtkBox::new(Orientation::Vertical, 12);
                col.add_css_class("eon-desktop-drives-col");
                col.set_valign(Align::Start);
                col.set_halign(Align::Start);
                for entry in chunk {
                    col.append(&build_desktop_item_button(
                        &app_r,
                        entry,
                        Rc::clone(&refresh_cb),
                    ));
                }
                grid_r.append(&col);
            }
        })
    };

    *refresh_slot.borrow_mut() = Some(Rc::clone(&refresh));
    refresh();

    let monitor = gio::File::for_path(&dir)
        .monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
        .ok();
    if let Some(ref mon) = monitor {
        let refresh_m = Rc::clone(&refresh);
        mon.connect_changed(move |_, _, _, _| {
            let r = Rc::clone(&refresh_m);
            glib::idle_add_local_once(move || r());
        });
    }

    (grid, refresh, monitor)
}
