# Прочие семейства

Здесь собраны протоколы, которые не образуют отдельного крупного семейства,
но покрывают заметную часть рынка 2.4 GHz-периферии.

## Sinowealth feature `0x83`

Общий обмен для Glorious, Lamzu, WLmouse, G-Wolves и части MCHOSE:

```text
request:   00 00 02 02 00 83 00 ...      (65 байт, feature report id 0)
response:  A1 <status> 02 02 00 83 <charging> <level> …
```

- `byte 0` ответа: `A1` awake, `A2` waking, `A4` asleep;
- `byte 6` — `0x83` (эхо команды);
- `byte 7` — зарядка (`0` нет, non-zero есть);
- `byte 8` — уровень.

Прошивки отличаются порядком: Maya X отвечает
`a1 00 02 02 00 83 <charging> <level>`, где зарядка и уровень идут сразу
после эха. Поэтому парсить оба варианта, проверяя маркер `A1` и диапазон
0..100.

| Модель | VID:PID | Особенность |
|---|---|---|
| Glorious Model O Wireless | `258A:2022` | feature 65 байт; зарядка по появлению проводного id |
| Lamzu Maya X | `373E:001E/001C` | `ffff:0000` interface 2 |
| Lamzu Tachi | `37B0:000C` | layout как Glorious, unverified |
| WLmouse Beast X / Mini Pro / Max | `36A7:A880` и др. | `ffff:0000`; Max подтверждён |
| G-Wolves (новые) | `33E4:*` | тот же `00 00 02 02 00 83` |

## MCHOSE

| Модель | VID:PID | Обмен |
|---|---|---|
| A5 Pro Max | `2023:F013/F015/F019` | feature на `0xFFFF`, page `0x00`, cmd `0x83`; маркер `A1`, зарядка byte 6, уровень byte 7 |
| M7 Ultra | `5253:1020` | feature `0x11`/`0x12`, cmd `0x06`, payload инвертирован; уровень и зарядка в ответе |
| A7 V2 Ultra | `3837:100B` | как M7 |
| G7 | `A8A5:2255` | output `00 55 30 A5 0B 2E 01 01 01`; ответ `AA 30`, уровень byte 8, зарядка byte 9 |

У M7/A7 при спящей мыши ответ нулевой — сохранять последний уровень как
stale. G7 подтверждён на донгле и кабеле; A5 Pro Max подтверждён на 1K.

## VAXEE

Приёмники `3057:*` (4K и др.). 64-байтный feature report:

```text
0E A5 <cmd> 01 01 ...
```

Ответ эхом команды и значением в byte 5:

- cmd `0x0B` — уровень в шагах 5% (`byte5 * 5`, допустимо 0..20);
- cmd `0x10` — зарядка (non-zero).

Ответ в feature-буфере появляется примерно через 100 мс; спящая мышь может
проигнорировать первый обмен, поэтому пара повторяется через 300 мс.
Искать по VID + usage page `0xFF05`, а не по PID. E1 подтверждён.

## NZXT Lift Elite

`1E71:2101` (донгл), `1E71:2129` (кабель). 64-байтные отчёты `4E`:

```text
request:   4E 02 81 00 B0 …        (02 — мышь, 81 — read property, B0 — telemetry)
response:  4E 02 97 …              (после 4E E5 ACK)
```

Уровень — bytes 17..18 LE; напряжение — bytes 8..9 (мВ); бит 0 byte 22 —
зарядка. Протокол из USBPcap захвата NZXT CAM; других открытых реализаций нет.

## Keychron

`3434:D028` (Ultra-Link 8K), `D048` (кабель), `D026` (Nape Pro).
64-байтный feature `B3 06` → input `B4 06`, уровень в byte 20.
Nape Pro публикует vendor-коллекцию на interface 1 (`ffc1:0001`), остальные —
на interface 4. Повторять до трёх раз; уровень >100 отклонять.

## ATK V75X (клавиатура)

`320F:5088` (донгл), `320F:5055` (кабель), коллекция `FF1C:0092`.
Output report `04` + 31 байт: little-endian request id, команда `1A`, нули.
Ответ эхом id/команды; уровень — byte 7, зарядка — byte 8 (`1` charging,
`2` также допустим). Подтверждён на V75X.

## Lofree Hyzen

`388D:0025`, vendor `FF1C:0092`, report `0x04`.
Транзакция `00 00 01` (start), команда, `00 00 02` (end). `AA` — online,
`1A` — уровень в byte 7. Только донгл, без зарядки.

## URX Core75

`36B0:3002`, VIA raw HID `FF60:0061`, interface 1, 32 байта, report 0,
custom channel 0. Запрос `00 | 08 00 07 00 …` (VIA custom get, value 7);
ответ `08 00 07 <level>` — уровень в byte 4. Зарядка не отдаётся.

## Alienware Pro Wireless Keyboard

`413C:211D`, vendor `FF00:0001` interface 1. 64-байтный **feature**
`0E A1 00 …` → input `0E A1 <level> <state>`, где level — byte 2
(`0E A1 5C 00` = 92%), state byte 3: `0` battery, `4` charging.
Фильтровать служебные `0E 05/17/83/88/89/97`.

## AM Infinity 8K

`3151:5007`. Нулевой `0xF7` poll, затем status report `0x05`
(`05 00 00 64 01 01 01 02`), заряд — byte 3. Только уровень, без зарядки.

## JBL Quantum 910

`0ECB:2088`, `ff13:0001` interface 5. Гарнитура сама присылает report `0x08`
с уровнем в byte 1; report `0x2F` — mute. Запроса нет; последний уровень
хранить как stale.

## Не-HID источники

Audeze Maxwell (`3329:4B19`), Sony INZONE H9 (COM), Plantronics BT600
(Bluetooth relay), Corsair Void/HS80/Virtuoso и HyperX-гарнитуры имеют
собственные протоколы; часть из них описана в [corsair.md](corsair.md) и
[hyperx.md](hyperx.md). Для них нельзя использовать общий HID-battery путь.

## Источники

- HaloBattery: https://github.com/HeyOkay/HaloBattery/blob/main/docs/protocols.md
- Lamzu battery: https://github.com/lavandiI/lamzu-battery
- Glorious battery monitor: https://github.com/Rodrigo-200/GloriousBatteryMonitor-Go
- MCHOSE web driver: https://github.com/z750sasr/mchose-a5-pro-max-web-driver
- VAXEE mousebatt: https://github.com/ryanlewis/mousebatt
- Keychron DKMS: https://github.com/csutcliff/keychron-battery-dkms
- LennardKittner/HyperHeadset: https://github.com/LennardKittner/HyperHeadset
