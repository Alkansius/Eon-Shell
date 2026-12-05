# Eon-Shell (Desktop)

Мінімалістична десктопна Linux-оболонка на мові **Rust** за макетами `Eon-Shell` (Lomiri EON 10) із **нульовим навантаженням на GPU**, подієвим рендерингом, системним D-Bus, безрамковим віконним ядром та екраном входу `greetd`.

## Графічний і системний стек
- **Wayland клієнт:** `smithay-client-toolkit` (`wl_shm` + `zwlr_layer_shell_v1` із автоматичним fallback на `xdg-shell` `--preview`)
- **2D рендеринг:** `tiny-skia` (чистий Rust CPU software rasterizer із SIMD, 0% VRAM)
- **Шрифти і текст:** `cosmic-text` (підтримка кирилиці та латиниці)
- **Розкладка (Layout):** `taffy` (Flexbox + CSS Grid)
- **Цикл подій:** `calloop` (0% CPU у простої, пробудження по Wayland-подіях, таймеру та D-Bus каналу)
- **Системний D-Bus і аудіо:** `zbus` (без `tokio`, на `async-io` + blocking worker) + `wpctl` (PipeWire/WirePlumber)
- **Сесія та вхід:** `eon-session` (`systemd --user` + композитор) і `eon-greeter` (`greetd` IPC через `$GREETD_SOCK`)

## Структура workspace
- `crates/eon-theme` — кольорові токени `#40AEB5`, радіуси, розміри, відступи з Figma Wireframes
- `crates/eon-services` — системна телеметрія, D-Bus клієнт/сервер сповіщень, PipeWire аудіо та парсер `.desktop` додатків
- `crates/eon-ui` — рендер Dock, кільцевого `system status module`, `Control Center` (з картками сповіщень), `Menu Apps` та hit-testing
- `crates/eon-shell` — Wayland бінарник оболонки (`--layer-shell`, `--preview`, `--dbus-status`, `--demo-notifications`, `--render-png`)
- `crates/eon-session` — оркестратор сесії Wayland + `systemd --user` (`--dry-run`, `--compositor`)
- `crates/eon-greeter` — ультра-мінімалістичний екран входу для `greetd` (`--preview`, `--wallpaper`, `--demo-typing`, `--render-png`)
- `crates/eon-wm` — чисте Rust-ядро безрамкового віконного менеджера (`0px` заголовка, `Floating / Fullscreen+dock / Fullscreen`, `Super+Drag`, плаваючі кнопки керування та список активних вікон для доку)
- `session/` — готові шаблони [eon-shell.desktop](session/eon-shell.desktop), [greetd-config.toml](session/greetd-config.toml), [labwc/rc.xml](session/labwc/rc.xml), [test-nested.sh](session/test-nested.sh) та `systemd --user` юніти

## Як зібрати та протестувати

### 1. Миттєвий тест у вікні (Ubuntu GNOME, без додаткових пакетів)
```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo test --workspace

# Оболонка з Control Center та прикладами сповіщень:
cargo run -p eon-shell -- --preview --panel control --demo-notifications --height 900

# Екран входу (welcome-circle):
cargo run -p eon-greeter -- --preview

# Перевірка живого D-Bus і PipeWire:
cargo run -p eon-shell -- --dbus-status
```

### 2. Тест повної безрамкової Wayland-сесії у вкладеному вікні (`labwc`)
```bash
sudo apt update && sudo apt install -y labwc
./session/test-nested.sh
```
Усередині вікна працюватимуть `eon-shell --layer-shell`, `Super + Enter` (термінал без широкої системної смужки), `Super + Left-Drag` (перетягування), `Super + Q` (закриття).
