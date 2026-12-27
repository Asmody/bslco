# Вычислительные бенчмарки bslco vs OneScript (2026-12-27)

## Методика

- Стенд: ws207, Windows 11 (AMD64), Python 3.14.4. Release-сборки: OneScript (`C:/w/onescript/OneScript/src/oscript/bin/Release/net8.0/oscript.exe`) и bslco (`target/release/bslco.exe`); AOT-исполняемые файлы собраны командой `bslco build`.
- Внутренний тайминг скриптов: `ТекущаяУниверсальнаяДатаВМиллисекундах()`, целые миллисекунды; замер включает только нагрузку бенчмарка и исключает старт процесса и компиляцию/сборку AOT.
- Для каждого движка (OneScript, bslco VM `bslco run`, bslco AOT) выполняется 1 прогревочный прогон и медиана 5 измеренных прогонов из корня репозитория.
- Контроль результата: каждый движок печатает ровно одну ASCII-строку `BENCH <id> ms=<int> result=<token>`; токены `result` обязаны совпадать между движками и быть `ok`.
- Отношения — это отношение медиан времени (`AOT / VM` = время AOT / время VM, `VM / OneScript` = время VM / время OneScript и т.д.); значение меньше 1 означает, что числитель быстрее.
- Вывод OneScript декодируется как cp866, bslco VM и AOT — как UTF-8.
- Команда: `python benchmarks/run_benchmarks.py --oscript C:/w/onescript/OneScript/src/oscript/bin/Release/net8.0/oscript.exe --bslco target/release/bslco.exe --iters 5 --out docs/benchmarks/2026-12-27-compute-benchmarks.md`

## Результаты

| Бенчмарк | OneScript, мс | bslco VM, мс | bslco AOT, мс | AOT / VM | VM / OneScript | AOT / OneScript |
|---|---:|---:|---:|---:|---:|---:|
| `loops` | 2448 | 3560 | 1582 | 0.44x | 1.45x | 0.65x |
| `decimal` | 277 | 448 | 281 | 0.63x | 1.62x | 1.01x |
| `strings` | 217 | 1121 | 984 | 0.88x | 5.17x | 4.53x |
| `collections` | 117 | 5569 | 6682 | 1.20x | 47.60x | 57.11x |
| `calls` | 546 | 850 | 167 | 0.20x | 1.56x | 0.31x |
| `io` | 138 | 992 | 1002 | 1.01x | 7.19x | 7.26x |
| **Итого (сумма медиан)** | **3743** | **12540** | **10698** | **0.85x** | **3.35x** | **2.86x** |

Суммарное время сборки AOT (`bslco build`, 6 бенчмарков): **1531 мс** (1.53 с).
