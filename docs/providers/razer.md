# Razer (HyperSpeed / 2.4 GHz)

**Транспорт:** USB-приёмник HyperSpeed, USB-кабель или прямое подключение.
Совместимо с Synapse (чтение не блокирует фирменное ПО).

## 90-байтный отчёт

Стандартный отчёт Razer — 90 байт:

| Смещение | Поле |
|---|---|
| `0` | status: `0x00` новый запрос, `0x01` busy, `0x02` OK, `0x03` failure, `0x04` no response, `0x05` not supported |
| `1` | transaction id |
| `2..3` | remaining packets, big-endian |
| `4` | protocol type (`0x02`) |
| `5` | data size |
| `6` | command class |
| `7` | command id |
| `8..87` | arguments (80 байт) |
| `88` | CRC |
| `89` | reserved |

CRC — XOR байтов `2..88` (не включая сам CRC).

## Заряд

| Команда | Значение |
|---|---|
| class `0x07`, id `0x80`, data size `0x02` | уровень |
| class `0x07`, id `0x84`, data size `0x02` | зарядка |

Ответ `0x07 0x80`: `arguments[1]` — сырое значение `0..255`, процент
`round(raw / 255 * 100)`. Например, `0xAB` (171) → 67%.
Ответ `0x07 0x84`: `arguments[1] != 0` — на зарядке.

Статус `0x04` означает «устройство спит/не отвечает»; последний уровень
сохраняется как stale, а не обнуляется.

## Transaction id

| Устройство | Transaction id |
|---|---|
| Мыши | `0x1F` (некоторые старые — `0x3F`) |
| Гарнитуры | `0x3F` |
| Беспроводные клавиатуры | `0x9F` |
| Проводные клавиатуры | `0x3F` |

Неверный transaction id приводит к молчанию или чужому ответу.

## Где отправлять

- Мыши: control/vendor-коллекция приёмника; 90-байтный feature report.
- Клавиатуры: control-коллекция, часто USB interface 2
  (BlackWidow V3 Pro `1532:025C`, DeathStalker V2 Pro TKL `1532:0296`).
- Некоторые приёмники требуют **output** report вместо feature.
  Пробовать `send_feature_report`, при ошибке — `write`.
- Первый байт для hidapi — report id `0x00` (он же status нового запроса);
  передавать полные 90 байт.

## Модели

| Класс | Примеры | VID:PID | Статус |
|---|---|---|---|
| Мыши | DeathAdder V4 Pro | `1532:00BF` | confirmed |
| Мыши | Viper V4 Pro (кабель/приёмник) | `1532:00E5/00E6` | confirmed |
| Мыши | Basilisk V3 Pro, Basilisk Ultimate, Viper, Naga, Mamba, Lancehead, Pro Click | `1532:*` | documented (OpenRazer) |
| Клавиатуры | BlackWidow V3 Pro | `1532:025C/025A` | documented |
| Клавиатуры | DeathStalker V2 Pro TKL | `1532:0296/0298` | confirmed |
| Гарнитуры | BlackShark V2 Pro (2020) | `1532:0528` | documented |
| Гарнитуры | Barracuda Pro / BlackShark V2 Pro (2023) | `1532:053A/0555` | documented |

Читать заряд только у моделей, которые поддерживает OpenRazer; список
`KNOWN` в `providers/razer.py` HaloBattery — практический ориентир.

## Гарнитуры: протокол «PA»

Barracuda Pro и часть BlackShark не отвечают на мышиный `0x07/0x80`.
Они используют 64-байтные vendor-кадры `P`,`A` → `P`,`I`:

- battery — команда `0x21`, уровень в data-байте;
- charging — команда `0x2A`.

BlackShark V2 Pro (2020) использует 64-байтный feature `FF` на `FF00`,
запрос `FF 0A 00 FD 04 12 F1 02 05`; состояния: `01` battery, `02` low,
`03` very low, `09` charging, `06` complete. Уровень грубый
(100→80→50→30→10), при зарядке может прыгать; в UI лучше показывать
статус зарядки и не делать вид, что процент точный.

## Сон / конкуренция

- Synapse держит устройство; чтение feature-отчёта не мешает.
- Спящая мышь отвечает `status 0x04`; это нормальный сценарий.
- Не отправлять настройки (DPI, подсветка, макросы) — только `0x80/0x84`.
- Для приёмника с несколькими устройствами (мышь + клавиатура) проверять
  product string/PID и не смешивать ответы.

## Источники

- OpenRazer: https://github.com/openrazer/openrazer
- razer-battery-report: https://github.com/xzeldon/razer-battery-report
- HaloBattery protocol notes: https://github.com/HeyOkay/HaloBattery/blob/main/docs/protocols.md
- Synapse/OpenRazer command tables: `librazer/razer_commands.c`
