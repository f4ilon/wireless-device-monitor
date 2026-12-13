# Corsair (Slipstream / bragi)

**Транспорт:** 2.4 GHz приёмник Slipstream, USB-кабель. Совместимо с iCUE.

## Мыши: Dark Core RGB Pro SE, M75

Приёмник `1B1C:1B7F` (Dark Core), `1B1C:1BDC` (M75, product
"SLIPSTREAM WIRELESS USB Receiver").

64-байтные кадры «за report id 0» (hidapi: `00 | 64 байта`, 65 байт):

```text
request:  00 02 <target> 02 0F ...       target 0x09 — мышь, 0x08 — приёмник
response: 01 02 00 <value:2 LE> ...
```

- `0x02` — команда «get property»;
- `0x0F` — свойство «battery»;
- значение — десятые доли процента (`0x0226` = 550 = 55%);
- зарядка не отдаётся.

Фильтровать кадры строго по форме: device records приёмника и notices не
являются уровнем. Запрашивать дважды и принимать только два одинаковых
ответа — второй экземпляр iCUE/SignalRGB может положить в канал ответ на
другое свойство.

## Гарнитуры

### Void Elite Wireless (`1B1C:0A55`)

Коллекция `ffc5:0001` (interface 3). Один output-отчёт:

```text
request:  c9 64
response: 64 00 <level> b1 <status>
```

`level` — процент, бит 7 маскируется (поднятый микрофон). `status`:
`0` нет гарнитуры, `1` норма, `2` низкий заряд, `4/5` зарядка.
Это старый протокол без сессии; **unverified** на момент исследования.

### HS80 RGB Wireless (`1B1C:0A69` USB, `0A6A` charging, `0A6B` receiver)

Коллекция `ff42` на interface 3. 64-байтный запрос:

```text
02 <target> 02 0F          target 0x08 — кабель, 0x09 — приёмник
```

Ответ только формы `01 <channel> 02 00`, где `channel = target - 0x08`;
уровень — десятые доли процента в bytes 4..5 (`0..1000`).
У `0A6A` нет battery-control коллекции: зарядка выводится из USB-identity.

### Void v2 / Virtuoso Max / HS80 Max (`1B1C:2A08/2A02/0A97`)

Interface 4, 65-байтные записи `00 02 <endpoint> 02 <cmd>`:
endpoint `0x08` — приёмник, `0x09` — гарнитура. После минимального
wake-handshake команда `0x0F` отдаёт 16-битное значение в сотых долях
процента в bytes 4..5. Ответ не всегда является уровнем — повторять и
отклонять.

### Virtuoso RGB Wireless SE / XT

`1B1C:0A3E` receiver / `0A3D` cable / `0A40` Slipstream Multi-Device
(SE); `1B1C:0A64` receiver / `0A62` cable (XT).

Routed-обмен на report `0x02`:

```text
request:  02 <target> 02 <property>        target 0x09 headset, 0x08 device
response: 01 01 02 <status> <value:4 LE>
```

- property `0x0F` — уровень в десятых долях процента;
- property `0x10` — charging (`1`);
- status `00` ok, `05` no such property, `09` refused.

На Windows кадр идёт **без** report-id-префикса: 64 байта, первый `0x02`.
Все варианты с префиксом отклоняются (`0x57`). Объёмы/уведомления гарнитуры
(report `0x0E`) не считать ответом.

## Сон и конкуренция

- iCUE/SignalRGB могут держать приёмник; ответы фильтровать по каналу/свойству.
- Спящая гарнитура/мышь не отвечает; сохранять последний уровень как stale.
- Не отправлять настройки; используются только read-only battery/property
  запросы.

## Источники

- HeadsetControl: https://github.com/Sapd/HeadsetControl
- ckb-next (bragi): https://github.com/ckb-next/ckb-next
- OpenLinkHub (slipstream): https://github.com/LiquidUxin/OpenLinkHub
- HaloBattery: https://github.com/HeyOkay/HaloBattery/blob/main/docs/protocols.md
