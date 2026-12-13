# HyperX (NGENUITY)

**Транспорт:** 2.4 GHz приёмник, USB-кабель. Совместимо с NGENUITY.

## Pulsefire Haste 2 Wireless

Приёмники `03F0:0D97` и `03F0:0F98`, vendor collection `FF00:0001`
(interface 2), 64-байтные пакеты.

```text
request:  50 02        (report id = команда, затем sub-command, нули)
response: 51 02
          [2]    level 0..100
          [3]    charging: 0 нет, 1 идёт, 2 полный, 3 charger error, FF неизвестно
          [4..5] temperature, i16 LE
          [6..7] voltage, u16 LE (mV)
          [8]    gauge chip
          [9]    charger chip
link:     52 01 -> 53 01 <connected>   (0 = asleep/off)
```

Пауза между пакетами ≥10 мс, как в NGENUITY. При status `2` (полный) считать
зарядкой; при `3`/`FF` уровень показывать, но статус зарядки не утверждать.
Спящая мышь сохраняет последний уровень как stale.

## Cloud III Wireless

Приёмники `03F0:05B7`, `03F0:0C9D`; коллекция `FF13:0001`, 62-байтный
пакет `66 <command> 00 ...`; ответ 62 байта, второй байт — эхо команды или
парный response id:

- `0x89`/`0x0D` — уровень в byte 4 (только если byte 2 или 3 ≠ 0);
- `0x8A`/`0x0C` — зарядка в byte 2 (`0` нет, `1` charging, `2` full).

На Windows некоторые донглы принимают пакет только как **feature report**:
при ошибке `write` повторить `send_feature_report`.

## Cloud II Core Wireless

`03F0:0995` / `0795`, тот же `66 89`/`66 8A`. Уровень в byte 4; зарядка —
`66 8A`.

## Cloud III S Wireless

`03F0:02CC` / `06BE`. 64-байтный **output**:

```text
0c 02 03 01 00 <cmd>       cmd 06 battery, 48 charging
response: input 0x0C, command в byte 5, value в byte 6 (FF = нет значения)
```

Byte 3 = `01` означает read-only; feature-вариант игнорируется.

## Cloud II Wireless

`03F0:0696` / `018B`; коллекция `FF90:0303` (не по порядку!).
52-байтный output `06 ff bb <cmd> 00`:

- cmd `02` — уровень в byte 7 (напряжение в 5..6);
- cmd `03` — зарядка в byte 4.

## Cloud Core Wireless

`0951:173F` / `1740` (или `03F0`), feature report
`FF 07 00 FD 04 0C F1 02 01 04 F0 0C` + нули. Ответ `FF 12`:
напряжение LE в bytes 11..12, byte 9: `03` battery, `05` charging.
Процента нет — только кривая напряжения (≈20 точек), показывать «примерно».
Ответ вне `2500..4500 мВ` отклонять.

## Cloud Alpha 2

`03F0:08BE`; коллекция `FF13:FF00`; output `50 02 00 00 ...` →
`51 02`, уровень — index 2, зарядка — бит 7 index 6. `61 02` — не батарея;
уровень >100 отклонять.

## Сон / конкуренция

- NGENUITY оставляет в канале служебные `44/45/FB/FF 01` — фильтровать по
  эху команды и ожидать до 1 с.
- Спящее устройство не отвечает; `0` не считать пустым зарядом.
- Не отправлять настройки; только чтение статуса.

## Источники

- ngenuity-linux-cli: https://github.com/PMarinov1994/ngenuity-linux-cli
- HeadsetControl: https://github.com/Sapd/HeadsetControl
- LennardKittner/HyperHeadset: https://github.com/LennardKittner/HyperHeadset
- HaloBattery: https://github.com/HeyOkay/HaloBattery/blob/main/docs/protocols.md
