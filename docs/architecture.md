# Архитектура системы — Wireless Device Monitor (WDM)

## 1. Назначение и архитектурные цели

**Wireless Device Monitor (WDM)** — нативное системное приложение для Windows (user-mode), обеспечивающее единый интерфейс мониторинга состояния подключения и уровня заряда беспроводных устройств независимо от производителя и транспорта (Bluetooth Classic, BLE, USB HID, 2.4 GHz USB-ресиверы, Wi-Fi).

Главные архитектурные принципы:

1. **Обнаружение отделено от чтения заряда.** Устройство обязано отображаться в списке подключённых/сопряжённых, даже если протокол или драйвер не отдаёт уровень батареи (`BatteryState::Unsupported`).
2. **Изоляция ядра от вендоров.** Ядро (`core/`) оперирует только канонической моделью (`Device`, `EndpointSnapshot`, `BatteryReading`). Весь вендор-специфичный код изолирован в `providers/manufacturers/`.
3. **Разделение топологии и идентичности.** Одно физическое устройство может подключаться по разным транспортам (BLE, 2.4 GHz донгл, USB-кабель), а один USB-ресивер может обслуживать несколько дочерних устройств (`slot 1..N`).
4. **Неблокирующий UI и изоляция потоков.** Поток `egui` никогда не выполняет системных вызовов, опроса HID/BLE или запросов к SQLite.
5. **Безопасность опроса и уважение энергосбережения (`Sleeping`).** Опрос устройств не должен будить спящую периферию, конфликтовать с фирменным ПО (G Hub, Synapse, GG, Armoury Crate) или отправлять мутирующие команды.

---

## 2. Многоуровневая схема системы

```text
┌────────────────────────────────────────────────────────────────────────────┐
│                        Presentation Layer (UI Thread)                      │
│  ┌──────────────────────┐  ┌──────────────────────┐  ┌──────────────────┐  │
│  │ egui / eframe Window │  │ Win32 System Tray    │  │ Windows Toast    │  │
│  │ (Dashboard, Cards)   │  │ (Shell_NotifyIcon)   │  │ Notifications    │  │
│  └──────────▲───────────┘  └──────────▲───────────┘  └────────▲─────────┘  │
│             │ Immutable UI Snapshot   │                       │            │
└─────────────┼─────────────────────────┼───────────────────────┼────────────┘
              │ (AppEvent + request_repaint)                    │
┌─────────────┼─────────────────────────┴───────────────────────┼────────────┐
│             │           Core Layer (Coordinator Task)         │            │
│  ┌──────────┴─────────────────────────────────────────────────┴─────────┐  │
│  │                         ProviderManager                              │  │
│  │  • Оркестрация провайдеров и планировщик опроса                      │  │
│  │  • IdentityResolver (корреляция EndpointKey ↔ DeviceId)              │  │
│  │  • StateAggregator (слияние статусов, батарей, фильтрация дребезга)  │  │
│  │  • PowerStateMonitor (обработка Suspend/Resume ОС)                   │  │
│  │  • NotificationPolicy (пороги низкого заряда и гистерезис)           │  │
│  └──────────▲─────────────────────────────────────────────────┬─────────┘  │
└─────────────┼─────────────────────────────────────────────────┼────────────┘
              │ ProviderEvent / ProviderCommand                 │ StorageCommand
   ┌──────────┴───────────────────────────┐                     ▼
   │                                      │        ┌─────────────────────────┐
   │        Provider Runtime Layer        │        │      Storage Layer      │
   │                                      │        │  (Dedicated DB Worker)  │
   │  ┌────────────────────────────────┐  │        │                         │
   │  │ Async Providers (tokio)        │  │        │  • SQLite (WAL mode)    │
   │  │ • BLE GATT (btleplug)          │  │        │    %LOCALAPPDATA%\WDM\  │
   │  │ • WinRT DeviceWatcher (AEP)    │  │        │    wdm.db               │
   │  └────────────────────────────────┘  │        │  • Config JSON          │
   │  ┌────────────────────────────────┐  │        │    %APPDATA%\WDM\       │
   │  │ Blocking Workers (OS Threads)  │  │        │    config.json          │
   │  │ • Windows PnP (CfgMgr32)       │  │        └─────────────────────────┘
   │  │ • Generic USB HID (hidapi)     │  │
   │  │ • Manufacturer 2.4 GHz / HID   │  │
   │  └────────────────────────────────┘  │
   └──────────────────────────────────────┘
```

---

## 3. Структура модулей (`src/`)

```text
src/
├── main.rs                  # Точка входа, single-instance mutex, инициализация слоёв
├── config.rs                # config.json: схема, значения по умолчанию, восстановление
├── app/
│   ├── mod.rs               # Цикл eframe::App, диспетчеризация UI-действий
│   ├── state.rs             # AppState: иммутабельный срез устройств, фильтры, UI-настройки
│   └── events.rs            # Канал событий Core -> UI и команд UI -> Core
├── core/
│   ├── device.rs            # Device, DeviceId, DeviceCategory, Transport, ConnectionState
│   ├── identity.rs          # EndpointKey, HardwareKey, IdentityResolver, топология ресиверов
│   ├── battery.rs           # BatteryState, BatterySlot, BatteryReading, Confidence
│   ├── connection.rs        # Агрегация статусов подключения, обработка Sleeping и debounce
│   ├── discovery.rs         # Планировщик перечисления, обработка системных событий питания
│   └── provider_manager.rs  # Координатор воркеров провайдеров, слияние снимков, триггеры БД
├── storage/
│   ├── mod.rs               # Публичный фасад хранилища, инициализация и recovery
│   ├── schema.rs            # DDL-схема SQLite
│   ├── migrations.rs        # Миграции через PRAGMA user_version
│   ├── repository.rs        # Чтение/запись таблиц devices, device_aliases, battery_readings
│   ├── identity.rs          # SQLite-адаптер IdentityStore
│   └── worker.rs            # Выделенный поток записи в SQLite (батчинг, ретенция, WAL checkpoint)
├── providers/
│   ├── mod.rs               # ProviderWorker, ProviderCommand, ProviderEvent, Capabilities
│   ├── windows/
│   │   ├── mod.rs           # Дерево PnP (CfgMgr32), DeviceWatcher, фильтрация узлов
│   │   └── battery.rs       # Чтение DEVPKEY_Bluetooth_BatteryLevel
│   ├── bluetooth/
│   │   ├── mod.rs
│   │   ├── classic.rs       # Bluetooth Classic (BTHENUM, HFP/PnP, WinRT BluetoothDevice)
│   │   ├── ble.rs           # BLE через btleplug: адаптеры, периферия, подписки
│   │   └── battery_service.rs # GATT Battery Service (0x180F / 0x2A19)
│   ├── hid/
│   │   ├── mod.rs
│   │   ├── generic.rs       # Перечисление HID-коллекций, группировка по ContainerId
│   │   └── reports.rs       # PassiveRead (Power Device 0x84 / Battery System 0x85) и SafeQuery
│   └── manufacturers/
│       ├── mod.rs           # Реестр профилей VID:PID + usage_page
│       └── ...              # Изолированные модули производителей (Logitech, Razer, ...)
├── ui/
│   ├── mod.rs
│   ├── dashboard.rs
│   ├── device_card.rs
│   ├── settings.rs
│   └── theme.rs             # Темизация Windows 11, системный акцент, светлая/тёмная тема
├── tray/
│   └── mod.rs               # Иконка и меню системного трея
└── notifications/
    └── mod.rs               # Системные уведомления Windows и антиспам-гистерезис
```

---

## 4. Модель идентичности и топологии устройств

### 4.1. Разделение `DeviceId`, `EndpointKey` и `HardwareKey`

В Windows одно физическое устройство порождает множество разнородных системных узлов:
- Мышь, подключённая через 2.4 GHz ресивер, видна как набор HID-коллекций USB-донгла с одним `ContainerId`.
- Та же мышь при переключении тумблера на BLE появляется с другим `ContainerId` и BLE-адресом.
- При подключении USB-кабеля для зарядки появляется третий USB HID узел со своим `VID:PID`.

Чтобы избежать дублирования карточек:

- **`DeviceId` (UUID v4 / канонический ключ в БД)** — стабильный внутренний идентификатор логического устройства пользователя.
- **`EndpointKey { provider, native_id }`** — оперативный ключ конкретного провайдера в текущей сессии (например, `("hid", "\\\\?\\hid#vid_046d&pid_c548...#slot:1")` или `("ble", "peripheral:aa:bb:...")`).
- **`HardwareKey`** — персистентный аппаратный признак, сохраняемый в таблице `device_aliases` для привязки новых `EndpointKey` к существующему `DeviceId`:
  - `WindowsContainerId(String)`
  - `BluetoothMac(String)` (канонизируется без разделителей)
  - `UsbVidPidSerial { vid, pid, serial }`
  - `ReceiverChild { receiver_key, slot }`
  - `InterfacePath(String)`

Алгоритм `IdentityResolver`:
1. Ищет любой из `HardwareKey` снимка в таблице `device_aliases`.
2. Если найден один `DeviceId` — привязывает недостающие `HardwareKey` к этому `DeviceId`.
3. Если устройство подключено по проводу и по донглу одновременно и отдаёт одинаковый аппаратный серийный номер (`UsbVidPidSerial` / вендорный `serial`), объединяет их в один `DeviceId` с отображением активного транспорта.
4. Поддерживает ручное связывание (`Merge`) и разделение (`Unmerge`) устройств пользователем через БД.

### 4.2. Топология «USB-ресивер ↔ Дочерние устройства»

2.4 GHz USB-ресивер и беспроводное устройство за ним — **разные сущности**:

```text
[USB Receiver: Logitech Lightspeed Receiver]  (DeviceCategory::Receiver, Transport::UsbHid)
   │  ConnectionState = Connected (физически вставлен в USB)
   │  BatteryState    = Unsupported (у самого донгла нет батареи)
   │
   ├──► slot 1: [Mouse: PRO X Superlight]     (parent_receiver = Receiver.id, Transport::UsbReceiver24Ghz)
   │       ConnectionState = Connected | Sleeping | Disconnected
   │       BatteryState    = Known(84%)
   │
   └──► slot 2: [Keyboard: G915 TKL]          (parent_receiver = Receiver.id, Transport::UsbReceiver24Ghz)
           ConnectionState = Disconnected
           BatteryState    = Known(62%, is_stale = true)
```

Правила топологии:
- Состояние `Connected` самого USB-ресивера **никогда** автоматически не означает `Connected` для дочернего устройства — статус дочернего устройства определяется протоколом ресивера или активностью его слота.
- Если ресивер распознан и за ним обнаружены дочерние устройства, в основном списке по умолчанию показываются дочерние устройства (с бейджем ресивера), а сам ресивер скрывается из главного списка (доступен в деталях/фильтре «Показать ресиверы»).
- Если протокол ресивера неизвестен (универсальный HID-этап), ресивер отображается как самостоятельное устройство с `BatteryState::Unsupported`, чтобы пользователь видел его присутствие в системе.

Реализация (этап 6):

- `EndpointSnapshot` несёт `receiver_slot` и `parent_receiver: Option<EndpointKey>`; дочерний `EndpointKey` — `<путь ресивера>#<slot>`.
- Вендорский протокол возвращает `Vec<VendorDevice>`: несколько логических устройств за одной коллекцией (Logitech-слоты 1–6, имя и тип из `0x0005`).
- `DiscoveryService` связывает дочерний узел с ресивером в любом порядке обнаружения и сохраняет `parent_receiver_id` в БД.
- Реестр `providers::manufacturers::PROTOCOLS` — единственный белый список `SafeQuery`; точное совпадение `VID:PID` и vendor-коллекции.

### 4.3. Многокомпонентные батареи (`BatterySlot`)

Для гарнитур, TWS-наушников с зарядным кейсом и контроллеров со сменными батареями состояние заряда хранит как агрегированный основной показатель (`primary`), так и словарь слотов:
- `BatterySlot::Main` — единственная или основная батарея.
- `BatterySlot::Left` — левый наушник.
- `BatterySlot::Right` — правый наушник.
- `BatterySlot::Case` — зарядный кейс.

Если присутствуют `Left` и `Right` без отдельного `Main`, в качестве `primary` берётся минимальный заряд из активных наушников (`min(Left, Right)`).

---

## 5. Модель потоков, конкурентности и провайдеров

### 5.1. Потоки приложения

| Поток / Пул | Назначение | Запрещено |
| --- | --- | --- |
| **Main / UI Thread (`eframe`)** | Отрисовка `egui`, обработка ввода, системный трей | Любой блокирующий I/O, FFI опроса устройств, SQLite, ожидание мьютексов |
| **Core Coordinator (`tokio` task)** | Приём `ProviderEvent`, резолвинг идентичности, агрегация состояния, публикация снимка в UI и команд в БД | Блокирующие вызовы Win32 / `hidapi` |
| **Async Providers (`tokio` tasks)** | `btleplug` (BLE GATT), WinRT `DeviceWatcher` | Долгие синхронные операции |
| **Blocking Provider Workers (OS threads)** | `CfgMgr32` / `SetupAPI`, `hidapi` (`PassiveRead` и `SafeQuery`) | Блокировка без таймаута (> 250 мс на операцию) |
| **Storage Worker (1 выделенный OS thread)** | Все транзакции записи в SQLite, батчинг, миграции, очистка истории | Вызовы к провайдерам или UI |

Обмен между `Core Coordinator` и `UI Thread`:
- Координатор формирует иммутабельный `Arc<UiStateSnapshot>` и помещает его в `tokio::sync::watch` (или атомарный слот `ArcSwap`), после чего вызывает `egui_ctx.request_repaint()`.
- UI на каждом кадре читает готовый снимок за $O(1)$ без блокировок.

Обратные команды UI (этап 7b/7c):
- Переименование, скрытие, merge и unmerge идут через `DiscoveryHandle` (`UiCommand`) в поток обнаружения, который владеет `Storage` и отправляет запись в storage worker. UI-поток не открывает SQLite и не ждёт диск.
- Список аппаратных ключей для unmerge запрашивается асинхронно: `UiCommand::RequestAliases` → `AliasResponse` по отдельному каналу, диалог показывает ответ без блокировки кадра.
- Merge переназначает эндпоинты на целевой `DeviceId` и перезагружает устройства; unmerge создаёт новое устройство и запускает повторную энумерацию.
- Настройки (`config.json`: тема, порог низкого заряда) сохраняются из UI атомарной записью; изменение темы сразу применяется к `egui::Context`, high contrast определяется через `SPI_GETHIGHCONTRAST`, рамка окна — `DwmSetWindowAttribute`.
- Скрытие хранится в `devices.is_hidden`, имя — в `devices.custom_name`; оба поля возвращаются в снимок устройства.

Трей, уведомления и скрытое окно (этап 8):
- Поток `wdm-tray` владеет message-only окном и иконкой `Shell_NotifyIconW`; меню и уведомления (`NIF_INFO`) используют одну иконку.
- `WdmApp::tick` вызывается из `App::ui` и `App::logic`; `logic` работает и при скрытом окне, поэтому события трея, снимки discovery и гистерезис уведомлений продолжают обрабатываться при сворачивании в трей.
- Гистерезис уведомлений хранится в `notification_state`; UI читает и пишет его через команды discovery (`RequestNotificationStates`/`PutNotificationState`), а не напрямую.
- Автозапуск — только `HKCU\...\Run` по явному переключателю; см. `docs/adr/0003-tray-notifications-autostart.md`.

### 5.2. Контракт провайдера и цикл опроса

Вместо прямого синхронного вызова из ядра каждый провайдер работает как изолированный воркер:

- **Событийный контур (Push)**:
  - Подключение/отключение USB и Bluetooth узлов (`WM_DEVICECHANGE`, `CM_Register_Notification`, WinRT `DeviceWatcher`).
  - Уведомления GATT Battery Service (`0x2A19` notifications).
  - Входящие HID-отчёты об изменении статуса заряда/сна.
- **Периодический контур (Pull / Fallback)**:
  - Запускается планировщиком `ProviderManager` только для активных (`Connected`) устройств, не поддерживающих push-уведомления.
  - Интервал по умолчанию — 5 минут (настраивается).
  - Для устройств в состоянии `Sleeping` или `Disconnected` активный `SafeQuery` по радиоканалу **не выполняется** до получения события пробуждения или активности.

### 5.3. Классификация безопасности HID-операций

1. **`MetadataOnly`** — чтение `VID`, `PID`, `UsagePage`, `Usage`, `SerialNumber`, `Manufacturer`, `Product` без открытия эксклюзивного хэндла и без отправки отчётов.
2. **`PassiveRead`** — чтение стандартных дескрипторов и `get_feature_report` для стандартных страниц USB-IF (`Power Device 0x84`, `Battery System 0x85`).
3. **`SafeQuery`** — отправка короткого идемпотентного запроса статуса (feature/output report) и чтение ответа с таймаутом $\le 250\text{ мс}$. Разрешено **только** при точном совпадении `(VID, PID, usage_page, usage_id)` с профилем в `providers/manufacturers/`.
4. **`Forbidden`** — любые команды изменения настроек устройства (DPI, частота опроса, профили памяти, RGB-подсветка, макросы, обновление прошивки). В WDM не реализуются.

---

## 6. Правила агрегации и машина состояний

### 6.1. Состояние подключения (`ConnectionState`)

Приоритет при слиянии данных от нескольких провайдеров для одного `DeviceId`:

$$\text{Connected} > \text{Sleeping} > \text{Paired} > \text{Disconnected} > \text{Unknown}$$

Уточнения:
- Если устройство подключено по USB-кабелю (`UsbHid` = `Connected`) и одновременно числится на ресивере (`UsbReceiver24Ghz` = `Connected` / `Sleeping`), `active_transport` выбирается как `UsbHid` (или оба отображаются в карточке), а итоговый статус — `Connected`.
- Переход `Connected -> Disconnected` защищён антидребезгом (**debounce 2 с**), чтобы кратковременный переброс интерфейса или переключение профиля не вызывали мигания в UI.

### 6.2. Обработка сна и выхода ОС из сна (`PowerStateMonitor`)

Реализация в `platform/system_events` использует `PowerRegisterSuspendResumeNotification` и `CM_Register_Notification` (CfgMgr32) вместо WinRT `DeviceWatcher`: это не требует message loop и покрывает задачи пере-энумерации.

- При получении системного события `PBT_APMSUSPEND` координатор приостанавливает периодический опрос и фиксирует время засыпания.
- При получении `PBT_APMRESUMEAUTOMATIC` включается **Grace Period (5 секунд)**:
  - События `EndpointRemoved` не переводят устройства в `Disconnected` немедленно.
  - По окончании окна стабилизации всем провайдерам рассылается `ProviderCommand::SystemResume` для мягкой ре-энумерации.

### 6.3. Выбор и устаревание чтения заряда (`BatteryState`)

При наличии нескольких показаний для одного `(DeviceId, BatterySlot)` выбирается запись по функции ранга:

1. Свежее чтение ($\Delta t \le \text{TTL}_{\text{fresh}}$, где $\text{TTL}_{\text{fresh}} = 15\text{ мин}$) с более высоким `Confidence` побеждает более низкий `Confidence`.
2. Если `Confidence` одинаковый — побеждает запись с более поздним `observed_at`.
3. Если самое свежее чтение с высоким `Confidence` старше $\text{TTL}_{\text{fresh}}$, а источник с более низким `Confidence` обновился только что и отличается более чем на $5\%$, берётся свежее значение.
4. Любое значение старше $\text{TTL}_{\text{stale}} = 30\text{ мин}$ (или полученное до перехода устройства в `Sleeping` / `Disconnected`) помечается `is_stale = true`, но **не удаляется** и не заменяется на `0%`.

---

## 7. Надёжность, изоляция ошибок и приватность

- **Падение или зависание провайдера**: каждый блокирующий провайдер изолирован в своём потоке с ограниченной очередью команд (`bounded mpsc`). При переполнении очереди или превышении watchdog-таймаута ядро помечает провайдер как `Degraded`, логирует диагностику и продолжает работу остальных провайдеров.
- **Конфликт с фирменным ПО**: если `hidapi` возвращает ошибку открытия или чтения интерфейса (устройство занято G Hub / Synapse), провайдер переводит конкретный эндпоинт в режим экспоненциального backoff ($5\text{ с} \to 15\text{ с} \to 60\text{ с}$) без спама в логах на уровне `ERROR`.
- **Приватность**:
  - Приложение не открывает сокетов и не делает HTTP-запросов.
  - В логах уровня `INFO` / `WARN` / `ERROR` MAC-адреса и серийные номера маскируются (`AA:BB:**:**:**:FF`). Полные идентификаторы выводятся только при `RUST_LOG=debug` или `trace`.
