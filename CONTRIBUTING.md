# Участие в разработке bslco

Спасибо за интерес к проекту! Ниже — правила, которые помогают сохранять проект чистым и совместимым.

## Clean-room и внешний оракул

- `bslco` — независимая (clean-room) реализация. Код и тесты OneScript (C#) **не копируются** и не заимствуются; допустимо только изучение поведения и использование его корпуса `tests/*.os` как внешнего поведенческого оракула.
- Не добавляйте в репозиторий файлы корпуса OneScript и его фикстуры. Эталонные тесты подключают его через переменную окружения `BSLCO_REFERENCE_TESTS` и помечены `#[ignore]`.
- Дизайн-ограничение: в workspace нет внешних крейтов; `bsl-runtime` зависит только от `std`. Не добавляйте сторонние зависимости без предварительного обсуждения в issue.

## Окружение и проверка

Нужны Rust 1.101+ и Cargo; для AOT-тестов — LLVM/clang и линковщик (на Windows также MSVC x64 и Windows SDK 10).

```bash
cargo build -p bsl-runtime
cargo test --workspace
cargo build --release --workspace
```

При наличии корпуса OneScript:

```bash
export BSLCO_REFERENCE_TESTS=/path/to/OneScript/tests
cargo test -p bsl-cli --test parse_all -- --ignored --nocapture
for t in reference_m2 reference_m3 reference_m3b reference_m3b2 reference_m3b3 \
         reference_m3c1 reference_m3c2 reference_m3c3; do
  cargo test -p bsl-conformance --test "$t" -- --ignored --nocapture
done
cargo test -p bsl-llvm --test reference_m4b -- --ignored --nocapture
```

Требования к PR:

- `cargo test --workspace` проходит без предупреждений;
- изменения поведения, CLI или ограничений отражены в `CHANGELOG.md` (раздел `[Unreleased]`) и, если нужно, в `docs/architecture.md`/`README.md`;
- новые возможности и исправления покрыты тестами;
- соблюдайте стиль окружающего кода; не переформатируйте чужие участки без необходимости.

## Процесс

1. Создайте issue с описанием проблемы или предложения (шаблоны в `.github/ISSUE_TEMPLATE/`).
2. Сделайте форк и ветку от `main` (например, `fix/...` или `feat/...`).
3. Делайте небольшие осмысленные коммиты; приветствуются сообщения в стиле Conventional Commits (`feat(scope): ...`, `fix(scope): ...`, `docs: ...`).
4. Откройте pull request по шаблону; опишите мотивацию, изменения и способ проверки.

## Версионирование

Проект следует SemVer 2.0.0; правила, единый источник версии и релизный процесс описаны в [docs/versioning.md](docs/versioning.md). Записи для пользователей — в [CHANGELOG.md](CHANGELOG.md).

## Лицензия

Отправляя изменения, вы соглашаетесь лицензировать их на условиях MIT OR Apache-2.0 (см. `LICENSE-MIT` и `LICENSE-APACHE`). Участие регулируется [Кодексом поведения](CODE_OF_CONDUCT.md), вопросы безопасности — [SECURITY.md](SECURITY.md).
