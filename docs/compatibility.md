# Матрица совместимости

Статусы:

- **confirmed** — протокол подтверждён публичным источником на реальном устройстве; парсер WDM покрыт юнит-тестами.
- **documented** — есть публичная реализация, аппаратной проверки нет.
- **experimental** — формат выведен из одного захвата.
- **local** — проверено на оборудовании в этом репозитории.

Модули: `src/providers/manufacturers/*.rs`. Изменение заряда проверяется только на реальном устройстве; наличие строки в таблице не означает аппаратную проверку WDM.

Локально подтверждено: Compx-приёмник `3554:F53C` («2.4G Wireless Receiver») — 90 %, не заряжается; дочерний узел создан с `ReceiverChild { slot: 0 }` и `parent_receiver`. Bluetooth-адаптер на тестовой машине выключен, HID-коллекции клавиатуры/мыши отдают `ACCESS_DENIED`.

## Мыши и клавиатуры 2.4 GHz / USB

| Производитель / модель | VID:PID | Транспорт | Источник | Заряд | Зарядка | Статус |
|---|---|---|---|---|---|---|
| Compx / Pulsar X2, X2N, X2 CrazyLight | `3710:5406/3414/5502/3510/3524` | донгл, кабель | `ff02:0002`, `08 04` | да | да | confirmed |
| Compx 2.4G Wireless Receiver | `3554:F53C` | донгл | `ff02:0002`, `08 04` | да (90 %) | нет | **local** |
| VXE / ATK R1 Pro Max, X1 Pro, Fire X | `3554:F58A/F58C`, `373B:101A/101B/1273/1278/12A7` | донгл, кабель | `ff02:0002` | да | да | confirmed (R1 Pro Max) |
| Compx / LAMZU Atlantis, Thorn | `3554:F50D/F50F/F523/F520` | донгл, кабель | `ff02:0002` | да | да | confirmed |
| Compx / Zaopin Z2, Dark Project ME5 Pro | `3554:F526/F527/F5BC` | донгл, кабель | `ff02:0002` | да | да | documented |
| Compx / Redragon M916 Pro | `3554:F54C/F54E/F54F/F55F` | донгл | `ff02:0002` | да | да | experimental |
| Hitscan Hyperlight | `3770:0100/0200` | донгл | `ff02:0002` | да | да | documented |
| iRocks M31R | `14A5:C009/C010` | донгл | `ff02:0002` → `ff01:0000` | да | да | documented |
| Corsair Sabre v2 Pro | `1B1C:2B2A` | донгл, кабель | `ff02:0002` | да | да | documented |
| Logitech G502 X Plus, MX Master 3S и др. | `046D:*` (слоты 1–6) | Unifying/Bolt/Lightspeed | HID++ 2.0 `0x1004/0x1000/0x1001` | да | да | confirmed (Solaar) |
| Logitech MK710, старые устройства | `046D:*` | Nano | HID++ 1.0 `0x0D/0x07` | — | — | не реализовано |
| Razer DeathAdder V4 Pro, Viper V4 Pro, Basilisk | `1532:00BF/00E5/00E6/00E2/00E3` | HyperSpeed, кабель | `0x07/0x80`, `0x84` | да | да | confirmed (DeathAdder, Viper) |
| SteelSeries Aerox 3/5/9 | `1038:1838/1852/1858` | 2.4 GHz | `D2` | да | да | confirmed (Aerox 9) |
| SteelSeries Rival 3 Wireless | `1038:1830` | 2.4 GHz | `AA 01` | да | частично | experimental |
| ASUS ROG Gladius III, TUF | `0B05:*` | донгл, кабель | `12 07` | да | да | documented |
| ASUS ROG Harpe II Ace | `0B05:1AD0/1C69` | донгл, кабель | `12 07` (report 3) | да | да | confirmed |
| HyperX Pulsefire Haste 2 | `03F0:0D97/0F98` | 2.4 GHz | `50 02` → `51 02` | да | да | confirmed |
| Glorious Model O/O-/D/D- | `258A:2022/2023/2024/2025` | 2.4 GHz | feature `0x83` | да | да | confirmed |
| WLmouse Beast X / Max / Sword X | `36A7:A880/A887/A878/…` | 2.4 GHz, кабель | feature `0x83` | да | да | confirmed (Max) |
| LAMZU Maya X | `373E:001E/001C` | 8K донгл | feature `0x83` | да | да | confirmed |
| VAXEE E1, XE-S | `3057:*` | 4K донгл, кабель | `0E A5 0B/10` | да | да | confirmed (E1) |
| Keychron Ultra-Link 8K, M5, Nape Pro | `3434:D028/D048/D026` | донгл, кабель | `B3 06` | да | да | confirmed (M6) |
| ATK V75X | `320F:5088/5055` | донгл, кабель | `04` + `1A` | да | да | confirmed |
| NZXT Lift Elite | `1E71:2101/2129` | донгл, кабель | `4E 02 81 00 B0` | да | да | confirmed (CAM) |
| Alienware Pro Wireless Keyboard | `413C:211D` | 2.4 GHz | `0E A1` | да | да | confirmed |
| MCHOSE G7 | `A8A5:2255` | донгл, кабель | `00 55 30 A5 …` | да | да | confirmed |
| URX Core75 | `36B0:3002` | 2.4 GHz | VIA custom 7 | да | нет | confirmed |
| AM Infinity 8K | `3151:5007` | 2.4 GHz | `F7` poll → `05` | да | нет | documented |
| JBL Quantum 350/360/610/810 | `0ECB:206B/2115/205C/2069` | 2.4 GHz | feature `0x49` | да (шаг 5 %) | нет | documented |

## Гарнитуры

| Производитель / модель | VID:PID | Источник | Заряд | Зарядка | Статус |
|---|---|---|---|---|---|
| HyperX Cloud III Wireless | `03F0:05B7/0C9D` | `66 89`/`66 8A` | да | да | documented |
| HyperX Cloud II Wireless | `03F0:0696/018B` | `06 FF BB` | да | частично | documented |
| Corsair Void Elite, HS80, Virtuoso | `1B1C:0A55/0A69/0A40` | bragi/slipstream | да | да | documented, не реализовано |
| SteelSeries Arctis Nova/Pro | `1038:22A1/2244/12E0` | `B0` | да | да | documented, не реализовано |
| Razer BlackShark V2 Pro | `1532:0528/0555` | PA / `FF` | да | да | documented, не реализовано |
| JBL Quantum 910 | `0ECB:2088` | пассивный `0x08` | да | нет | confirmed, не реализовано (событийный) |

## Ограничения

- Локальная аппаратная проверка не проводилась; все статусы отражают публичные источники.
- Приёмник отдаёт данные только при активном устройстве; спящее устройство не считается `0 %` — сохраняется последнее значение как `is_stale`.
- Фирменное ПО (G HUB, Synapse, iCUE, GG, Armoury Crate) может занимать тот же канал; ответы фильтруются по эху команды, контрольным суммам и known-форматам.
- Для части семейств (Corsair, ASUS OMNI, Logitech HID++ 1.0, гарнитуры) реализации ещё нет — они описаны в `docs/providers/`.
