# Wireless Device Monitor (WDM)

Универсальный монитор беспроводных устройств Windows: заряд, состояние и тип подключения, производитель и модель — в едином интерфейсе, стилизованном под Windows 11.

Ключевой принцип: устройство показывается даже тогда, когда производитель или драйвер не отдают уровень заряда.

## Статус

Этап 7a — интерфейс Windows 11: Segoe UI Variable, системный акцент, векторные иконки, карточки с зарядом/слотами/состояниями, фильтры, скрытие приёмников с дочерними устройствами, tooltip с источником и уверенностью.

Следующая задача — этап 7b: настройки, переименование и merge устройств, доступность; параллельно — аппаратная проверка протоколов этапа 6.

## Данные приложения

- `%LOCALAPPDATA%\WDM\wdm.db` — реестр устройств, алиасы, последний заряд, история и состояние уведомлений.
- `%APPDATA%\WDM\config.json` — пользовательские настройки с версией схемы.
- `%LOCALAPPDATA%\WDM\logs\wdm.log.<date>` — логи.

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
