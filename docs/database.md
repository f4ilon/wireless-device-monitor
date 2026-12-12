# Архитектура базы данных и слоя хранения — Wireless Device Monitor (WDM)

## 1. Назначение слоя хранения

В **Wireless Device Monitor (WDM)** слой хранения решает пять ключевых задач, которые невозможно надёжно решить только оперативной памятью:

1. **Мгновенный холодный старт UI ($< 10\text{ мс}$).** При запуске приложения или открытии окна из трея пользователь сразу видит все свои известные устройства, их последние статусы и последний известный заряд ещё до того, как завершится опрос BLE и USB HID.
2. **Персистентная корреляция мульти-транспорта (`IdentityResolver`).** Связь одного логического устройства (`DeviceId`) с его транспортными ключами (`ContainerId`, MAC-адрес Bluetooth, `VID:PID:Serial`, слот 2.4 GHz ресивера) и ручными объединениями карточек сохраняется между перезапусками.
3. **Поддержка спящих (`Sleeping`) и отключённых (`Disconnected`) устройств.** Когда беспроводная мышь или наушники выключены, Windows и USB-ресивер перестают отдавать их заряд; приложение берёт последний валидный срез из БД с точной меткой времени `observed_at`.
4. **История заряда и оценка разряда.** Хранение временного ряда (`battery_history`) позволяет фильтровать аномальные скачки, оценивать скорость разряда и строить график без постоянного опроса устройства.
5. **Персистентный гистерезис уведомлений.** Состояние отправленных уведомлений о низком заряде хранится в БД, чтобы приложение не дублировало toast-уведомление при каждом перезапуске или кратковременном переподключении.

---

## 2. Разделение хранилищ: `wdm.db` и `config.json`

Хранение разделено на два файла по назначению и профилю roaming-данных Windows:

| Хранилище | Путь | Формат | Назначение |
| --- | --- | --- | --- |
| **Локальная БД состояния** | `%LOCALAPPDATA%\WDM\wdm.db` | SQLite 3 (`rusqlite` с фичей `bundled`) | Реестр устройств, таблица алиасов (`HardwareKey`), актуальный срез батарей, история заряда, состояние гистерезиса уведомлений |
| **Конфигурация пользователя** | `%APPDATA%\WDM\config.json` | JSON (`serde_json`, версионированная схема) | Глобальные настройки UI (тема, автозапуск, интервал опроса, порог уведомлений по умолчанию, фильтр категорий) |

Почему SQLite (`rusqlite` + `bundled`):
- Не зависит от системных DLL, поставляется статически внутри бинарного файла.
- В режиме `WAL` (Write-Ahead Logging) обеспечивает атомарные транзакции, устойчивость к внезапному выключению ПК и отсутствие блокировок между читателем и писателем.
- Имеет предсказуемый размер (обычно $1\text{–}5\text{ МБ}$ с учётом политики ретенции).

---

## 3. Конфигурация соединения SQLite

При открытии `%LOCALAPPDATA%\WDM\wdm.db` применяются следующие `PRAGMA` (через `Connection::pragma_update` / `execute_batch`):

```sql
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000;
PRAGMA temp_store = MEMORY;
PRAGMA cache_size = -4000; -- ~4 MB page cache
```

Архитектурное правило доступа:
- **Один выделенный поток-писатель (`storage::worker::StorageWorker`)** владеет пишущим соединением `rusqlite::Connection`, принимает команды по `mpsc::Receiver<StorageCommand>` и выполняет запись батчами в рамках одной транзакции.
- **UI-поток никогда не обращается к SQLite напрямую** — он читает только готовый иммутабельный снимок `Arc<UiStateSnapshot>`, формируемый координатором ядра.

---

## 4. Логическая схема данных (ER-диаграмма)

```text
┌──────────────────────────┐       1 : N       ┌──────────────────────────┐
│         devices          │──────────────────►│      device_aliases      │
├──────────────────────────┤                   ├──────────────────────────┤
│ PK id (TEXT UUID)        │◄──────┐           │ PK id (INTEGER)          │
│    canonical_name        │       │ 0..1 : N  │ FK device_id             │
│    custom_name           │       └───────────│    key_type              │
│    vendor                │  parent_receiver  │    key_value             │
│    model                 │                   │    transport             │
│    category              │                   │    provider              │
│ FK parent_receiver_id    │                   │    vid, pid              │
│    battery_capability    │                   │    receiver_slot         │
│    is_hidden             │                   │    is_manual_override    │
│    is_favorite           │                   │    first_seen_at         │
│    low_battery_threshold │                   │    last_seen_at          │
│    first_seen_at         │                   └──────────────────────────┘
│    last_seen_at          │
│    last_connected_at     │       1 : N       ┌──────────────────────────┐
│    last_connection_state │──────────────────►│      battery_latest      │
└────────────┬─────────────┘                   ├──────────────────────────┤
             │                                 │ PK,FK device_id          │
             │                     1 : N       │ PK    slot               │
             ├────────────────────────────────►│       percent            │
             │                                 │       is_charging        │
             │                                 │       confidence         │
             │                                 │       source_provider    │
             │                                 │       observed_at        │
             │                                 │       updated_at         │
             │                                 └──────────────────────────┘
             │
             │                     1 : N       ┌──────────────────────────┐
             ├────────────────────────────────►│     battery_history      │
             │                                 ├──────────────────────────┤
             │                                 │ PK id (INTEGER)          │
             │                                 │ FK device_id             │
             │                                 │    slot                  │
             │                                 │    percent               │
             │                                 │    is_charging           │
             │                                 │    confidence            │
             │                                 │    source_provider       │
             │                                 │    observed_at           │
             │                                 └──────────────────────────┘
             │
             │                     1 : N       ┌──────────────────────────┐
             └────────────────────────────────►│    notification_state    │
                                               ├──────────────────────────┤
                                               │ PK,FK device_id          │
                                               │ PK    slot               │
                                               │ PK    alert_kind         │
                                               │       is_armed           │
                                               │       last_triggered_at  │
                                               │       last_triggered_pct │
                                               └──────────────────────────┘
```

---

## 5. Физическая схема таблиц (DDL, версия 1)

Все временные метки хранятся в формате **Unix timestamp в миллисекундах (`INTEGER`, UTC)**.

### 5.1. Таблица `devices` — реестр логических устройств

Хранит карточку устройства, связь с родительским USB-ресивером и пользовательские переопределения.

```sql
CREATE TABLE IF NOT EXISTS devices (
    id                    TEXT PRIMARY KEY NOT NULL, -- UUID v4
    canonical_name        TEXT NOT NULL,             -- Имя из ОС/дескриптора
    custom_name           TEXT,                      -- Переименование пользователем
    vendor                TEXT,
    model                 TEXT,
    category              TEXT NOT NULL DEFAULT 'other'
                          CHECK (category IN (
                              'mouse', 'keyboard', 'headset', 'earbuds',
                              'gamepad', 'stylus', 'speaker', 'receiver', 'other'
                          )),
    parent_receiver_id    TEXT REFERENCES devices(id) ON DELETE SET NULL,
    active_transport      TEXT NOT NULL DEFAULT 'unknown'
                          CHECK (active_transport IN (
                              'bt_classic', 'ble', 'usb_hid',
                              'usb_receiver_24ghz', 'wifi', 'unknown'
                          )),
    battery_capability    TEXT NOT NULL DEFAULT 'unknown'
                          CHECK (battery_capability IN ('known', 'unsupported', 'unknown')),
    last_connection_state TEXT NOT NULL DEFAULT 'unknown'
                          CHECK (last_connection_state IN (
                              'connected', 'sleeping', 'paired', 'disconnected', 'unknown'
                          )),
    is_hidden             INTEGER NOT NULL DEFAULT 0 CHECK (is_hidden IN (0, 1)),
    is_favorite           INTEGER NOT NULL DEFAULT 0 CHECK (is_favorite IN (0, 1)),
    low_battery_threshold INTEGER CHECK (
                              low_battery_threshold IS NULL
                              OR (low_battery_threshold BETWEEN 1 AND 99)
                          ),
    first_seen_at         INTEGER NOT NULL,
    last_seen_at          INTEGER NOT NULL,
    last_connected_at     INTEGER
);

CREATE INDEX IF NOT EXISTS idx_devices_parent_receiver
    ON devices(parent_receiver_id)
    WHERE parent_receiver_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_devices_visible_sort
    ON devices(is_hidden, is_favorite DESC, last_seen_at DESC);
```

### 5.2. Таблица `device_aliases` — аппаратные ключи и мульти-транспорт

Связывает системные и протокольные ключи (`HardwareKey`) с логическим `devices.id`. Позволяет объединять BLE, 2.4 GHz донгл и проводной USB одного устройства.

```sql
CREATE TABLE IF NOT EXISTS device_aliases (
    id                 INTEGER PRIMARY KEY AUTOINCREMENT,
    device_id          TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    key_type           TEXT NOT NULL
                       CHECK (key_type IN (
                           'container_id',       -- Windows ContainerId GUID
                           'bt_mac',             -- Bluetooth Classic / static BLE MAC
                           'usb_vid_pid_serial', -- VID:PID:Serial
                           'receiver_slot',      -- Receiver key + slot + model code
                           'pnp_instance',       -- Запасной ключ узла PnP
                           'hid_interface'       -- Нормализованный путь HID-интерфейса
                       )),
    key_value          TEXT NOT NULL,            -- Канонизированная строка в нижнем регистре
    transport          TEXT NOT NULL
                       CHECK (transport IN (
                           'bt_classic', 'ble', 'usb_hid',
                           'usb_receiver_24ghz', 'wifi', 'unknown'
                       )),
    provider           TEXT NOT NULL,            -- 'windows_pnp', 'ble_gatt', 'usb_hid', 'vendor_*'
    vid                INTEGER CHECK (vid IS NULL OR (vid BETWEEN 0 AND 65535)),
    pid                INTEGER CHECK (pid IS NULL OR (pid BETWEEN 0 AND 65535)),
    receiver_slot      INTEGER CHECK (receiver_slot IS NULL OR (receiver_slot BETWEEN 0 AND 16)),
    is_manual_override INTEGER NOT NULL DEFAULT 0 CHECK (is_manual_override IN (0, 1)),
    first_seen_at      INTEGER NOT NULL,
    last_seen_at       INTEGER NOT NULL,
    UNIQUE (key_type, key_value)
);

CREATE INDEX IF NOT EXISTS idx_device_aliases_device_id
    ON device_aliases(device_id);

CREATE INDEX IF NOT EXISTS idx_device_aliases_vid_pid
    ON device_aliases(vid, pid)
    WHERE vid IS NOT NULL AND pid IS NOT NULL;
```

### 5.3. Таблица `battery_latest` — актуальный срез заряда по слотам

Денормализованная таблица быстрого чтения (`O(1)` на слот устройства). Используется при старте приложения и для отображения последнего известного заряда у `Sleeping` / `Disconnected` устройств.

```sql
CREATE TABLE IF NOT EXISTS battery_latest (
    device_id       TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    slot            TEXT NOT NULL DEFAULT 'main'
                    CHECK (slot IN ('main', 'left', 'right', 'case')),
    percent         INTEGER NOT NULL CHECK (percent BETWEEN 0 AND 100),
    is_charging     INTEGER CHECK (is_charging IS NULL OR is_charging IN (0, 1)),
    confidence      INTEGER NOT NULL CHECK (confidence IN (1, 2, 3)), -- 1=Low, 2=Medium, 3=High
    source_provider TEXT NOT NULL,
    observed_at     INTEGER NOT NULL, -- Время фактического получения данных от устройства
    updated_at      INTEGER NOT NULL, -- Время записи в БД
    PRIMARY KEY (device_id, slot)
) WITHOUT ROWID;
```

### 5.4. Таблица `battery_history` — временной ряд уровня заряда

Хранит историю изменений для оценки скорости разряда, диагностики и графиков.

```sql
CREATE TABLE IF NOT EXISTS battery_history (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    device_id       TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    slot            TEXT NOT NULL DEFAULT 'main'
                    CHECK (slot IN ('main', 'left', 'right', 'case')),
    percent         INTEGER NOT NULL CHECK (percent BETWEEN 0 AND 100),
    is_charging     INTEGER CHECK (is_charging IS NULL OR is_charging IN (0, 1)),
    confidence      INTEGER NOT NULL CHECK (confidence IN (1, 2, 3)),
    source_provider TEXT NOT NULL,
    observed_at     INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_battery_history_device_slot_time
    ON battery_history(device_id, slot, observed_at DESC);

CREATE INDEX IF NOT EXISTS idx_battery_history_observed_at
    ON battery_history(observed_at);
```

### 5.5. Таблица `notification_state` — состояние и гистерезис уведомлений

Предотвращает повторную отправку уведомлений о низком заряде при перезапуске приложения или колебаниях заряда $\pm 1\%$.

```sql
CREATE TABLE IF NOT EXISTS notification_state (
    device_id          TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    slot               TEXT NOT NULL DEFAULT 'main'
                       CHECK (slot IN ('main', 'left', 'right', 'case')),
    alert_kind         TEXT NOT NULL
                       CHECK (alert_kind IN ('low_battery', 'critical_battery')),
    is_armed           INTEGER NOT NULL DEFAULT 1 CHECK (is_armed IN (0, 1)),
    last_triggered_at  INTEGER,
    last_triggered_pct INTEGER CHECK (
                           last_triggered_pct IS NULL
                           OR (last_triggered_pct BETWEEN 0 AND 100)
                       ),
    PRIMARY KEY (device_id, slot, alert_kind)
) WITHOUT ROWID;
```

Логика гистерезиса в `notification_state`:
- Когда `is_armed = 1` и заряд падает до `<= threshold` (и `is_charging != Some(true)`), отправляется системное уведомление, а в БД записывается `is_armed = 0`, `last_triggered_at = now`, `last_triggered_pct = percent`.
- Флаг `is_armed` снова сбрасывается в `1` только когда:
  - устройство перешло в состояние зарядки (`is_charging == Some(true)`), **или**
  - уровень заряда поднялся до `>= min(100, threshold + 5)`.

---

## 6. Правила записи, дедупликации и ретенции

### 6.1. Батчинг и дедупликация временного ряда

Фоновый воркер `StorageWorker` не пишет каждый опрос в `battery_history` напрямую:

1. **`battery_latest`** обновляется через `INSERT ... ON CONFLICT(device_id, slot) DO UPDATE` при каждом валидном чтении (или раз в 60 секунд, если значение не изменилось, чтобы обновить `observed_at`).
2. **`battery_history`** получает новую строку (`INSERT`) только если выполнено хотя бы одно из условий:
   - изменился `percent` ($\Delta \text{percent} \ge 1\%$);
   - изменился статус `is_charging`;
   - изменился `source_provider`;
   - с момента последней точки в `battery_history` для `(device_id, slot)` прошло $\ge 30\text{ минут}$ (heartbeat-точка для построения графика).
3. Все изменения, накопленные за окно **250 мс** (например, при первоначальном перечислении 15 устройств), коммитятся в **одной транзакции** (`BEGIN IMMEDIATE ... COMMIT`).

### 6.2. Политика хранения и очистки (Retention Policy)

Обслуживание БД запускается воркером через 30 секунд после старта приложения и далее раз в 24 часа:

- Удаляются записи из `battery_history` старше **30 дней** (настраивается в `config.json` от 7 до 90 дней):
  ```sql
  DELETE FROM battery_history WHERE observed_at < ?1;
  ```
- Выполняется неблокирующий чекпоинт WAL и оптимизация статистики планировщика запросов:
  ```sql
  PRAGMA wal_checkpoint(PASSIVE);
  PRAGMA optimize;
  ```
- Устройства из таблицы `devices` автоматически **не удаляются**, чтобы пользователь не терял переименования и привязки редко используемых устройств; удалить устройство можно вручную из UI («Забыть устройство»).

---

## 7. Миграции и самовосстановление (Self-Healing)

### 7.1. Версионирование схемы

- Версия схемы хранится в стандартном заголовке SQLite `PRAGMA user_version`.
- При старте `storage::migrations::run(&mut conn)` сверяет текущий `user_version` с `LATEST_SCHEMA_VERSION`:
  - Если `user_version == 0` (новая БД) — применяется базовый DDL и устанавливается `PRAGMA user_version = 1`.
  - Если `user_version < LATEST_SCHEMA_VERSION` — перед миграцией создаётся резервная копия `wdm.db.bak.v<N>`, затем в транзакции последовательно выполняются скрипты миграции `V(n) -> V(n+1)`.
  - Если `user_version > LATEST_SCHEMA_VERSION` (откат на старую версию приложения) — БД открывается в режиме `read-only` без разрушения данных, а в лог пишется предупреждение.

### 7.2. Восстановление при повреждении файла БД

Если при открытии БД `rusqlite` возвращает `ErrorCode::DatabaseCorrupt` или быстрая проверка `PRAGMA quick_check(1)` завершается ошибкой:
1. Соединение закрывается.
2. Повреждённые файлы `wdm.db`, `wdm.db-wal`, `wdm.db-shm` переименовываются с суффиксом `.corrupt.<unix_ts>`.
3. Создаётся чистая база данных с актуальной схемой.
4. Приложение продолжает запуск без падения, фиксируя событие в логе.
