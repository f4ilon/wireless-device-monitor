# Wireless Device Monitor (WDM)

Универсальный монитор беспроводных устройств Windows: заряд, состояние и тип подключения, производитель и модель — в едином интерфейсе, стилизованном под Windows 11.

Ключевой принцип: устройство показывается даже тогда, когда производитель или драйвер не отдают уровень заряда.

## Статус

Этап 0 — каркас приложения: окно, тема, логирование, single instance, CI. Обнаружение устройств и провайдеры появятся на следующих этапах.

## Требования

- Windows 10/11 x64
- Rust 1.100+ (MSVC toolchain)

## Сборка и запуск

```powershell
cargo run
```

Проверки:

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
```

Release-сборка:

```powershell
cargo build --release
```

## Документация

- `docs/tasks.md` — журнал выполненных и запланированных задач.
- `docs/architecture.md` — архитектура системы.
- `docs/database.md` — архитектура хранения.
- `docs/adr/` — решения по архитектуре.
- `docs/providers/` — исследования протоколов производителей.
- `docs/compatibility.md` — матрица совместимости.

## Логи

`%LOCALAPPDATA%\WDM\logs\wdm.log.<date>`

Уровень логирования задаётся через `RUST_LOG`, например:

```powershell
$env:RUST_LOG = "debug"
cargo run
```
