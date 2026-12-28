//! Built-in dynamic localization for EON Control & notification banners.
//! Automatically detects the active system language from `LC_ALL` / `LC_MESSAGES` / `LANGUAGE` / `LANG`
//! covering all EON OS system languages with graceful English fallback.

use std::env;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Uk,
    Pl,
    De,
    Fr,
    Cs,
    Pt,
    Nl,
    Nb,
    Sv,
    Fi,
    Ro,
    Hu,
    Ka,
    Hy,
    Kk,
}

static ACTIVE_LANG: OnceLock<Lang> = OnceLock::new();

pub fn current_lang() -> Lang {
    *ACTIVE_LANG.get_or_init(detect_lang)
}

fn detect_lang() -> Lang {
    for var in ["LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG"] {
        if let Ok(raw) = env::var(var) {
            let clean = raw.trim();
            if clean.is_empty() || clean == "C" || clean == "POSIX" {
                continue;
            }
            let first = clean.split(':').next().unwrap_or(clean);
            let code = first
                .split(['_', '-', '.', '@'])
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            return match code.as_str() {
                "uk" | "ua" => Lang::Uk,
                "pl" => Lang::Pl,
                "de" => Lang::De,
                "fr" => Lang::Fr,
                "cs" | "cz" => Lang::Cs,
                "pt" => Lang::Pt,
                "nl" => Lang::Nl,
                "nb" | "nn" | "no" => Lang::Nb,
                "sv" => Lang::Sv,
                "fi" => Lang::Fi,
                "ro" | "mo" => Lang::Ro,
                "hu" => Lang::Hu,
                "ka" => Lang::Ka,
                "hy" => Lang::Hy,
                "kk" => Lang::Kk,
                _ => Lang::En,
            };
        }
    }
    Lang::En
}

/// Translate UI chrome labels for `TopBanner` and `ControlApp`.
pub fn tr(s: &str) -> &str {
    match current_lang() {
        Lang::En => s,
        Lang::Uk => tr_uk(s),
        Lang::Pl => tr_pl(s),
        Lang::De => tr_de(s),
        Lang::Fr => tr_fr(s),
        Lang::Cs => tr_cs(s),
        Lang::Pt => tr_pt(s),
        Lang::Nl => tr_nl(s),
        Lang::Nb => tr_nb(s),
        Lang::Sv => tr_sv(s),
        Lang::Fi => tr_fi(s),
        Lang::Ro => tr_ro(s),
        Lang::Hu => tr_hu(s),
        Lang::Ka => tr_ka(s),
        Lang::Hy => tr_hy(s),
        Lang::Kk => tr_kk(s),
    }
}

/// Translate common app/daemon names sent over D-Bus when no localized `.desktop` entry matches.
pub fn tr_app(raw_app: &str) -> Option<&'static str> {
    let canonical = match raw_app.trim().to_ascii_lowercase().as_str() {
        "files" | "nautilus" | "org.gnome.nautilus" => "Files",
        "browser" | "chromium" | "firefox" | "web browser" => "Browser",
        "terminal" | "ptyxis" | "org.gnome.ptyxis" => "Terminal",
        "settings" | "eon settings" | "org.eonos.settings" => "Settings",
        "music" | "eon music" | "amberol" => "Music",
        "phone" | "eon phone" | "sailfish os" | "eon connect" => "Phone",
        "eon screenshot" | "screenshot" => "Screenshot",
        "system" | "eon os" => "System",
        "power" => "Power",
        "battery" => "Battery",
        "bluetooth" => "Bluetooth",
        "disks" | "udiskie" | "removable media" => "Disks",
        "system update" | "update" | "updates" | "update-manager" | "eon update" => "System Update",
        "calendar" => "Calendar",
        "clocks" => "Clocks",
        "archives" => "Archives",
        "store" | "software" => "Store",
        "videos" => "Videos",
        "photos" => "Photos",
        "documents" => "Documents",
        "camera" => "Camera",
        "text editor" => "Text Editor",
        _ => return None,
    };

    let localized = match (current_lang(), canonical) {
        (Lang::Uk, "Files") => "Файли",
        (Lang::Uk, "Browser") => "Браузер",
        (Lang::Uk, "Terminal") => "Термінал",
        (Lang::Uk, "Settings") => "Налаштування",
        (Lang::Uk, "Music") => "Музика",
        (Lang::Uk, "Phone") => "Телефон",
        (Lang::Uk, "Screenshot") => "Знімок екрана",
        (Lang::Uk, "System") => "Система",
        (Lang::Uk, "Power") => "Живлення",
        (Lang::Uk, "Battery") => "Батарея",
        (Lang::Uk, "Bluetooth") => "Bluetooth",
        (Lang::Uk, "Disks") => "Диски",
        (Lang::Uk, "System Update") => "Оновлення системи",
        (Lang::Uk, "Calendar") => "Календар",
        (Lang::Uk, "Clocks") => "Годинник",
        (Lang::Uk, "Archives") => "Архіви",
        (Lang::Uk, "Store") => "Магазин",
        (Lang::Uk, "Videos") => "Відео",
        (Lang::Uk, "Photos") => "Зображення",
        (Lang::Uk, "Documents") => "Документи",
        (Lang::Uk, "Camera") => "Камера",
        (Lang::Uk, "Text Editor") => "Текстовий редактор",

        (Lang::Pl, "Files") => "Pliki",
        (Lang::Pl, "Browser") => "Przeglądarka",
        (Lang::Pl, "Terminal") => "Terminal",
        (Lang::Pl, "Settings") => "Ustawienia",
        (Lang::Pl, "Music") => "Muzyka",
        (Lang::Pl, "Phone") => "Telefon",
        (Lang::Pl, "Screenshot") => "Zrzut ekranu",
        (Lang::Pl, "System") => "System",
        (Lang::Pl, "Power") => "Zasilanie",
        (Lang::Pl, "Battery") => "Bateria",
        (Lang::Pl, "Disks") => "Dyski",
        (Lang::Pl, "System Update") => "Aktualizacja systemu",

        (Lang::De, "Files") => "Dateien",
        (Lang::De, "Browser") => "Browser",
        (Lang::De, "Terminal") => "Terminal",
        (Lang::De, "Settings") => "Einstellungen",
        (Lang::De, "Music") => "Musik",
        (Lang::De, "Phone") => "Telefon",
        (Lang::De, "Screenshot") => "Bildschirmfoto",
        (Lang::De, "System") => "System",
        (Lang::De, "Power") => "Energie",
        (Lang::De, "Battery") => "Akku",
        (Lang::De, "Disks") => "Laufwerke",
        (Lang::De, "System Update") => "Systemaktualisierung",

        (Lang::Fr, "Files") => "Fichiers",
        (Lang::Fr, "Browser") => "Navigateur",
        (Lang::Fr, "Terminal") => "Terminal",
        (Lang::Fr, "Settings") => "Paramètres",
        (Lang::Fr, "Music") => "Musique",
        (Lang::Fr, "Phone") => "Téléphone",
        (Lang::Fr, "Screenshot") => "Capture d'écran",
        (Lang::Fr, "System") => "Système",
        (Lang::Fr, "Power") => "Alimentation",
        (Lang::Fr, "Battery") => "Batterie",
        (Lang::Fr, "Disks") => "Disques",
        (Lang::Fr, "System Update") => "Mise à jour système",

        (Lang::Cs, "Files") => "Soubory",
        (Lang::Cs, "Browser") => "Prohlížeč",
        (Lang::Cs, "Terminal") => "Terminál",
        (Lang::Cs, "Settings") => "Nastavení",
        (Lang::Cs, "Music") => "Hudba",
        (Lang::Cs, "Phone") => "Telefon",
        (Lang::Cs, "Screenshot") => "Snímek obrazovky",
        (Lang::Cs, "System") => "Systém",
        (Lang::Cs, "Power") => "Napájení",
        (Lang::Cs, "Battery") => "Baterie",
        (Lang::Cs, "Disks") => "Disky",
        (Lang::Cs, "System Update") => "Aktualizace systému",

        (Lang::Pt, "Files") => "Arquivos",
        (Lang::Pt, "Browser") => "Navegador",
        (Lang::Pt, "Terminal") => "Terminal",
        (Lang::Pt, "Settings") => "Configurações",
        (Lang::Pt, "Music") => "Música",
        (Lang::Pt, "Phone") => "Telefone",
        (Lang::Pt, "Screenshot") => "Captura de tela",
        (Lang::Pt, "System") => "Sistema",
        (Lang::Pt, "Power") => "Energia",
        (Lang::Pt, "Battery") => "Bateria",
        (Lang::Pt, "Disks") => "Discos",
        (Lang::Pt, "System Update") => "Atualização do sistema",

        _ => canonical,
    };
    Some(localized)
}

/// Translate common system notification titles/bodies into the active system language,
/// preserving dynamic suffixes (such as filenames or device names after `•` or `:`).
pub fn tr_notif_text(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    // Preserve dynamic suffix separated by ` • ` or `: `
    if let Some((head, tail)) = trimmed.split_once(" • ") {
        let th = tr_phrase(head.trim());
        return format!("{th} • {}", tail.trim());
    }
    if let Some((head, tail)) = trimmed.split_once(" — ") {
        let th = tr_phrase(head.trim());
        let tt = tr_phrase(tail.trim());
        if let Some((sub_h, sub_t)) = tt.split_once(" • ") {
            return format!("{th} — {} • {}", tr_phrase(sub_h.trim()), sub_t.trim());
        }
        return format!("{th} — {tt}");
    }
    if let Some((head, tail)) = trimmed.split_once(": ") {
        if let Some(mapped) = map_known_phrase(head.trim()) {
            return format!("{mapped}: {}", tail.trim());
        }
    }

    tr_phrase(trimmed)
}

fn tr_phrase(s: &str) -> String {
    map_known_phrase(s).unwrap_or(s).to_string()
}

fn map_known_phrase(s: &str) -> Option<&'static str> {
    let canonical = match s.to_lowercase().as_str() {
        "screenshot saved" | "знімок екрана збережено" => "Screenshot saved",
        "copied to clipboard" | "скопійовано в буфер обміну" => "Copied to clipboard",
        "all files are copied" | "усі файли скопійовано" => "All files are copied",
        "file copied" | "файл скопійовано" => "File copied",
        "device mounted" | "пристрій підключено" => "Device mounted",
        "device unmounted" | "пристрій відключено" => "Device unmounted",
        "device removed" | "пристрій вилучено" => "Device removed",
        "safe to remove" | "можна безпечно вилучити" => "Safe to remove",
        "update available" | "доступне оновлення" => "Update available",
        "system updated" | "систему оновлено" => "System updated",
        "low battery" | "низький заряд батареї" => "Low battery",
        "battery critically low" | "критично низький заряд" => "Battery critically low",
        "battery full" | "батарею заряджено" => "Battery full",
        "charging" | "заряджається" => "Charging",
        "connected" | "підключено" => "Connected",
        "disconnected" | "відключено" => "Disconnected",
        "bluetooth connected" | "bluetooth підключено" => "Bluetooth connected",
        "bluetooth disconnected" | "bluetooth відключено" => "Bluetooth disconnected",
        "incoming call" | "вхідний дзвінок" => "Incoming Call",
        "missed call" | "пропущений дзвінок" => "Missed call",
        _ => return None,
    };

    Some(match current_lang() {
        Lang::En => canonical,
        Lang::Uk => match canonical {
            "Screenshot saved" => "Знімок екрана збережено",
            "Copied to clipboard" => "Скопійовано в буфер обміну",
            "All files are copied" => "Усі файли скопійовано",
            "File copied" => "Файл скопійовано",
            "Device mounted" => "Пристрій підключено",
            "Device unmounted" => "Пристрій відключено",
            "Device removed" => "Пристрій вилучено",
            "Safe to remove" => "Можна безпечно вилучити",
            "Update available" => "Доступне оновлення",
            "System updated" => "Систему оновлено",
            "Low battery" => "Низький заряд батареї",
            "Battery critically low" => "Критично низький заряд",
            "Battery full" => "Батарею заряджено",
            "Charging" => "Заряджається",
            "Connected" => "Підключено",
            "Disconnected" => "Відключено",
            "Bluetooth connected" => "Bluetooth підключено",
            "Bluetooth disconnected" => "Bluetooth відключено",
            "Incoming Call" => "Вхідний дзвінок",
            "Missed call" => "Пропущений дзвінок",
            _ => canonical,
        },
        Lang::Pl => match canonical {
            "Screenshot saved" => "Zapisano zrzut ekranu",
            "Copied to clipboard" => "Skopiowano do schowka",
            "All files are copied" => "Wszystkie pliki skopiowane",
            "File copied" => "Plik skopiowany",
            "Device mounted" => "Urządzenie zamontowane",
            "Device unmounted" => "Urządzenie odmontowane",
            "Device removed" => "Urządzenie usunięte",
            "Safe to remove" => "Można bezpiecznie usunąć",
            "Update available" => "Dostępna aktualizacja",
            "System updated" => "System zaktualizowany",
            "Low battery" => "Niski poziom baterii",
            "Battery critically low" => "Krytycznie niski poziom baterii",
            "Battery full" => "Bateria naładowana",
            "Charging" => "Ładowanie",
            "Connected" => "Połączono",
            "Disconnected" => "Rozłączono",
            "Bluetooth connected" => "Bluetooth połączony",
            "Bluetooth disconnected" => "Bluetooth rozłączony",
            "Incoming Call" => "Połączenie przychodzące",
            "Missed call" => "Nieodebrane połączenie",
            _ => canonical,
        },
        Lang::De => match canonical {
            "Screenshot saved" => "Bildschirmfoto gespeichert",
            "Copied to clipboard" => "In Zwischenablage kopiert",
            "All files are copied" => "Alle Dateien kopiert",
            "File copied" => "Datei kopiert",
            "Device mounted" => "Gerät eingehängt",
            "Device unmounted" => "Gerät ausgehängt",
            "Device removed" => "Gerät entfernt",
            "Safe to remove" => "Sicher zu entfernen",
            "Update available" => "Aktualisierung verfügbar",
            "System updated" => "System aktualisiert",
            "Low battery" => "Akkustand niedrig",
            "Battery critically low" => "Akku kritisch niedrig",
            "Battery full" => "Akku vollständig geladen",
            "Charging" => "Wird geladen",
            "Connected" => "Verbunden",
            "Disconnected" => "Getrennt",
            "Bluetooth connected" => "Bluetooth verbunden",
            "Bluetooth disconnected" => "Bluetooth getrennt",
            "Incoming Call" => "Eingehender Anruf",
            "Missed call" => "Verpasster Anruf",
            _ => canonical,
        },
        Lang::Fr => match canonical {
            "Screenshot saved" => "Capture d'écran enregistrée",
            "Copied to clipboard" => "Copié dans le presse-papiers",
            "All files are copied" => "Tous les fichiers copiés",
            "File copied" => "Fichier copié",
            "Device mounted" => "Appareil monté",
            "Device unmounted" => "Appareil démonté",
            "Device removed" => "Appareil retiré",
            "Safe to remove" => "Peut être retiré en toute sécurité",
            "Update available" => "Mise à jour disponible",
            "System updated" => "Système mis à jour",
            "Low battery" => "Batterie faible",
            "Battery critically low" => "Batterie critique",
            "Battery full" => "Batterie chargée",
            "Charging" => "En charge",
            "Connected" => "Connecté",
            "Disconnected" => "Déconnecté",
            "Bluetooth connected" => "Bluetooth connecté",
            "Bluetooth disconnected" => "Bluetooth déconnecté",
            "Incoming Call" => "Appel entrant",
            "Missed call" => "Appel manqué",
            _ => canonical,
        },
        Lang::Cs => match canonical {
            "Screenshot saved" => "Snímek obrazovky uložen",
            "Copied to clipboard" => "Zkopírováno do schránky",
            "All files are copied" => "Všechny soubory zkopírovány",
            "File copied" => "Soubor zkopírován",
            "Device mounted" => "Zařízení připojeno",
            "Device unmounted" => "Zařízení odpojeno",
            "Device removed" => "Zařízení odebráno",
            "Safe to remove" => "Bezpečné k odebrání",
            "Update available" => "Dostupná aktualizace",
            "System updated" => "Systém aktualizován",
            "Low battery" => "Slabá baterie",
            "Battery critically low" => "Kriticky slabá baterie",
            "Battery full" => "Baterie nabita",
            "Charging" => "Nabíjení",
            "Connected" => "Připojeno",
            "Disconnected" => "Odpojeno",
            "Bluetooth connected" => "Bluetooth připojeno",
            "Bluetooth disconnected" => "Bluetooth odpojeno",
            "Incoming Call" => "Příchozí hovor",
            "Missed call" => "Zmeškaný hovor",
            _ => canonical,
        },
        Lang::Pt => match canonical {
            "Screenshot saved" => "Captura de tela salva",
            "Copied to clipboard" => "Copiado para a área de transferência",
            "All files are copied" => "Todos os arquivos copiados",
            "File copied" => "Arquivo copiado",
            "Device mounted" => "Dispositivo montado",
            "Device unmounted" => "Dispositivo desmontado",
            "Device removed" => "Dispositivo removido",
            "Safe to remove" => "Seguro para remover",
            "Update available" => "Atualização disponível",
            "System updated" => "Sistema atualizado",
            "Low battery" => "Bateria fraca",
            "Battery critically low" => "Bateria criticamente baixa",
            "Battery full" => "Bateria carregada",
            "Charging" => "Carregando",
            "Connected" => "Conectado",
            "Disconnected" => "Desconectado",
            "Bluetooth connected" => "Bluetooth conectado",
            "Bluetooth disconnected" => "Bluetooth desconectado",
            "Incoming Call" => "Chamada recebida",
            "Missed call" => "Chamada perdida",
            _ => canonical,
        },
        _ => canonical,
    })
}

fn tr_uk(s: &str) -> &str {
    match s {
        "Incoming Call" => "Вхідний дзвінок",
        "Answer" => "Відповісти",
        "Mute" => "Без звуку",
        "Unmute" => "Зі звуком",
        "Decline" => "Відхилити",
        "End" => "Завершити",
        "Laptop Audio" => "Звук ноутбука",
        "Phone" => "Телефон",
        "Active" => "Активно",
        "Message" => "Повідомлення",
        "Reply to message…" => "Відповісти на повідомлення…",
        "Send" => "Надіслати",
        "Hide" => "Приховати",
        "Notifications" => "Сповіщення",
        "Clear" => "Очистити",
        "Here is empty..." => "Тут порожньо…",
        "Notification" => "Сповіщення",
        "Dismiss" => "Закрити",
        "Open Player" => "Відкрити плеєр",
        "Previous" => "Попередня",
        "Play / Pause" => "Відтворення / пауза",
        "Next" => "Наступна",
        "Mute / Unmute" => "Вимкнути / увімкнути звук",
        "Answer on Laptop (Bluetooth HFP)" => "Відповісти на ноутбуці (Bluetooth HFP)",
        "Answer on Phone" => "Відповісти на телефоні",
        "Decline / Hang Up" => "Відхилити / завершити",
        "Bluetooth Pairing" => "Створення пари Bluetooth",
        "Confirm that this code matches the one shown on your device" => "Підтвердьте, що цей код збігається з кодом на вашому пристрої",
        "Allow Bluetooth pairing with this device?" => "Дозволити створення пари Bluetooth із цим пристроєм?",
        "Enter the PIN code for this device" => "Введіть PIN-код для цього пристрою",
        "Type this code on your Bluetooth device" => "Введіть цей код на вашому пристрої Bluetooth",
        "Pair" => "Спарити",
        "Cancel" => "Скасувати",
        "Close" => "Закрити",
        _ => s,
    }
}

fn tr_pl(s: &str) -> &str {
    match s {
        "Incoming Call" => "Połączenie przychodzące",
        "Answer" => "Odbierz",
        "Mute" => "Wycisz",
        "Unmute" => "Włącz dźwięk",
        "Decline" => "Odrzuć",
        "End" => "Zakończ",
        "Laptop Audio" => "Audio laptopa",
        "Phone" => "Telefon",
        "Active" => "Aktywne",
        "Message" => "Wiadomość",
        "Reply to message…" => "Odpowiedz na wiadomość…",
        "Send" => "Wyślij",
        "Hide" => "Ukryj",
        "Notifications" => "Powiadomienia",
        "Clear" => "Wyczyść",
        "Here is empty..." => "Tutaj jest pusto…",
        "Notification" => "Powiadomienie",
        "Dismiss" => "Zamknij",
        "Open Player" => "Otwórz odtwarzacz",
        "Previous" => "Poprzedni",
        "Play / Pause" => "Odtwórz / pauza",
        "Next" => "Następny",
        "Mute / Unmute" => "Wycisz / włącz dźwięk",
        "Answer on Laptop (Bluetooth HFP)" => "Odbierz na laptopie (Bluetooth HFP)",
        "Answer on Phone" => "Odbierz na telefonie",
        "Decline / Hang Up" => "Odrzuć / zakończ",
        _ => s,
    }
}

fn tr_de(s: &str) -> &str {
    match s {
        "Incoming Call" => "Eingehender Anruf",
        "Answer" => "Annehmen",
        "Mute" => "Stumm",
        "Unmute" => "Ton an",
        "Decline" => "Ablehnen",
        "End" => "Beenden",
        "Laptop Audio" => "Laptop-Audio",
        "Phone" => "Telefon",
        "Active" => "Aktiv",
        "Message" => "Nachricht",
        "Reply to message…" => "Auf Nachricht antworten…",
        "Send" => "Senden",
        "Hide" => "Ausblenden",
        "Notifications" => "Benachrichtigungen",
        "Clear" => "Leeren",
        "Here is empty..." => "Hier ist es leer…",
        "Notification" => "Benachrichtigung",
        "Dismiss" => "Schließen",
        "Open Player" => "Player öffnen",
        "Previous" => "Zurück",
        "Play / Pause" => "Wiedergabe / Pause",
        "Next" => "Weiter",
        "Mute / Unmute" => "Stumm / Ton an",
        "Answer on Laptop (Bluetooth HFP)" => "Auf Laptop annehmen (Bluetooth HFP)",
        "Answer on Phone" => "Auf Telefon annehmen",
        "Decline / Hang Up" => "Ablehnen / Auflegen",
        _ => s,
    }
}

fn tr_fr(s: &str) -> &str {
    match s {
        "Incoming Call" => "Appel entrant",
        "Answer" => "Répondre",
        "Mute" => "Muet",
        "Unmute" => "Son activé",
        "Decline" => "Refuser",
        "End" => "Terminer",
        "Laptop Audio" => "Audio du PC",
        "Phone" => "Téléphone",
        "Active" => "Actif",
        "Message" => "Message",
        "Reply to message…" => "Répondre au message…",
        "Send" => "Envoyer",
        "Hide" => "Masquer",
        "Notifications" => "Notifications",
        "Clear" => "Effacer",
        "Here is empty..." => "C'est vide ici…",
        "Notification" => "Notification",
        "Dismiss" => "Fermer",
        "Open Player" => "Ouvrir le lecteur",
        "Previous" => "Précédent",
        "Play / Pause" => "Lecture / Pause",
        "Next" => "Suivant",
        "Mute / Unmute" => "Muet / Son",
        "Answer on Laptop (Bluetooth HFP)" => "Répondre sur le PC (Bluetooth HFP)",
        "Answer on Phone" => "Répondre sur le téléphone",
        "Decline / Hang Up" => "Refuser / Raccrocher",
        _ => s,
    }
}

fn tr_cs(s: &str) -> &str {
    match s {
        "Incoming Call" => "Příchozí hovor",
        "Answer" => "Přijmout",
        "Mute" => "Ztlumit",
        "Unmute" => "Zrušit ztlumení",
        "Decline" => "Odmítnout",
        "End" => "Ukončit",
        "Laptop Audio" => "Zvuk notebooku",
        "Phone" => "Telefon",
        "Active" => "Aktivní",
        "Message" => "Zpráva",
        "Reply to message…" => "Odpovědět na zprávu…",
        "Send" => "Odeslat",
        "Hide" => "Skrýt",
        "Notifications" => "Oznámení",
        "Clear" => "Vymazat",
        "Here is empty..." => "Zde je prázdno…",
        "Notification" => "Oznámení",
        "Dismiss" => "Zavřít",
        "Open Player" => "Otevřít přehrávač",
        "Previous" => "Předchozí",
        "Play / Pause" => "Přehrát / pauza",
        "Next" => "Další",
        "Mute / Unmute" => "Ztlumit / zapnout zvuk",
        "Answer on Laptop (Bluetooth HFP)" => "Přijmout na notebooku (Bluetooth HFP)",
        "Answer on Phone" => "Přijmout na telefonu",
        "Decline / Hang Up" => "Odmítnout / zavěsit",
        _ => s,
    }
}

fn tr_pt(s: &str) -> &str {
    match s {
        "Incoming Call" => "Chamada recebida",
        "Answer" => "Atender",
        "Mute" => "Silenciar",
        "Unmute" => "Ativar som",
        "Decline" => "Recusar",
        "End" => "Encerrar",
        "Laptop Audio" => "Áudio do notebook",
        "Phone" => "Telefone",
        "Active" => "Ativo",
        "Message" => "Mensagem",
        "Reply to message…" => "Responder à mensagem…",
        "Send" => "Enviar",
        "Hide" => "Ocultar",
        "Notifications" => "Notificações",
        "Clear" => "Limpar",
        "Here is empty..." => "Está vazio aqui…",
        "Notification" => "Notificação",
        "Dismiss" => "Fechar",
        "Open Player" => "Abrir player",
        "Previous" => "Anterior",
        "Play / Pause" => "Reproduzir / pausar",
        "Next" => "Próxima",
        "Mute / Unmute" => "Silenciar / ativar som",
        "Answer on Laptop (Bluetooth HFP)" => "Atender no notebook (Bluetooth HFP)",
        "Answer on Phone" => "Atender no telefone",
        "Decline / Hang Up" => "Recusar / desligar",
        _ => s,
    }
}

fn tr_nl(s: &str) -> &str {
    match s {
        "Incoming Call" => "Inkomende oproep",
        "Answer" => "Beantwoorden",
        "Decline" => "Weigeren",
        "End" => "Beëindigen",
        "Message" => "Bericht",
        "Send" => "Verzenden",
        "Hide" => "Verbergen",
        "Notifications" => "Meldingen",
        "Clear" => "Wissen",
        "Here is empty..." => "Hier is het leeg…",
        "Dismiss" => "Sluiten",
        _ => s,
    }
}

fn tr_nb(s: &str) -> &str {
    match s {
        "Incoming Call" => "Innkommende anrop",
        "Answer" => "Svar",
        "Decline" => "Avvis",
        "End" => "Avslutt",
        "Message" => "Melding",
        "Send" => "Send",
        "Hide" => "Skjul",
        "Notifications" => "Varsler",
        "Clear" => "Tøm",
        "Here is empty..." => "Her er det tomt…",
        "Dismiss" => "Lukk",
        _ => s,
    }
}

fn tr_sv(s: &str) -> &str {
    match s {
        "Incoming Call" => "Inkommande samtal",
        "Answer" => "Svara",
        "Decline" => "Avvisa",
        "End" => "Avsluta",
        "Message" => "Meddelande",
        "Send" => "Skicka",
        "Hide" => "Dölj",
        "Notifications" => "Aviseringar",
        "Clear" => "Rensa",
        "Here is empty..." => "Här är det tomt…",
        "Dismiss" => "Stäng",
        _ => s,
    }
}

fn tr_fi(s: &str) -> &str {
    match s {
        "Incoming Call" => "Saapuva puhelu",
        "Answer" => "Vastaa",
        "Decline" => "Hylkää",
        "End" => "Lopeta",
        "Message" => "Viesti",
        "Send" => "Lähetä",
        "Hide" => "Piilota",
        "Notifications" => "Ilmoitukset",
        "Clear" => "Tyhjennä",
        "Here is empty..." => "Täällä on tyhjää…",
        "Dismiss" => "Sulje",
        _ => s,
    }
}

fn tr_ro(s: &str) -> &str {
    match s {
        "Incoming Call" => "Apel primit",
        "Answer" => "Răspunde",
        "Decline" => "Respinge",
        "End" => "Încheie",
        "Message" => "Mesaj",
        "Send" => "Trimite",
        "Hide" => "Ascunde",
        "Notifications" => "Notificări",
        "Clear" => "Golește",
        "Here is empty..." => "Este gol aici…",
        "Dismiss" => "Închide",
        _ => s,
    }
}

fn tr_hu(s: &str) -> &str {
    match s {
        "Incoming Call" => "Bejövő hívás",
        "Answer" => "Fogadás",
        "Decline" => "Elutasítás",
        "End" => "Befejezés",
        "Message" => "Üzenet",
        "Send" => "Küldés",
        "Hide" => "Elrejtés",
        "Notifications" => "Értesítések",
        "Clear" => "Törlés",
        "Here is empty..." => "Itt üres…",
        "Dismiss" => "Bezárás",
        _ => s,
    }
}

fn tr_ka(s: &str) -> &str {
    match s {
        "Incoming Call" => "შემომავალი ზარი",
        "Answer" => "პასუხი",
        "Decline" => "უარყოფა",
        "Message" => "შეტყობინება",
        "Send" => "გაგზავნა",
        "Hide" => "დამალვა",
        "Notifications" => "შეტყობინებები",
        "Clear" => "გასუფთავება",
        "Here is empty..." => "აქ ცარიელია…",
        _ => s,
    }
}

fn tr_hy(s: &str) -> &str {
    match s {
        "Incoming Call" => "Մուտքային զանգ",
        "Answer" => "Պատասխանել",
        "Decline" => "Մերժել",
        "Message" => "Հաղորդագրություն",
        "Send" => "Ուղարկել",
        "Hide" => "Թաքցնել",
        "Notifications" => "Ծանուցումներ",
        "Clear" => "Մաքրել",
        "Here is empty..." => "Այստեղ դատարկ է…",
        _ => s,
    }
}

fn tr_kk(s: &str) -> &str {
    match s {
        "Incoming Call" => "Кіріс қоңырау",
        "Answer" => "Жауап беру",
        "Decline" => "Қабылдамау",
        "Message" => "Хабарлама",
        "Send" => "Жіберу",
        "Hide" => "Жасыру",
        "Notifications" => "Хабарландырулар",
        "Clear" => "Тазалау",
        "Here is empty..." => "Мұнда бос…",
        _ => s,
    }
}
