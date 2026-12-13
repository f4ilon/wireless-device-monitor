# Compx / Nordic (17-байтные кадры)

Самое распространённое семейство 2.4 GHz-приёмников: Compx, Nordic,
Sinowealth-совместимые прошивки. Его используют Pulsar, VXE/ATK, Hitscan,
G-Wolves, iRocks, некоторые клавиатуры и даже отдельные Corsair-мыши.

## Кадр

17 байт, report id `0x08`:

```text
request:   08 04 00 00 00 00 00 00 00 00 00 00 00 00 00 00 49
response:  08 04 00 00 00 02 <level> <state> <mV hi> <mV lo> … <checksum>
```

| Поле | Значение |
|---|---|
| `0` | report id: `0x08`; некоторые модели отвечают `0x09` |
| `1` | команда `0x04` (battery) |
| `6` | уровень `0..100` |
| `7` | `0` разряд, `1` на кабеле/зарядка, `2` заряжено |
| `8..9` | напряжение, big-endian мВ (не на всех моделях) |
| `16` | контрольная сумма |

Контрольная сумма: сумма всех 17 байт по модулю 256 равна `0x55`:

```text
checksum = (0x55 - sum(bytes[0..16])) & 0xFF
```

Запрос с нулями: `0x55 - (0x08 + 0x04) = 0x49`.
Ответ с уровнем 35%: `08 04 00 00 00 02 23 00 0E 94 … 82`
(`0x0E94` = 3732 мВ).

## Куда отправлять

- Коллекция `ff02:0002` (usage page `0xFF02`, usage `0x0002`), обычно
  interface 1. У приёмника бывает 5–6 vendor-коллекций; отвечает только эта.
- Обычно **output report**; если Windows отказывает в записи 17 байт,
  пропускать коллекцию (отказ выглядит как «мышь выключена»).
- iRocks M31R: запрос идёт **feature report** на `ff02:0002`, ответ —
  input report на `ff01:0000`; заголовок ответа может быть `0x09` или `0x08`,
  контрольная сумма считается по фактическому заголовку.
- Некоторые приёмники отвечают на `0x08`, некоторые — на `0x09`; проверять оба.
- Ответ читать только при совпадении report id/команды и валидной сумме.

## Состояние связи

- iRocks: перед зарядом спросить команду `0x03` («connection status»);
  только ответ с `byte[2] == 0` и `byte[6] == 1` означает online.
  Иначе уровень не читать; последнее значение — stale (300 с).
- Если связи нет — таймаут; это нормальный сценарий сна, не `0%`.
- Команда `0x10`/`0x03`/`0x05` и другие служебные команды в WDM не
  используются; только `0x04` (и `0x03` для проверки online у iRocks).

## Модели и VID:PID

| Семейство | Примеры | VID:PID |
|---|---|---|
| Compx | Compx/Nordic приёмники, Lamzu, VXE | `3554:F508/F50D/F50F/F510/F53C/F58A/F58C`, `3710:5406/3414` |
| Pulsar | X2 V2 Mini, X2 CrazyLight Mini | `3710:5406/3414` |
| VXE / ATK | R1 SE+, R1 Pro Max, X1 Pro, Fire X | `3554:F58A/F58C/F505/F506`, `373B:1085/101A/101B` |
| Hitscan | Hyperlight | `3770:0200/0100` |
| iRocks | M31R | `14A5:C009/C010` |
| Corsair | Sabre v2 Pro Ultralight | `1B1C:2B2A` |
| Teevolution | Terra Pro | `3554:F523` |
| Клавиатуры | AULA F75, LEOBOG Hi75C Pro, Compx keyboard receivers | `3554:FA09` |

Подтверждено на реальном оборудовании публичными источниками: Pulsar X2,
VXE R1 Pro Max (приёмник и кабель), ATK X1 Pro, Hitscan (по захвату),
iRocks M31R, Corsair Sabre v2 Pro, VXE Dragonfly 4K. Формат одинаковый;
отличаются только транспорт (output/feature), заголовок ответа и наличие
напряжения.

Локально в WDM подтверждён Compx-приёмник `3554:F53C` («2.4G Wireless
Receiver»): ответ 90 %, не заряжается, дочерний узел создан по слоту `0`.

## Сон и совместная работа

- Спящая мышь не отвечает; таймаут — не `0%`.
- Приёмник может отвечать из кеша при выключенной мыши (iRocks), поэтому
  проверка link state обязательна для таких моделей.
- Фирменное ПО (ATK HUB, Pulsar Fusion, iRocks) может работать параллельно;
  фильтрация по эху и контрольной сумме обязательна.
- Не отправлять DPI/подсветку/макросы; только battery/status.

## Источники

- HaloBattery Compx/Pulsar/VXE notes: https://github.com/HeyOkay/HaloBattery/blob/main/docs/protocols.md
- python-pulsar-mouse-tool: https://github.com/andrewrabert/python-pulsar-mouse-tool
- OpenMouse ATK driver: https://github.com/openmouse/protocol
- iRocks M31R captures (#309): https://github.com/HeyOkay/HaloBattery/issues/309
- Lamzu battery: https://github.com/lavandiI/lamzu-battery
