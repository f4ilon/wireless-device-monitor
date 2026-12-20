# Задачи WDM

Живой журнал выполненных и запланированных работ. Обновляется в том же коммите, что и сама задача.

**Легенда:** `[x]` — выполнено, `[~]` — в работе, `[ ]` — запланировано.

## Выполнено

### Требования и процесс

- [x] Черновик требований WDM 2.0 (`draft.txt`, локальный файл, не в git).
- [x] Правила работы агентов и инварианты проекта (`AGENTS.md`, локальный файл, не в git).
- [x] Ревизия архитектуры: `docs/architecture.md`, `docs/database.md` (PR #1).
- [x] Живой журнал задач (`docs/tasks.md`).
- [x] `.gitignore` для рабочих файлов агентов и артефактов сборки.

### Этап 0 — каркас

- [x] Cargo-проект: lib + bin, edition 2024, MSVC, `rust-version = 1.95`.
- [x] Зависимости: `eframe` 0.38 (glow), `windows` 0.101, `tracing`, `tracing-subscriber`, `tracing-appender`, `anyhow`, `thiserror`.
- [x] Окно-заглушка 480×720 с минимальным размером 360×480.
- [x] Тема Windows 11: светлая/тёмная по системной настройке, палитра и отступы.
- [x] Логирование в `%LOCALAPPDATA%\WDM\logs` + stderr, уровень через `RUST_LOG`.
- [x] Single instance: именованный mutex, фокус существующего окна.
- [x] Базовая модель ядра: `Device`, `DeviceId`, `ProviderId`, `Transport`, `DeviceCategory`, `ConnectionState`, `BatteryState`, `BatteryReading`, `BatterySlot`, `Confidence`, `EndpointKey`, `HardwareKey`.
- [x] Юнит-тесты модели: границы заряда, порядок `Confidence`, слияние состояний подключения.
- [x] CI: GitHub Actions на `windows-latest` (fmt, clippy, tests, release build).
- [x] Локальные проверки: `fmt`, `clippy -D warnings`, 9 unit-тестов, release build.
- [x] Smoke-тест: окно открывается, лог пишется, второй экземпляр завершается и фокусирует первый.
- [x] `rust-toolchain.toml` (stable), `.gitattributes`, `README.md`.
- [x] PR #2: squash-merge в `main`, ветка удалена.

### Этап 1 — модель, хранение, менеджер провайдеров

- [x] SQLite-слой `src/storage/`: `rusqlite` (`bundled`), WAL, `busy_timeout`, внешние ключи.
- [x] Схема БД и миграции через `PRAGMA user_version`; восстановление повреждённой БД, read-only при более новой версии.
- [x] Репозиторий: устройства, алиасы, `battery_latest`, `battery_history`, `notification_state`.
- [x] Фоновый воркер записи: батчинг 250 мс, дедупликация истории, ретенция 30 дней.
- [x] `IdentityResolver`: корреляция `EndpointKey` ↔ `HardwareKey` ↔ `DeviceId`, merge в старейшее устройство, ручные merge/unmerge.
- [x] `ProviderManager`: регистрация воркеров, команды, события, слияние снимков, диагностика, резервный опрос активных устройств.
- [x] `config.json`: версия схемы, значения по умолчанию, зажим диапазонов, восстановление повреждённого файла.
- [x] Тесты: миграции, восстановление БД, репозиторий, дедупликация истории, ретенция, identity, provider manager.
- [x] Локальные проверки: `fmt`, `clippy -D warnings`, `test --all-features`, smoke-запуск с созданием БД и конфига.
- [x] PR #3: squash-merge в `main`, ветка удалена.

### Этап 2a — обнаружение устройств Windows (PnP + HID)

- [x] PnP-обнаружение Bluetooth-узлов через `CfgMgr32`: `InstanceId`, `ContainerId`, FriendlyName/Manufacturer, MAC из InstanceId.
- [x] Перечисление USB HID через `hidapi`: VID/PID, usage page/usage, serial, путь интерфейса.
- [x] Группировка HID-коллекций одного устройства по `ContainerId`, fallback `VID:PID:serial`.
- [x] Координатор `core::discovery`: `IdentityResolver`, запись в БД, публикация снимков в UI.
- [x] Отображение устройств без данных о заряде (`BatteryState::Unsupported` / `Unknown`) в карточках.
- [x] Периодическая ре-энумерация (30 с) и сверка списка: отключённые устройства не остаются `Connected`.
- [x] Тесты: 52 (парсинг PnP/HID, группировка, identity, координатор).
- [x] Локальные проверки: `fmt`, `clippy -D warnings`, `test --all-features`, smoke-запуск с реальными устройствами.
- [x] PR #4: squash-merge в `main`, ветка удалена.

### Этап 2b — BLE и антидребезг

- [x] BLE-сканирование через `btleplug`: адаптеры, проверка `CentralState`, периодические проходы, пассивное наблюдение.
- [x] Снимки BLE: MAC как `HardwareKey::BluetoothMac`, состояния `Paired`/`Connected`, категория по имени.
- [x] Антидребезг отключения 2 с и агрегация `ConnectionState` по состояниям эндпоинтов.
- [x] Тесты: 56 + `#[ignore]` аппаратные тесты для BLE/PnP/HID.
- [x] Локальные проверки: `fmt`, `clippy`, `test --all-features`, smoke-запуск.
- [x] PR #5: squash-merge в `main`, ветка удалена.

### Этап 2c — системные события и сон

- [x] `SystemEventMonitor`: `PowerRegisterSuspendResumeNotification` и `CM_Register_Notification` вместо WinRT `DeviceWatcher` (без message loop, проще и достаточно для пере-энумерации).
- [x] При suspend опрос провайдеров ставится на паузу (`ProviderCommand::Suspend`).
- [x] При resume — 5-секундное окно стабилизации, отложенные отключения и повторная ре-энумерация.
- [x] События изменения устройств группируются (300 мс) и запускают пере-энумерацию.
- [x] Тесты: 57 (включая окно стабилизации).
- [x] Локальные проверки: `fmt`, `clippy`, `test --all-features`, smoke с реальной регистрацией уведомлений.
- [x] PR #6: squash-merge в `main`, ветка удалена.

### Этап 3 — Bluetooth Classic и BLE

- [x] GATT Battery Service `0x180F` / characteristic `0x2A19`: чтение, подписка на notifications, таймауты подключения и чтения.
- [x] `DEVPKEY_Bluetooth_BatteryLevel` через `CM_Get_DevNode_PropertyW`, best-effort, `Confidence::Medium`.
- [x] Bluetooth Classic через PnP-свойство, без лишних подключений к аудиоустройствам.
- [x] Кэш последнего значения, `is_stale` при отключении и по TTL 30 минут, приоритет источников по `Confidence`/свежести.
- [x] Резервный опрос 5–15 минут: интервал конфигурации, ограниченный этим диапазоном.
- [x] Тесты: 74 (GATT/DEVPKEY-парсинг, приоритеты, устаревание, окно стабилизации).
- [x] PR #7: squash-merge в `main`, ветка удалена.

### Этап 4 — универсальный USB HID

- [x] `MetadataOnly` / `PassiveRead` для стандартных страниц `0x84` (Power Device), `0x85` (Battery System) и HID Battery Strength через `HidP_*` без отправки команд.
- [x] `SafeQuery` только через белый список `VID:PID + usage_page + usage_id`; список пуст до исследования вендоров, мутирующие команды запрещены.
- [x] Запрет DPI/подсветки/макросов/прошивки: модуль работает только с feature/input-отчётами на чтение.
- [x] Топология «USB-ресивер ↔ дочерние устройства» по слотам: ресиверы распознаются по имени; дочерние узлы и `parent_receiver` реализованы в этапе 6.
- [x] Backoff 5/15/60 секунд для занятых HID-устройств (конфликт с фирменным ПО).
- [x] Тесты: 82 unit-теста, 4 ignored (BLE/PnP/HID-железо).
- [x] PR #8: squash-merge в `main`, ветка удалена.

### Этап 5 — исследование протоколов 2.4 GHz

- [x] `docs/providers/README.md`: индекс, семейства, матрица покрытия и общие правила.
- [x] `docs/providers/logitech.md`: HID++ 2.0, слоты приёмника, `0x1004/0x1000/0x1001`, HID++ 1.0, G535/Centurion.
- [x] `docs/providers/razer.md`: 90-байтный отчёт, CRC, `0x07/0x80/0x84`, transaction id, клавиатуры и PA-гарнитуры.
- [x] `docs/providers/steelseries.md`: `0xD2/0x92`, `AA 01`, Arctis `B0`, сон и Bluetooth-fallback.
- [x] `docs/providers/corsair.md`: bragi/slipstream, Dark Core/M75, Void/HS80/Virtuoso.
- [x] `docs/providers/asus-rog.md`: `12 07`, Harpe II, OMNI pair list.
- [x] `docs/providers/hyperx.md`: Pulsefire Haste 2 и протоколы Cloud-гарнитур.
- [x] `docs/providers/compx.md`: 17-байтный Compx/Nordic, Pulsar/VXE/ATK/Hitscan/iRocks/Corsair Sabre.
- [x] `docs/providers/others.md`: Sinowealth `0x83`, MCHOSE, VAXEE, NZXT, Keychron, ATK V75X, Lofree, URX, Alienware, AM Infinity, JBL.
- [x] Фикстуры с провенансом: `docs/providers/fixtures/` (полные кадры и явно помеченные префиксы).
- [x] Топология: слоты Logitech, pair list ASUS OMNI, routed-target Corsair, link-проверки Compx/HyperX/SteelSeries.
- [x] PR #9: squash-merge в `main`, ветка удалена.

## В работе

Нет активных задач.

## Следующая задача

- [ ] Этап 9 — совместимость и поставка (portable-сборка, установщик, матрица, регрессия).
- [ ] Аппаратная проверка протоколов этапа 6 и разбор заряда Lunacy/Compx (отложено).

## Запланировано

### Этап 6 — интеграции производителей

Реализовано в `src/providers/manufacturers/` (реестр `SafeQuery`, только чтение заряда/статуса):

- [x] `Compx` — 17-байтные кадры: Pulsar, VXE/ATK, Hitscan, iRocks, Zaopin, Redragon, Dark Project, Teevolution, Corsair Sabre v2 Pro.
- [x] `Logitech` — HID++ 2.0 `0x1004/0x1000/0x1001`, слоты приёмника 1–6, имя и тип устройства (`0x0005`), HID++ 1.0 не реализован.
- [x] `Razer` — 90-байтный отчёт, `0x07/0x80/0x84`, CRC, transaction id мыши.
- [x] `SteelSeries` — `0xD2`/`0x92` (Aerox) и `AA 01` (Rival); гарнитуры Arctis не реализованы.
- [x] `Asus` — `12 07` для кабеля и приёмника Harpe II.
- [x] `HyperX` — Pulsefire Haste 2, Cloud III, Cloud II Wireless.
- [x] `Sinowealth` — Glorious, WLmouse, Lamzu Maya X (feature-мейлбокс `0x83`).
- [x] `Vaxee` — `0e a5 0b/10` на `0xFF05`.
- [x] `Keychron` — `b3 06` → `b4 06`.
- [x] `AtkKeyboard` — V75X, output `04` + request id + `1A`.
- [x] `Nzxt` — `4e 02 81 00 b0` → `4e 02 97`.
- [x] `Alienware` — `0e a1` Pro Wireless Keyboard.
- [x] `MchoseG7` — `00 55 30 a5 ...` → `aa 30`.
- [x] `Urx` — VIA custom value 7.
- [x] `AmInfinity` — poll `F7` → status `05`.
- [x] `Jbl` — Quantum 350/360/610/810: feature `0x68`/`0x49`.
- [x] Топология: дочерние устройства приёмника — отдельные узлы с `ReceiverChild`/`receiver_slot`, `parent_receiver` пишется в БД и связывается в любом порядке обнаружения.
- [x] Реестр `SafeQuery`: протокол вне `PROTOCOLS` не опрашивается; мутирующих команд нет.
- [x] Тесты: 145 unit-теста (парсеры, реестр, слоты, parent-связь).
- [x] Локальная проверка Compx `3554:F53C`: 90 %, дочерний узел с `ReceiverChild`; остальные семейства ждут железа.
- [ ] Аппаратная проверка остальных устройств (Bluetooth-адаптер выключен, HID-коллекции мыши/клавиатуры отдают `ACCESS_DENIED`).
- [ ] Оставшиеся семейства: Corsair (bragi/slipstream), ASUS OMNI pair list, Logitech HID++ 1.0, Razer/SteelSeries гарнитуры, MCHOSE M7/A7/A5, G-Wolves, NZXT — при появлении доступа к железу.
- [x] `docs/compatibility.md`: матрица источников и статусов.

### Этап 7a — карточки устройств и тема Windows 11

- [x] Segoe UI Variable: загрузка `SegoeUIVF.ttf`/`segoeui.ttf` с fallback на шрифт egui.
- [x] Системный акцент из `HKCU\Software\Microsoft\Windows\DWM\ColorizationColor` (ARGB → RGB, коррекция контраста для тёмной/светлой темы).
- [x] Векторные иконки категорий (мышь, клавиатура, гарнитура, наушники, геймпад, стилус, динамик, приёмник) без эмодзи и без зависимости от Segoe Fluent Icons.
- [x] Карточка: иконка, имя, производитель/модель, категория и транспорт, заряд с полосой, зарядка, слоты, бейдж подключения, бейдж приёмника, время обновления, tooltip с источником и уверенностью.
- [x] Состояния `Known` / `Unsupported` / `Unknown` / `is_stale` / `Sleeping`: неизвестный заряд — «—» и «ещё не опрашивалось», а не `0 %`.
- [x] Фильтры «Все / Подключены / Спят / Без данных» со счётчиками и переключатель показа приёмников.
- [x] Приёмники с дочерними устройствами скрываются из списка по умолчанию.
- [x] Сортировка: подключённые, спящие, сопряжённые, неизвестные, отключённые; внутри — по имени.
- [x] Сводка в шапке: подключено / спит / без данных.
- [x] Тесты: 156 (палитра и акцент, фильтры, скрытие приёмников, сводка, сортировка, иконки).
- [x] Визуальная проверка на Windows 11 (тёмная тема, системный акцент, DPI 125 %).

### Этап 7b — настройки и управление устройствами

- [x] Страница настроек: тема (система/светлая/тёмная), порог низкого заряда, показ приёмников и скрытых устройств.
- [x] Тема применяется сразу и сохраняется в `config.json`; акцент остаётся системным.
- [x] Переименование устройства: диалог на карточке, пустое имя возвращает системное, `custom_name` пишется в БД.
- [x] Скрытие/показ устройств: `devices.is_hidden`, скрытые не попадают в список и сводку, список скрытых — в настройках.
- [x] Команды UI идут через `DiscoveryHandle` → поток обнаружения → storage worker; UI-поток не трогает SQLite.
- [x] Порог низкого заряда управляет цветом процента на карточке.
- [x] Тесты: 159 (настройки/фильтры, скрытые устройства, порог, команды переименования и скрытия).
- [x] Визуальная проверка: настройки, переименование, скрытие/показ, светлая тема, сохранение `config.json`.

### Этап 7c — merge/unmerge, контраст и рамка окна

- [x] Объединение устройств через UI: диалог выбора целевого устройства, `merge_devices`, переназначение эндпоинтов и перезагрузка списка.
- [x] Разделение: список аппаратных ключей (`container_id`, `hid_interface`, …) с кнопкой «Отделить», `unmerge_alias`, повторная энумерация.
- [x] Запрос алиасов идёт асинхронно через `DiscoveryHandle`, UI не блокируется на БД.
- [x] High contrast: определение `SPI_GETHIGHCONTRAST`, отдельная чёрно-белая палитра с жёлтым акцентом.
- [x] Тёмная/светлая рамка окна через `DwmSetWindowAttribute`; проверено на светлой теме.
- [x] Escape закрывает диалоги и возвращает из настроек; AccessKit включён eframe по умолчанию, все действия имеют текстовые подписи.
- [x] Тесты: 162 (high contrast, алиасы, сокращение ключей, merge/unmerge-команды).
- [x] Визуальная проверка: диалоги «Объединить»/«Разделить», светлая тема с светлой рамкой.

### Этап 7 — системный интерфейс Windows 11

- [x] Загрузка Segoe UI Variable; иконки — векторные, без Segoe Fluent Icons.
- [x] Системный акцентный цвет (DWM / реестр), а не фиксированный.
- [x] Карточки устройств: иконка категории, транспорт, статус, заряд, слоты, время обновления, источник.
- [x] Состояния `Known` / `Unsupported` / `Unknown` / `is_stale` и `Sleeping`.
- [x] Настройки: тема, порог заряда, скрытие устройств, переименование (7b).
- [x] Merge/unmerge, high contrast, AccessKit, рамка окна (7c).
- [ ] Тёмная тема нативной рамки окна (7b, при необходимости).

### Этап 8 — трей, уведомления, автозапуск

- [x] Иконка и контекстное меню трея (`Shell_NotifyIconW`, скрытое message-only окно в отдельном потоке): список устройств с зарядом, «Открыть», «Выход».
- [x] Левый клик по иконке и выбор устройства возвращают окно; «Выход» завершает приложение.
- [x] Уведомления о низком заряде через трей (`NIF_INFO`/`NIIF_WARNING`) с гистерезисом: порог, сброс при `≥ порог + 5 %` или зарядке, состояние в `notification_state`.
- [x] Индивидуальный порог устройства в диалоге «Имя» (`devices.low_battery_threshold`).
- [x] Опциональный автозапуск (HKCU `Run`), по умолчанию выключен, только по явному согласию; настройка в UI и применение при переключении.
- [x] Сворачивание в трей при закрытии окна (настраиваемо, по умолчанию включено); `logic()` дренирует события трея и уведомления, пока окно скрыто.
- [x] `config.json` schema v2: `close_to_tray`, `start_with_windows`, тема и порог.
- [x] Тесты: 169 (гистерезис уведомлений, пороги, конфиг, трей-логика, состояния уведомлений).
- [x] Проверка на Windows 11: трей создан, закрытие окна скрывает его (процесс жив), клик по трею возвращает окно; переключатель автозапуска создаёт и удаляет запись `Run`.

### Этап 9 — совместимость и поставка

- [ ] Заполнить `docs/compatibility.md` по протестированным устройствам.
- [ ] Регрессионный чек-лист для Windows 10/11.
- [ ] Portable-сборка.
- [ ] Установщик.
- [ ] Решение по MSIX.

## Технический бэклог

- [ ] Заменить поиск окна по заголовку на надёжный IPC между экземплярами.
- [ ] Вынести `core`/`providers` в workspace-crates при росте проекта.
- [ ] Выбрать лицензию репозитория.
- [ ] Настроить branch protection для `main`.
- [ ] Добавить `docs/adr/0001-single-crate-vs-workspace.md`.
- [ ] Добавить `docs/adr/0002-storage-sqlite.md`.
- [ ] Проверить поведение на Windows 10 21H2+.
- [ ] Проверить сценарии сна/пробуждения и док-станций.
- [ ] Локализация: вынести строки, добавить английский язык.
