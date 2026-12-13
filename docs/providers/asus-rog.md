# ASUS ROG / TUF

**Транспорт:** 2.4 GHz приёмник (ROG SpeedNova, OMNI), USB-кабель.
Протокол подсмотрен в G-Helper и подтверждён на части моделей.

## Базовая команда `12 07`

```text
request:  12 07 00 ...
response: 12 07 .. <level> .. <charging>
```

- level — byte 5: процент `0..100`; на старых моделях (Chakram, Keris)
  уровень `0..4` (дискретный);
- charging — byte 10: `0` без зарядки, `1` на зарядке;
- level `0` без зарядки = standby, а не пустая батарея;
- `ff aa` (команда неизвестна) и all-zero ответ — не уровень.

## Разные раскладки

| Устройство | Где отправлять | Кадр |
|---|---|---|
| Gladius III, TUF, кабель | vendor collection interface 0, report 0 | 65 байт `00 12 07 …` |
| Harpe II Ace/Extreme (receiver `0B05:1AD0`, cable `1C69`) | receiver collection `mi_02&col03`, report 3 | `03 12 07`, 64 байта |
| OMNI receiver `0B05:1ACE` | vendor collections interface 2 | см. ниже |

Harpe II Ace подтверждён: ответ
`03 12 07 00 00 35 02 14 fd 0e 00 00 …` = 53%, не заряжается.
Байты 8..9 похожи на напряжение (`0x0EFD` = 3837 мВ), но не используются.

## ROG OMNI receiver

Приёмник держит мышь и клавиатуру, список пар — `ff02:0001`, report 1:

```text
01 a0 00 00 ...        pair list с byte 5: по 4 байта на слот,
                       device PID little-endian, 0 завершает
```

- мышь: `ff01:0003`, report 3, `03 12 07`; ответ — `12 07` на байт позже
  (level byte 5, charging byte 10);
- клавиатура: `ff00:0002`, report 2, `02 12 01`;
  level byte 6, charging byte 9;
- Falchion-семейство: level byte 11, byte 6 — шкала `0..10`.

Устройства, которых нет в pair list, пропускать. Коллекции одного приёмника
сопоставлять по device instance в HID-пути, чтобы не смешать два приёмника.
`ff aa` — устройство спит/не знает команду; all-zero или `0` без зарядки —
standby, не уровень.

## Модели

| Модель | VID:PID | Статус |
|---|---|---|
| Gladius III Aimpoint и другие ROG/TUF | `0B05:1A72` и др. | documented |
| Harpe II Ace | `0B05:1AD0` (receiver), `1C69` (cable) | confirmed |
| Harpe II Extreme | тот же приёмник | untested |
| OMNI receiver | `0B05:1ACE` | confirmed (Harpe Ace Mini, Falchion RX, Keris II Ace, Azoth) |

## Сон и конкуренция

- Спящая клавиатура отвечает `ff aa` — показывать «нет данных», не `0%`.
- G-Helper/Armoury Crate могут работать параллельно; фильтровать ответы по
  эху `12 07`/`01 02`.
- Не отправлять настройки; только battery/status.

## Источники

- G-Helper: https://github.com/seerge/g-helper
- ckb-next (bragi/slipstream): https://github.com/ckb-next/ckb-next
- HaloBattery: https://github.com/HeyOkay/HaloBattery/blob/main/docs/protocols.md
