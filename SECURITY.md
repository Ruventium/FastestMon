# Политика безопасности FastestMon

## Поддерживаемые версии

| Версия | Статус | Примечание |
|---|---|---|
| `1.x` (`main`) | Актуальная ветка | Активная поддержка, тесты и CI |
| `1.1.0` | Стабильный релиз | Актуальная опубликованная сборка (`Latest`) |
| `1.0.0` | Предыдущий релиз | Рекомендуется обновление до `1.1.0` |
| `< 1.0.0` | Не поддерживается | Предварительные тестовые сборки |

## Принципы безопасности приложения

- **Без внедрения в игры:** FastestMon не внедряет DLL в процессы игр, не перехватывает функции DirectX/Vulkan внутри процесса игры и не обходит античиты.
- **Системные пути для драйверов:** необязательные системные библиотеки (`ControlLib.dll`, `nvml.dll`, `atiadlxx.dll`, `PawnIOLib.dll`, `winhttp.dll`, библиотеки службы PresentMon) загружаются только из системных или установленных каталогов Windows с флагами поиска `LOAD_LIBRARY_SEARCH_SYSTEM32` либо из проверяемых путей Program Files, исключая подхват случайной DLL рядом с portable EXE.
- **Проверка встроенных компонентов:**
  - Консоль `PresentMon-2.6.1-x64.exe` загружается из официального выпуска Intel с закреплённым SHA-256 и перед каждым запуском сверяется по содержимому.
  - Модули ядра PawnIO (`IntelMSR.bin`, `AMDFamily17.bin`) проверяются по SHA-256 на каждом запуске CI.
  - Необязательный установщик PawnIO загружается с официального ресурса только при явном согласии пользователя и с проверкой SHA-256 и стандартным запросом UAC.
- **Сохранение пользовательских настроек и защиты Windows:** монитор не отключает UAC, Defender или службу планировщика; повреждённый `profiles.json` сохраняется в резервной копии вместо тихого сброса.
## Code Signing Policy

- Free and open-source software (MIT license) built transparently from public commits via GitHub Actions (`Windows CI`).
- **SignPath Foundation:** Official Windows Authenticode code signing builds, when enabled on release pipelines, follow the [SignPath Foundation](https://signpath.org/) open-source model: artifacts are built reproducibly on hosted GitHub Actions runners from reviewed commits in `Ruventium/FastestMon` and signed without exposing private keys in the repository.
- **Verification:** Unsigned builds (including `v1.0.0`) and signed builds always publish `SHA256SUMS.txt` alongside GitHub Release assets; verify installers and executables against `SHA256SUMS.txt` before execution.
- Binary artifacts never contain telemetry reporting, tracking SDKs, or game-process DLL injection.

## Как сообщить об уязвимости

Пожалуйста, не публикуйте детали потенциальных уязвимостей, эксплойты или необработанные отчёты в публичных комментариях.

1. Откройте приватное уведомление через вкладку **Security → Advisories → Report a vulnerability** в репозитории GitHub `https://github.com/Ruventium/FastestMon/security/advisories`.
2. Укажите версию FastestMon, версию Windows, сценарий воспроизведения и ожидаемое влияние.
3. Не прикладывайте личные файлы `profiles.json`, `profiles.bak`, нефильтрованные журналы или полные дампы с путями и именами приложений.

Подтверждённые проблемы исправляются в основной ветке перед публикацией следующей сборки.
