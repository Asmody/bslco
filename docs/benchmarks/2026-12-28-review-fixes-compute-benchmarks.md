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
| `loops` | 2454 | 1549 | 156 | 0.10x | 0.63x | 0.06x |
| `decimal` | 289 | 183 | 98 | 0.54x | 0.63x | 0.34x |
| `strings` | 221 | 84 | 24 | 0.29x | 0.38x | 0.11x |
| `collections` | 117 | 61 | 32 | 0.52x | 0.52x | 0.27x |
| `calls` | 546 | 254 | 26 | 0.10x | 0.47x | 0.05x |
| `io` | 137 | 68 | 60 | 0.88x | 0.50x | 0.44x |
| **Итого (сумма медиан)** | **3764** | **2199** | **396** | **0.18x** | **0.58x** | **0.11x** |

Суммарное время сборки AOT (`bslco build`, 6 бенчмарков): **1448 мс** (1.45 с).

## Примечания

- AOT быстрее OneScript: `loops` (0.06x), `decimal` (0.34x), `strings` (0.11x), `collections` (0.27x), `calls` (0.05x), `io` (0.44x); на паритете: —; AOT медленнее OneScript: —.
- По сумме медиан: AOT/VM = 0.18x (AOT быстрее bslco VM: ускорение 5.55x, время AOT меньше на 82.0%), VM/OneScript = 0.58x (VM быстрее OneScript), AOT/OneScript = 0.11x (AOT быстрее OneScript).
- Наибольшее отношение к OneScript: у VM — `decimal` (0.63x), у AOT — `io` (0.44x); значение меньше 1 означает, что bslco быстрее OneScript.
- Константы нагрузок подбирались после первых замеров в допустимом окне OneScript 100–5000 мс: `loops` 5M→11M, `calls` 200k→1M, `decimal` 200k→1M, `strings` 200k→500k, `io` 2k→20k (итоговые константы — в `benchmarks/*.os`; `collections` — 50k, 117 мс OneScript).
- AOT-режим измеримо быстрее bslco VM и OneScript по сумме медиан; стоимость AOT-сборки в замерах не учитывается (см. суммарное время `bslco build`).
