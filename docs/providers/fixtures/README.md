# Фикстуры протоколов

Дампы и префиксы, собранные из публичных описаний и захватов. Используются
для регрессионных тестов парсеров на этапе 6.

Правила:

- полный кадр помечается `# full`;
- известные только первые байты — `# prefix N`;
- синтетические/собранные вручную байты не выдаются за аппаратные;
- источник указывается в комментарии.

Файлы:

| Файл | Тип | Источник |
|---|---|---|
| `compx_request.hex` | full | Compx/Pulsar frame |
| `compx_response_35.hex` | full | Compx 35% |
| `steelseries_battery.hex` | prefix 2 | Aerox 3 capture `d2 14` |
| `razer_deathadder_v4_prefix.hex` | prefix 10 | DeathAdder V4 Pro reply |
| `hyperx_haste_request.hex` | prefix 2 | Pulsefire Haste 2 request |
| `mchose_g7_response.hex` | full | MCHOSE G7 46% reply |
| `atk_v75x_response.hex` | prefix 10 | ATK V75X 62% reply |
| `sinowealth_wlmouse_max.hex` | full | WLmouse Beast X Max 96% capture |
| `alienware_reply.hex` | prefix 4 | Alienware Pro 92% reply |

Полные 64/90-байтные кадры добавляются после аппаратного захвата; префиксы
нужны для проверки эха команды и позиций полей.
