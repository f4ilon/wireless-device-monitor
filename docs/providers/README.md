# Протоколы 2.4 GHz и вендорские HID-протоколы

Исследование этапа 5: как разные производители отдают уровень заряда через
USB-приёмник, кабель или HID. Документы описывают только **чтение**; команды
изменения настроек (DPI, подсветка, макросы, прошивка) не используются.

## Статусы

| Статус | Значение |
|---|---|
| **confirmed** | Протокол подтверждён на реальном устройстве публичным источником (HaloBattery, OpenRazer, Solaar, HeadsetControl и т.п.). Локально в WDM ещё не проверялся, если не указано иное. |
| **documented** | Есть публичная реализация/описание, аппаратной проверки нет. |
| **experimental** | Формат выведен из захвата или одного устройства; требует проверки. |
| **local** | Проверено в этом репозитории на доступном оборудовании. |

## Что реализовано

Реестр `src/providers/manufacturers/mod.rs` — это и есть белый список
`SafeQuery`: протокол вне `PROTOCOLS` не опрашивается, мутирующих команд нет.
Чтение возвращает список логических устройств (`VendorDevice`), поэтому
ресивер может отдать несколько зарядов сразу (слоты Logitech).

| Модуль | Семейство | Транспорт чтения |
|---|---|---|
| `compx.rs` | Compx/Pulsar/VXE/ATK/Lamzu/Redragon/… | output `08 04`, fallback feature |
| `logitech.rs` | HID++ 2.0 (слоты 1–6, имя и тип через `0x0005`) | короткий/длинный отчёт |
| `razer.rs` | 90-байтный отчёт | feature, fallback output |
| `steelseries.rs` | Aerox `D2`, Rival `AA 01` | output |
| `asus.rs` | ROG `12 07` | feature, fallback output |
| `hyperx.rs` | Haste 2 / Cloud III / Cloud II | output |
| `sinowealth.rs` | Glorious, WLmouse, Lamzu Maya X | feature-мейлбокс `0x83` |
| `vaxee.rs` | VAXEE 4K/кабель | feature + GetFeature |
| `keychron.rs` | Ultra-Link, Nape Pro | feature, fallback output |
| `atk.rs` | ATK V75X | output `04` + `1A` |
| `nzxt.rs` | Lift Elite | output + чтение `97` |
| `alienware.rs` | Pro Wireless Keyboard | feature + фильтр `a1` |
| `mchose.rs` | MCHOSE G7 | output `55 30 …` |
| `urx.rs` | Core75 | VIA custom get |
| `am_infinity.rs` | AM Infinity 8K | poll `F7` → `05` |
| `jbl.rs` | Quantum 350/360/610/810 | feature `0x49` |

Не реализованы (описаны, ждут железа): Corsair bragi/slipstream, ASUS OMNI
pair list, Logitech HID++ 1.0, гарнитуры Razer/SteelSeries/HyperX Cloud Core,
MCHOSE M7/A7/A5, G-Wolves, Lofree, JBL 910.

## Семейства протоколов

| Семейство | Транспорт | Запрос | Поле заряда | Зарядка | Документ |
|---|---|---|---|---|---|
| Compx / Nordic | 17-байт, report `0x08` | `08 04 …` | byte 6 | byte 7 | [compx.md](compx.md) |
| Logitech HID++ 2.0 | короткий `0x10` / длинный `0x11` | feature `0x0000` → `0x1004`/`0x1000`/`0x1001` | params | status/flags | [logitech.md](logitech.md) |
| Razer | 90-байт feature | class `0x07`, cmd `0x80` | `arguments[1]` (0–255) | `0x84` | [razer.md](razer.md) |
| SteelSeries | 65-байт `00 D2` / `AA 01` / `B0` | opcode | byte 1 / 0 | bit 7 / byte 3 | [steelseries.md](steelseries.md) |
| Corsair | 64/65-байт routed / bragi | `0x02` + property | tenths/hundredths | отдельный property | [corsair.md](corsair.md) |
| ASUS ROG | 65-байт report 0 / `03 12 07` | `12 07` | byte 5 | byte 10 | [asus-rog.md](asus-rog.md) |
| HyperX | 64-байт `50 02` / `66 89` / `0C` | NGENUITY | byte 2 / 4 / 6 | byte 3 / 2 | [hyperx.md](hyperx.md) |
| Sinowealth / feature `0x83` | 64–65-байт feature | `00 00 02 02 00 83` | byte 8 / 7 | byte 7 | [others.md](others.md) |
| MCHOSE / VAXEE / NZXT / Keychron / ATK / Lofree / URX / Alienware | разные feature/output | см. документ | см. документ | см. документ | [others.md](others.md) |

## Матрица покрытия

| Производитель | Примеры моделей | VID:PID | Статус |
|---|---|---|---|
| Compx / Nordic | Compx-приёмники, Pulsar X2, VXE R1, ATK X1, Hitscan Hyperlight, G-Wolves, iRocks M31R, Corsair Sabre v2 Pro, Teevolution | `3554:*`, `3710:*`, `373B:*`, `3770:*`, `14A5:C009` | confirmed (Compx, Pulsar, VXE, ATK, iRocks) |
| Logitech | G502 LS, G502 X Plus, G Pro X Superlight, MK710, G535, PRO X 2 LS | `046D:C52B/C539/C547`, `046D:0AF7` | documented/confirmed по источникам |
| Razer | Basilisk V3 Pro, DeathAdder V4 Pro, Viper V4 Pro, BlackWidow V3 Pro, DeathStalker V2 Pro | `1532:*` | confirmed (DeathAdder V4, Viper V4, DeathStalker) |
| SteelSeries | Aerox 3/5/9, Rival 3, Arctis Nova 7/Elite/Pro | `1038:1838/1830/1852/1858/22A1/2244/12E0` | confirmed (Aerox 9, Nova Elite) |
| Corsair | Dark Core RGB Pro SE, M75, Void Elite, HS80, Virtuoso | `1B1C:1B7F/1BDC/0A55/0A69/0A40` | confirmed (Dark Core, M75, Virtuoso 0A40) |
| ASUS ROG | Gladius III, Harpe II Ace, OMNI receiver | `0B05:1A72/1AD0/1ACE` | confirmed (Harpe II Ace, OMNI) |
| HyperX | Pulsefire Haste 2, Cloud II/III/Core/Alpha 2 | `03F0:0D97/0F98/05B7/0995/08BE` | confirmed (Haste 2, Cloud III S, Cloud II Core, Alpha 2) |
| Sinowealth | Glorious Model O, Lamzu Maya X/Tachi, WLmouse Beast X, G-Wolves | `258A:2022`, `373E:001E`, `36A7:*` | confirmed (Model O, Maya X) |
| MCHOSE | A5 Pro Max, M7 Ultra, A7 V2, G7 | `2023:F013`, `5253:1020`, `3837:100B`, `A8A5:2255` | confirmed (A5 Pro Max, G7) |
| VAXEE | E1/XE-S и другие | `3057:*` | confirmed (E1) |
| NZXT | Lift Elite Wireless | `1E71:2101/2129` | documented/experimental |
| Keychron | Ultra-Link 8K, M5, Nape Pro | `3434:D028/D048/D026` | documented |
| ATK | V75X keyboard | `320F:5088/5055` | confirmed |
| Lofree | Hyzen | `388D:0025` | documented |
| Alienware | Pro Wireless Keyboard | `413C:211D` | confirmed |
| URX | Core75 | `36B0:3002` | confirmed |
| AM Infinity | Angry Miao 8K | `3151:5007` | documented |

Полные таблицы VID:PID и особенностей — в документах по семействам.

## Общие правила реализации

1. **Коллекцию выбирать по usage page/usage, а не по порядку.** У приёмника
   часто несколько vendor-коллекций; правильная отвечает на запрос, остальные
   молчат. Для Compx это `ff02:0002`, для Logitech — `ff00:0001/0002`,
   для HyperX Haste 2 — `ff00:0001`.
2. **Проверять эхо запроса.** Ответ должен совпадать по report id/команде;
   иначе это чужой отчёт (iCUE, G HUB, SteelSeries GG, ATK HUB).
3. **Не считать `0` зарядом.** Для большинства семейств `0`/все нули — это
   «мышь спит/выключена», а не пустая батарея.
4. **Спящее устройство не будить агрессивно.** Один запрос с таймаутом,
   затем backoff и сохранение последнего значения как stale.
5. **Проверять контрольные суммы**, если они есть (Compx: сумма 17 байт `0x55`).
6. **Не отправлять мутирующие команды.** Разрешены только идемпотентные
   status/battery запросы из этого каталога.
7. **hidapi и report id.** Первый байт буфера — report id. Для 64/65-байтных
   протоколов это `0x00`; запись `00 | payload`, а не `payload` без префикса.
8. **Несколько приёмников одного PID.** Идентифицировать приёмник по
   instance-части HID-пути, а не только по VID:PID.

## Фикстуры

Каталог [fixtures](fixtures/) содержит проверенные дампы/префиксы ответов с
указанием источника и того, является ли запись полным кадром. Новые фикстуры
добавляются только из реальных захватов; синтетические байты не маскируются
под аппаратные.

## Источники

- HaloBattery protocol notes: https://github.com/HeyOkay/HaloBattery/blob/main/docs/protocols.md
- OpenRazer: https://github.com/openrazer/openrazer
- Solaar (Logitech HID++): https://github.com/pwr-Solaar/Solaar
- HeadsetControl: https://github.com/Sapd/HeadsetControl
- rivalcfg: https://github.com/flozz/rivalcfg
- G-Helper (ASUS): https://github.com/seerge/g-helper
- ckb-next / OpenLinkHub (Corsair): https://github.com/ckb-next/ckb-next
- Lamzu battery: https://github.com/lavandiI/lamzu-battery
- ATK HUB / OpenMouse: https://hub.atk.pro/
- Keychron battery: https://github.com/csutcliff/keychron-battery-dkms
