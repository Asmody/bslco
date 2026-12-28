# Вычислительные бенчмарки bslco vs OneScript (2026-12-28)

## Методика

- Стенд: ws207, Windows 11 (AMD64), Python 3.14.4. Release-сборки: OneScript (`C:/w/onescript/OneScript/src/oscript/bin/Release/net8.0/oscript.exe`) и bslco (`target/release/bslco.exe`); AOT-исполняемые файлы собраны командой `bslco build`.
- Внутренний тайминг скриптов: `ТекущаяУниверсальнаяДатаВМиллисекундах()`, целые миллисекунды; замер включает только нагрузку бенчмарка и исключает старт процесса и компиляцию/сборку AOT.
- Для каждого движка (OneScript, bslco VM `bslco run`, bslco AOT) выполняется 1 прогревочный прогон (его `result` также проверяется на `ok` и участвует в паритете) и медиана 5 измеренных прогонов из корня репозитория.
- Контроль результата: каждый движок печатает ровно одну ASCII-строку `BENCH <id> ms=<int> result=<token>`; токены `result` обязаны совпадать между движками и быть `ok`.
- Отношения — это отношение медиан времени (`AOT / VM` = время AOT / время VM, `VM / OneScript` = время VM / время OneScript и т.д.); значение меньше 1 означает, что числитель быстрее.
- Вывод OneScript декодируется как cp866, bslco VM и AOT — как UTF-8.
- Команда: `python benchmarks/run_benchmarks.py --oscript C:/w/onescript/OneScript/src/oscript/bin/Release/net8.0/oscript.exe --bslco target/release/bslco.exe --iters 5 --out docs/benchmarks/2026-12-28-review-fixes-compute-benchmarks.md`

## Результаты

| Бенчмарк | OneScript, мс | bslco VM, мс | bslco AOT, мс | AOT / VM | VM / OneScript | AOT / OneScript |
|---|---:|---:|---:|---:|---:|---:|
| `loops` | 2453 | 1547 | 151 | 0.10x | 0.63x | 0.06x |
| `decimal` | 273 | 181 | 78 | 0.43x | 0.66x | 0.29x |
| `strings` | 218 | 87 | 26 | 0.30x | 0.40x | 0.12x |
| `collections` | 116 | 65 | 33 | 0.51x | 0.56x | 0.28x |
| `calls` | 546 | 255 | 26 | 0.10x | 0.47x | 0.05x |
| `io` | 135 | 69 | 60 | 0.87x | 0.51x | 0.44x |
| **Итого (сумма медиан)** | **3741** | **2204** | **374** | **0.17x** | **0.59x** | **0.10x** |

Суммарное время сборки AOT (`bslco build`, 6 бенчмарков): **1399 мс** (1.40 с).

## Примечания

- AOT быстрее OneScript: `loops` (0.06x), `decimal` (0.29x), `strings` (0.12x), `collections` (0.28x), `calls` (0.05x), `io` (0.44x); на паритете: —; AOT медленнее OneScript: —.
- По сумме медиан: AOT/VM = 0.17x (AOT быстрее bslco VM: ускорение 5.89x, время AOT меньше на 83.0%), VM/OneScript = 0.59x (VM быстрее OneScript), AOT/OneScript = 0.10x (AOT быстрее OneScript).
- Наибольшее отношение к OneScript: у VM — `decimal` (0.66x), у AOT — `io` (0.44x); значение меньше 1 означает, что bslco быстрее OneScript.
- Константы нагрузок подбирались после первых замеров в допустимом окне OneScript 100–5000 мс: `loops` 5M→11M, `calls` 200k→1M, `decimal` 200k→1M, `strings` 200k→500k, `io` 2k→20k (итоговые константы — в `benchmarks/*.os`; `collections` — 50k, 116 мс OneScript).
- AOT-режим измеримо быстрее bslco VM и OneScript по сумме медиан; стоимость AOT-сборки в замерах не учитывается (см. суммарное время `bslco build`).
