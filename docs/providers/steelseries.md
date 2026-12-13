# SteelSeries

**Транспорт:** 2.4 GHz приёмник, USB-кабель, Bluetooth (системный заряд).
Совместимо с SteelSeries GG; команды только на чтение.

## Aerox / Prime (мыши)

Приёмник помечает беспроводные opcode битом `0x40` относительно проводных.
Проводной `0x92` молчит, беспроводной `0xD2` отвечает.

Запрос — 64-байтный output-отчёт, интерфейс 3, без numbered report:
hidapi получает `00 | <64 байта>` (65 байт). Ответ — report `D2`.

```text
request:  00 D2 00 ... (65 байт)
response: D2 <b>
```

Разбор `b`:

- charging: `b & 0x80`;
- level code: `b & 0x7F`;
- `1..21` → `(code - 1) * 5` процентов;
- `> 21` → некоторые прошивки отдают прямо процент;
- `0` → мышь спит/выключена, а не `0%`.

Проверка link state: `0xBC` → `BC 01 ...` (link up), `BC 00` (link down).

| Модель | VID:PID | Особенность |
|---|---|---|
| Aerox 3 Wireless | `1038:1838` | confirmed |
| Aerox 3 CS2 Dragon Lore | `1038:1878` | same, untested |
| Aerox 5 Wireless | `1038:1852/185C/1860` | same `D2` |
| Aerox 9 Wireless | `1038:1858/1874` | confirmed level |

## Rival 3 Wireless

Приёмник `1038:1830`; коллекция `FFC0` (не по номеру интерфейса).
Запрос — 64-байтный output `00 AA 01 ...`.

Два документированных формата ответа; поддержать оба:

1. Эхо `AA`: уровень в byte 1, зарядка в byte 3;
2. 3-байтный ответ rivalcfg: уровень в byte 0, зарядка в byte 2
   (зарядка только `0`/`1`).

Уровень >100 отклонять; ведущий `0x00` пропускать. Rival 650 держит
коллекцию на интерфейсе 0 — поэтому искать по usage page `FFC0`.

## Гарнитуры Arctis

### Arctis Nova 7 (`1038:22A1`)

Output `00 B0` на interface 3 (`FFC0`); ответ содержит уровень и состояние
(off / charging / on battery). Та же команда у Nova 5/5X и других вариантов
Nova 7.

### Arctis Nova Elite (`1038:2244`)

Read-only `01 B0` (64 байта, report id `01`) на vendor-коллекцию interface 3.
Прямой ответ `01 B0`: уровень в byte 6, power state byte 14, charging byte 15.
Также читать `07 B7` (уровень byte 2, charging byte 4: `02` charging, `08` battery)
и `07 B5` (power state: `01` off, `02` cable charging, `04` standby, `08` online).
Если состояние `01` (off) — уровень не показывать.

### Arctis Nova Pro Wireless (`1038:12E0/12E5`)

`B0` с report id `06` (не `00`): уровень — девятиступенчатый код в byte 6
(«примерно NN%»), состояние в byte 15 (`01` off/out of range, `02` charging,
`08` battery). Код >8, неизвестное состояние или ответ <16 байт отклонять.

### Старые Arctis / GameBuds

Запросы HeadsetControl (`b0`-серия), включая Arctis 1/7/9/Pro Wireless,
Arctis 7+, GameBuds с пониженным уровнем нижнего наушника.

## Сон

- 2.4 GHz link засыпает при простое; запрос к спящей мыши не отвечает.
- `0` в уровне — сон/выключение.
- Bluetooth-режим читается системным GATT/DEVPKEY, а не `D2`.

## Источники

- alloyctl protocol notes: https://alloy.szymon-wilczek.me/protocol/steelseries-aerox3-wireless.html
- rivalcfg: https://github.com/flozz/rivalcfg
- HeadsetControl: https://github.com/Sapd/HeadsetControl
- HaloBattery: https://github.com/HeyOkay/HaloBattery/blob/main/docs/protocols.md
