# Logitech HID++ 2.0

**Транспорт:** USB-приёмники Unifying / Bolt / Lightspeed / Nano, прямое
USB-подключение. Работает параллельно с G HUB.

## Транспорт

| Коллекция | Назначение |
|---|---|
| `ff00:0001` | короткие отчёты HID++, 7 байт |
| `ff00:0002` | длинные отчёты HID++, 20 байт |
| `ff43:…` | отдельные устройства (например, G535, PRO X 2 Centurion) |

Дочерние устройства приёмника занимают слоты `1..6`; прямое подключение
использует индекс `0xFF`. Пустой слот отвечает ошибкой `0x08`.

Известные PID приёмников (Solaar): `C52B`, `C532` (Unifying), `C548` (Bolt),
`C52F`, `C518`, `C51A`, `C51B`, `C521`, `C525`, `C526` (Nano),
`C52E`, `C531`, `C534`, `C535`, `C537`, `C539`, `C53A`, `C53D`, `C53F`,
`C541`, `C545`, `C547`, `C54D`, `C54F` (Lightspeed и PRO X3 Superstrike).

> Приёмник определяется по instance-части HID-пути. Два Unifying-приёмника
> имеют одинаковый `046D:C52B`; PID недостаточно.

## Кадры

Короткий отчёт (`0x10`, 7 байт):

```text
10 <slot> <feature> <function<<4 | swid> <params...>
```

Длинный (`0x11`, 20 байт, остаток нулями) — для ответов с длинными
параметрами. Ответ приходит тем же report id. Ошибка:

```text
10 <slot> 8F <feature> <function|swid> <error>
11 <slot> FF <feature> <function|swid> <error>
```

`error 0x08` — пустой слот приёмника.

## Обнаружение фичи

Корневая фича `0x0000`:

| Функция | Запрос | Ответ |
|---|---|---|
| `0x00` getFeature | `<feature hi> <feature lo>` | `<index> <type> <version>` |
| `0x01` ping | — | устройство в слоте живо |

Индекс `0x00` в ответе означает «фичи нет». Дальше все запросы идут по
найденному индексу фичи.

## Заряд

Проверять фичи в порядке `0x1004` → `0x1000` → `0x1001`.
Первая поддерживаемая используется как источник.

### `0x1004` Unified Battery, функция `1`

```text
params: <percent> <level flags> <status>
```

`status`: `0` discharging, `1` charging, `2` almost full, `3` full,
`4` slow charging.

### `0x1000` Battery Status, функция `0`

```text
params: <percent> <next level> <status>
```

`status` тот же. Процент — основной источник.

### `0x1001` Battery Voltage, функция `0`

```text
params: <mV hi> <mV lo> <flags>
```

`flags` бит 7 — зарядка; младший байт `1` — «полностью заряжено».
Процент вычисляется по кривой Li-ion (Solaar), а не линейно от 3.0 до 4.2 В.
Напряжение без процента считается менее точным; в UI показывать как
`Confidence::High`, но с оговоркой.

### `0x1F20` ADC (гарнитуры)

```text
params: <mV hi> <mV lo> <flags>
```

Бит 0 — гарнитура подключена, бит 1 — зарядка. Ответ с ошибкой означает,
что гарнитура подключена, но неактивна.

## HID++ 1.0 (старые устройства)

Устройства без таблицы фич читаются коротким отчётом
`10 <slot> 81 <register>`:

| Регистр | Значение |
|---|---|
| `0x0D` | процент + статус: `30` discharging, `50` recharging, `90` full |
| `0x07` | дискретный уровень `7/5/3/1` + байт зарядки |

Порядок как в Solaar: сначала `0x0D`, затем `0x07`.

## Особые модели

| Модель | Особенность |
|---|---|
| G502 LIGHTSPEED | `0x1001` voltage, кривая Li-ion |
| G502 X PLUS | `0x1004` unified percent |
| G535 | только long-отчёт `11 FF 05 0D` → `10 FF 05 0D <mV hi> <mV lo> <state>` (`01` discharging, `03` charging); без feature table |
| PRO X 2 LIGHTSPEED | не HID++ на `ff43`: транспорт «Centurion» на `ffa0:0001`, report `0x51`, bridge-фича `0x0003`, фича заряда `0x0104` |
| MK710 | HID++ 1.0, регистры `0x0D`/`0x07` |

## Сон и совместная работа

- Спящее устройство не отвечает; это не `0%`. Сохранять последний уровень
  как stale.
- G HUB использует тот же приёмник; совпадение `slot + feature + function`
  обязательно, иначе можно прочитать чужой ответ.
- Не выводить отсутствующие байты нулями: короткий ответ содержит только
  реально переданные параметры.

## Источники

- Solaar, `lib/logitech_receiver`: https://github.com/pwr-Solaar/Solaar
- HaloBattery, Logitech protocol notes: https://github.com/HeyOkay/HaloBattery/blob/main/docs/protocols.md
- Solaar receiver PIDs: `lib/logitech_receiver/base_usb.py`
