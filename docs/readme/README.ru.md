<div align="center">

<img src="https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/docs/media/readme-header/en.png" alt="OxideTerm — высокопроизводительный эмулятор терминала и нативный SSH-клиент." width="920">

---

[![Последний релиз](https://img.shields.io/github/v/release/AnalyseDeCircuit/oxideterm?label=release)](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest)
[![Платформы](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue)](#install)
[![Лицензия](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE)
[![Сообщество LINUX DO](https://img.shields.io/badge/LINUX-DO-FFB003.svg)](https://linux.do/)
[![WeChat](https://img.shields.io/badge/WeChat-Join-07C160?logo=wechat&logoColor=white)](https://github.com/AnalyseDeCircuit/oxideterm/issues/752)
[![OxideTerm Mobile](https://img.shields.io/badge/OxideTerm%20Mobile-iOS%20%26%20Android-E26722?logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZmlsbD0iI2ZmZmZmZiIgZD0iTTguNSAyaDdsMS44IDEuOC00LjEgNC4xSDkuOEw2LjIgNC4zIDguNSAyem0xMC4yIDMuMkwyMC41IDd2OC41bC00LjItMi40VjguNWwyLjQtMy4zek0zLjUgOC41bDQuMiAyLjR2NC42bC0yLjQgMy4zTDMuNSAxN1Y4LjV6bTE0LjMgMTEuMkwxNS41IDIyaC03bC0xLjgtMS44IDQuMS00LjFoMy40bDMuNiAzLjZ6Ii8%2BPC9zdmc%2B)](https://github.com/AnalyseDeCircuit/OxideTerm-mobile)
[![Звёзды](https://img.shields.io/github/stars/AnalyseDeCircuit/oxideterm?style=social)](https://github.com/AnalyseDeCircuit/oxideterm/stargazers)

[**Скачать**](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest) ·
[**Документация**](https://oxideterm.app) ·
[**История изменений**](.github/release-notes/stable-changelog.md) ·
[**FAQ**](#faq) ·
[**Сообщить о проблеме**](https://github.com/AnalyseDeCircuit/oxideterm/issues)

[English](README.md) | [简体中文](docs/readme/README.zh-Hans.md) | [繁體中文](docs/readme/README.zh-Hant.md) | [日本語](docs/readme/README.ja.md) | [한국어](docs/readme/README.ko.md) | [Français](docs/readme/README.fr.md) | [Deutsch](docs/readme/README.de.md) | [Español](docs/readme/README.es.md) | [Italiano](docs/readme/README.it.md) | [Português](docs/readme/README.pt-BR.md) | [Tiếng Việt](docs/readme/README.vi.md) | [Bahasa Indonesia](docs/readme/README.id.md) | [Türkçe](docs/readme/README.tr.md)

<img src="https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/docs/screenshots/dashboard.png" alt="Панель топологии подключений со статистикой локального пула и активными узлами SSH, Mosh и RDP" width="920">

</div>

---

## Что такое OxideTerm

OxideTerm — бесплатный нативный SSH-клиент с открытым исходным кодом для macOS, Windows и Linux. Для работы с сервером обычно нужно несколько приложений: PuTTY или Xshell для терминала, WinSCP для файлов, VS Code для правки конфигурации и ещё что-нибудь для мониторинга нагрузки. Приходится постоянно переключаться, а приложения занимают немало памяти. OxideTerm объединяет всё в одном окне. Подключитесь к серверу — и под рукой будут терминалы, файлы, проброс Port, редактор кода и мониторинг хоста, а при необходимости — ИИ-ассистент. Интерфейс отрисовывается на GPU, потребление памяти в простое остаётся ниже 100 МБ, а запуск, переключение и прокрутка работают быстро.

## Почему OxideTerm

- **Перенесите свои хосты.** Импортируйте их из `~/.ssh/config` или из SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell и XTerminal. Перед сохранением можно всё проверить.
- **Работает на разных платформах и с разными подключениями.** macOS, Windows и Linux (x64, ARM64, RISC-V, LoongArch64), а также [iOS и Android](https://github.com/AnalyseDeCircuit/OxideTerm-mobile). SSH, SFTP, RDP/VNC/SPICE, Mosh, Eternal Terminal, Docker, последовательные подключения, Telnet и BLE — от старых серверов OpenSSH до постквантового KEX и SM2/SM3/SM4 (GMSSL).
- **Активная разработка и регулярные обновления.**
- **Низкое потребление памяти.** Отрисовка на GPU с помощью [GPUI](https://gpui.rs/) — фреймворка, на котором построен Zed. Без Electron, WebView и сборщика мусора. В простое — около 81 МБ на macOS и 24 МБ на Windows, со сжатием истории вывода.
- **Настройте под себя.** Отдельные темы приложения и терминала, встроенный редактор тем, эффект матового стекла, изображения и видео на фоне, до 16 панелей в одной вкладке.
- **Автономная работа, ИИ — по желанию.** Один переключатель или флаг `--offline` отключает проверку обновлений, запросы истории версий и каталога плагинов. Локальные подключения и подключения внутри сети продолжают работать, поэтому приложение подходит для изолированных сетей. ИИ выключен, пока вы его не включите. Учётная запись не нужна, телеметрии нет в любом режиме.
- **Поддержка агентов для разработки.** Claude Code и Codex подключаются по ACP, другие CLI агентов запускаются одним нажатием. Через MCP агенты могут читать открытые терминалы и подключаться к хостам — выданные разрешения можно отозвать. Также доступны навыки `SKILL.md` и встроенная удалённая IDE.

<details>
<summary><b>Потребление памяти в сравнении с OxideTerm 1.x</b></summary>

Потребление памяти в простое до и после перехода с Tauri (1.x) на нативный GPUI (2.0). Для версии 1.x учтены процессы WebView.

| Платформа | 1.x (Tauri) | 2.0 (нативная версия) | Снижение |
|---|---:|---:|---:|
| macOS | 318.7 МБ | 81.3 МБ | 74% |
| Windows | 182.4 МБ | 23.5 МБ | 87% |

![Потребление памяти OxideTerm 1.x и 2.0 в простое в системных мониторах процессов](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/docs/screenshots/oxideterm-memory-comparison.png)

</details>

<details>
<summary><b>Объём хранения истории вывода в сравнении с xterm.js (оценка)</b></summary>

Для 20 терминалов с миллионом строк в каждом история вывода заняла бы **3.28 ГиБ** в OxideTerm против **26.82 ГиБ** в xterm.js — на **87.8% меньше**.

![Оценка объёма для 20 миллионов строк: 26.82 ГиБ в xterm.js и 3.28 ГиБ в OxideTerm, снижение на 87.8%.](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/docs/screenshots/oxideterm-scrollback-comparison.png)

- **xterm.js 6.0.0** · [три 32-битных целых числа на ячейку](https://github.com/xtermjs/xterm.js/blob/6.0.0/src/common/buffer/BufferLine.ts#L18-L61) · `120 × 3 × 4 = 1,440 B`
- **OxideTerm 2.5.3** · [56 байт заголовка строки](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/grid/row.rs#L14-L34) + [120 байт текста](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/term/cell/history.rs#L321-L335) · `56 + 120 = 176 B`

Оценка рассчитана для 64-битной системы и 120 столбцов, заполненных символами ASCII со стандартным оформлением, без повторяющихся символов в конце строк. Она не учитывает накладные расходы объектов JavaScript, резервную ёмкость, накладные расходы распределителя памяти и ресурсы отрисовки. Unicode и оформление могут изменить результат.

</details>

---

## Скриншоты

На скриншотах показаны демонстрационные подключения, прослушиваемые Port, файлы и содержимое редактора.

### Начальный экран

Возобновите сохранённое подключение, откройте локальный терминал или импортируйте подключения с начального экрана.

![Начальный экран OxideTerm с сохранёнными подключениями и быстрыми действиями](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/docs/screenshots/welcome.png)

### Смешанное рабочее пространство

SSH-терминал, локальный терминал, заметки Markdown и SFTP в одной вкладке. Размещайте страницы разных серверов и своего компьютера в рабочем пространстве — до 16 панелей.

![Рабочее пространство из четырёх панелей: SSH, локальный терминал, заметки и SFTP](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/docs/screenshots/mixed-workspace.png)

### Менеджер подключений

Объединяйте сохранённые подключения в группы и импортируйте их из конфигурации SSH или других клиентов.

![Менеджер подключений с демонстрационными подключениями, объединёнными в группы](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/docs/screenshots/session-manager.png)

### Терминал

Сессия SSH. На боковой панели доступны инструменты сервера: дополнительные терминалы, SFTP, IDE и проброс Port.

![SSH-терминал с цветным выводом и действиями подключения на боковой панели](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/docs/screenshots/terminal/SSHTERMINAL.png)

### Файлы

Локальные и удалённые папки рядом, очередь передач — внизу.

![Двухпанельный файловый менеджер SFTP с очередью передач](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/docs/screenshots/sftp/sftp.png)

### IDE

Откройте удалённый проект и редактируйте его файлы во вкладках.

![Удалённый проект во встроенной IDE](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/docs/screenshots/miniIDE/miniide.png)

### Проброс Port

OxideTerm показывает список Port, прослушиваемых на сервере. Настройте проброс любого из них одним нажатием или используйте готовые настройки для инструментов вроде Jupyter.

![Страница проброса Port с готовыми настройками и списком прослушиваемых Port на сервере](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/docs/screenshots/PORTFORWARD/PORTFORWARD.png)

### Удалённый рабочий стол

Откройте рабочий стол RDP во вкладке рабочего пространства. Настройки размера экрана и переподключения находятся внизу.

![Рабочий стол RDP внутри рабочего пространства OxideTerm](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/docs/screenshots/rdp-desktop.png)

### Менеджер плагинов

Управляйте установленными плагинами и просматривайте каталог.

![Менеджер плагинов с установленными плагинами и фильтрами по категориям](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/docs/screenshots/plugin-manager.png)

### Облачная синхронизация

Проверяйте состояние и историю зашифрованной синхронизации на собственной инфраструктуре.

![Обзор Oxide Cloud Sync с демонстрационными сведениями о версии и последними действиями](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/docs/screenshots/cloud-sync.png)

<details>
<summary><b>Посмотрите, как редактировать файл в контейнере Docker</b></summary>

![Редактирование и сохранение файла в контейнере Docker через OxideTerm](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/docs/media/container-file-edit.gif)

</details>

---

## Возможности

Компоненты с пометкой *(плагин)* устанавливаются из каталога плагинов в приложении.

### Рабочее пространство

- Менеджер подключений с поиском, сортировкой, группировкой, импортом и экспортом сохранённых подключений; вложенные группы, теги, цвета, значки и заметки
- Импорт из `~/.ssh/config`, включая блоки `Match`, цепочки `ProxyJump` и `RemoteCommand`, с поддержанием актуальности импортированных хостов
- Импорт из SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell и XTerminal (SSH) с предварительным просмотром перед сохранением
- Фильтры вкладок: все вкладки, общие страницы, локальные терминалы или отдельный сервер; скрытые сессии продолжают работать
- До 16 панелей в одной вкладке: терминалы, SFTP, IDE, проброс Port, заметки, настройки и удалённые рабочие столы
- Отдельные окна: переносите вкладку в собственное окно и обратно без разрыва сессий
- Объединение 2–16 открытых терминалов в одну сетку без переподключения
- Палитра команд для действий и сохранённых подключений; режим Zen, чтобы сосредоточиться на одной странице
- Сохранённые профили локального терминала с отдельными Shell, начальной папкой и значком
- Восстановление рабочего пространства, размера окна, полноэкранного режима и расположения на мониторах при запуске

### Терминал

- Автоматическое определение локальных Shell: Unix, командная строка Windows, Windows PowerShell, PowerShell Core, Git Bash и Nushell
- Панели с перетаскиваемыми разделителями; новая локальная панель открывается в той же рабочей папке
- Поиск с регулярными выражениями, учётом регистра и многострочными запросами; параметры сохраняются отдельно для каждой панели
- Интеграция с Shell для Bash, Zsh, Fish, Nushell и PowerShell: отслеживание рабочей папки, кодов завершения и меток команд; установка на удалённые серверы из приложения
- Сворачивание вывода завершённых команд с сохранением статуса завершения
- Нижняя строка команд с многострочным вводом, историей, встроенным и пользовательским автодополнением и быстрыми командами
- Подсказки по истории с нечётким поиском; по желанию — отдельная история для каждого подключения, сохраняемая после перезапуска
- Режим Free Type Mode для редактирования текущей команды мышью
- Редактирование многострочной вставки перед отправкой, с отменой изменений и удалением маркеров блоков кода
- Триггеры, которые отслеживают текст или регулярные выражения в выводе, а затем отправляют ввод, выполняют быструю команду, запускают программу или превращают совпадение в действие по нажатию
- Семантическая подсветка неоформленного вывода: ошибок, состояний Git, прав доступа, адресов и дат; подсветка по ключевым словам и регулярным выражениям
- URL и пути к файлам с переходом по нажатию, временные метки строк с точностью до миллисекунд и индикаторы непрочитанного вывода на вкладках
- Графика Sixel и Kitty, включая анимации Kitty
- Нативный режим управления `tmux -CC` с раскладками панелей и перетаскиваемыми разделителями
- Группы синхронного ввода для отправки текста в несколько терминалов; отправка текста или шестнадцатеричных данных с настройкой темпа, интервалов и повторов
- Быстрые команды с группами, закреплением, текстовыми и секретными параметрами, параметрами выбора и правилами отображения для хостов
- [Журналы сессий](docs/user-guide/en/desktop.md#session-logs), обновляемые в процессе работы: шаблоны имён файлов, ограничения размера и срока хранения, сохранение кодов ANSI по желанию
- Записи `.cast` со встроенным проигрывателем
- Копирование, вырезание и вставка с учётом выделения в Vim, Neovim и Emacs — локально и в поддерживаемых сессиях SSH
- Отдельные последовательности Backspace и Delete и кодировки текста для каждого подключения

### Подключения

- Вход по SSH с паролем, Private Key, сертификатом OpenSSH, управляемым Key, SSH-агентом, запросами keyboard-interactive или Kerberos
- Автоматическое обнаружение SSH-агента или собственный адрес агента (`SSH_AUTH_SOCK` в macOS и Linux, `\\.\pipe\openssh-ssh-agent` в Windows), поддержка Agent Forwarding
- Key Ed25519, RSA и ECDSA, шифры ChaCha20-Poly1305 и AES-GCM, настройка порядка алгоритмов и режим совместимости со старыми серверами
- Генерация и подстановка кодов TOTP при появлении соответствующего запроса проверки — на сервере или любом промежуточном хосте
- Аппаратные Key FIDO (`ed25519-sk`, `ecdsa-sk`) с запросами PIN и касания *(плагин)*
- Цепочки промежуточных хостов с отдельной аутентификацией на каждом узле, вышестоящие Proxy HTTP CONNECT и SOCKS5, поддержка ProxyCommand
- Переподключение в пределах периода восстановления Grace Period: восстановление проброса Port, возобновление передач и повторное открытие файлов редактора на новом подключении
- Одно общее подключение к серверу или отдельная аутентификация для каждого нового терминала
- Проброс X11 в доверенном или недоверенном режиме
- Временные подключения без сохранения; ссылки `ssh://`, `telnet://`, `mosh://`, `rdp://` и `vnc://`, открываемые в приложении
- Mosh с адаптивным прогнозированием локального эха *(плагин)*
- Eternal Terminal (ET): начальное подключение по SSH, сохранение сессий при смене сети, промежуточные хосты и локальный/обратный проброс Port *(плагин)*
- Telnet с согласованием параметров, маршрутизацией через Proxy и настройкой окончаний строк
- Последовательные Port с настройкой скорости, битов данных, чётности, стоповых битов и управления потоком; шестнадцатеричный ввод и вывод; управление Break, DTR и RTS
- Терминалы Bluetooth LE через Nordic UART Service или пользовательские характеристики GATT

### Файлы и передачи

- Двухпанельный файловый менеджер для локальных и удалённых файлов: избранное, автодополнение путей, список или дерево
- Парные закладки локальных и удалённых папок, сохраняемые для каждого подключения
- Очередь с параллельными передачами, ограничением скорости, оценкой оставшегося времени, паузой, возобновлением и повтором; прерванные передачи SFTP восстанавливаются после перезапуска в состоянии паузы
- При конфликте — перезаписать, пропустить или переименовать один файл или все файлы
- SFTP с автоматическим переходом на SCP для хостов без подсистемы SFTP
- Отдельные подключения SFTP и передача между серверами через приложение
- FTP и явный FTPS
- Загрузка файлов в текущую папку SSH-терминала перетаскиванием
- `trz`/`tsz` (trzsz) и `rz`/`sz` (ZMODEM) в удалённой Shell; XMODEM, YMODEM и ZMODEM при последовательном подключении
- Предварительный просмотр текста, кода, Markdown, изображений, аудио, видео, шестнадцатеричных данных и шрифтов
- Просмотр PDF, SQLite, сертификатов и двоичных файлов *(плагин)*
- Переход из терминала в ту же папку в SFTP и открытие папки SFTP в терминале

### Редактор и IDE

- Удалённая IDE через SFTP, обычные команды Shell или удалённый агент с индексацией символов, автодополнением и отслеживанием файлов
- Преобразование простаивающего терминала в IDE с тем же пользователем, контейнером и папкой
- Вкладки, дерево проекта с множественным выделением, поиск по проекту, поиск и замена с регулярными выражениями и группами захвата
- Файлы до 100 МиБ с сохранением кодировки, BOM и окончаний строк
- Безопасное сохранение с обработкой конфликтов и необязательным автосохранением при переключении вкладок
- Восстановление открытых файлов и несохранённых изменений после перезапуска
- Панели Git: ветки, рабочие деревья, индекс, история, число опережающих и отстающих коммитов, состояние слияния или rebase
- Обнаружение и запуск задач проекта
- Встроенная подсветка синтаксиса для 15 языков и ещё более 20 языков через плагины *(плагин)*
- Предварительный просмотр Markdown с таблицами, формулами и сносками

### Проброс Port и сеть

- Локальный, удалённый и динамический проброс (SOCKS5) с сохранёнными правилами, которые могут запускаться при подключении
- Обнаружение прослушиваемых Port на сервере и настройка проброса одним нажатием
- Отдельные SSH-туннели без терминала, при необходимости — с запуском вместе с приложением
- Восстановление проброса после переподключения; остановленные вами правила остаются остановленными
- Общие настройки Proxy и использование доверенных системных сертификатов, включая корпоративные центры сертификации, для сетевых запросов приложения
- Просмотр топологии подключений и оперативная отладка сокетов

### Удалённый рабочий стол

- RDP и VNC: клавиатура, мышь, буфер обмена, масштабирование и переподключение *(плагин)*
- RDP на нескольких мониторах с профилями качества сети *(плагин)*
- VNC через VeNCrypt TLS *(плагин)*
- RDP и VNC через промежуточные SSH-хосты *(плагин)*
- Приложения WSLg во встроенном окне просмотра (Windows)

### Инструменты хоста

- Работа на локальном компьютере и любом SSH-сервере
- CPU, память, подкачка, диски, сеть, нагрузка и задержка с графиками изменений
- Процессы (сигналы, остановка и продолжение, приоритет nice), службы (systemd, launchd, BSD и Windows), запланированные задачи и пакеты, включая обновление и удаление через winget в Windows
- Журналы с готовыми настройками и отслеживанием новых записей, прослушиваемые Port с подсказками о доступности извне, файловые системы с предупреждениями о нехватке места
- Контейнеры Docker: состояние, Port, запуск, остановка, перезапуск и журналы
- Мониторинг GPU и NPU: NVIDIA, AMD ROCm, Hygon DCU, Huawei Ascend, Intel XPU, Moore Threads MUSA и Cambricon
- Сессии Tmux, Zellij и Herdr: подключение, создание, разделение и переименование
- Панели пула и матрицы подключений, задержка SSH на панели инструментов терминала

### ИИ OxideSens

- OpenAI (включая Responses API), Anthropic, Gemini, DeepSeek, xAI Grok, Xiaomi MiMo, Ollama и любые совместимые с OpenAI сервисы, с настройкой глубины рассуждений
- Контекст из выбранных терминалов, файлов и настроек; инструменты для выполнения команд, управления интерактивными программами, редактирования файлов и передачи данных
- Режимы только для чтения, стандартный и без подтверждений; разрешения по категориям инструментов, правила выполнения команд и дополнительная проверка команд, связанных с удалением данных или учётными данными
- Вложения изображений, ветвление диалогов, редактирование сообщений и очередь дополнительных запросов
- Субагенты для параллельной работы, фоновые задачи и возобновление задач после прерывания
- Codex и Claude Code через ACP; средства запуска OpenCode, Antigravity, Cursor, Grok Build, GitHub Copilot CLI, Qwen Code и Kimi CLI *(плагин)*
- Серверы MCP через stdio, Streamable HTTP или устаревший SSE
- External MCP Control: редакторы и другие ИИ-инструменты могут использовать сохранённые подключения через OxideTerm; разрешения выдаются по группам инструментов и могут быть отозваны
- [Навыки агентов](docs/agent-skills.md) (`SKILL.md`) с автодополнением `/skill-name`
- База знаний из заметок Markdown с поиском по ключевым словам BM25 и векторным поиском HNSW, токенизацией CJK и диаграммами Mermaid в предварительном просмотре

### Безопасность

- Блокировка приложения через Touch ID (macOS) или Windows Hello (Windows) без остановки подключений
- Подстановка сохранённых паролей sudo и su по запросу: для локального компьютера, одного подключения или шаблона хостов; необязательный TOTP для двухэтапных запросов
- Аудит операций с фильтрами, ограничением срока хранения и экспортом в JSON или CSV
- Зашифрованные записи сессий с воспроизведением, перемоткой и настройкой скорости
- Проверка разрешений перед активацией любого плагина

### Синхронизация и резервное копирование

- Облачная синхронизация через WebDAV, S3-совместимое хранилище (включая Alibaba Cloud OSS), репозиторий Git, GitHub Gist, Dropbox, OneDrive, Google Drive или HTTP JSON
- Выбор синхронизируемых данных, объединение изменений с нескольких устройств и ручное разрешение каждого конфликта
- Резервные копии для отката и восстановление после прерванной синхронизации
- Зашифрованные пакеты `.oxide` с подключениями, правилами проброса, настройками, быстрыми командами и Key; при импорте — пропуск, переименование, замена или объединение
- Портативный режим: запуск из папки с собственным зашифрованным хранилищем Key
- Обновления из приложения по стабильному или бета-каналу

### Персонализация

- Светлое, тёмное или системное оформление; отдельные темы приложения и терминала, редактор тем
- Фоновые изображения, анимации и видео; генерируемые эффекты тумана, частиц, метеоров и водяных бликов; дополнительные медиапакеты *(плагин)*
- Прозрачность окна и оформление углов
- Наборы шрифтов с отдельными шрифтами CJK, лигатурами и начертаниями; отдельные настройки шрифтов редактора
- Масштаб интерфейса, вид курсора, отступы и настройки анимации
- Настраиваемые горячие клавиши и настройки с поиском и изменяемым порядком
- 13 языков интерфейса, ввод через IME и двунаправленный текст

### Плагины

| Тип | Как работает | К чему имеет доступ |
|---|---|---|
| **Manifest** | Декларативное расширение | Ни к чему; код не выполняется |
| **WASM** | Wasmtime/WASI или вспомогательный процесс | Только к явно предоставленным возможностям хоста |
| **Process** | Обычный локальный процесс | Ко всему, что доступно локальной программе; ОС не изолирует его в песочнице |

Устанавливайте плагины Process только из доверенных источников. Плагины для OxideTerm 1.x могут по-прежнему отображаться в списке, но версия 2.x их не запускает.

### Инструмент командной строки

Установите команду `oxideterm` в разделе **Настройки → Основные → CLI Companion**. Она использует общую конфигурацию приложения: можно проверять настройки, работать с ними в скриптах, создавать резервные копии без открытия окна или открывать новую вкладку из любой Shell. Команды, которые вносят изменения, показывают план с `--dry-run`, применяют изменения только с `--yes` и сохраняют резервную копию для отката.

```bash
oxideterm terminal --cwd ~/project
oxideterm doctor --strict
oxideterm connections search prod
oxideterm forwards list --format json
oxideterm oxide export ./profile.oxide --connection prod --password-stdin
```

Автодополнение доступно для Bash, Zsh, Fish, PowerShell и Elvish. Все команды перечислены в [руководстве по CLI](docs/user-guide/en/cli.md).

---

<a id="install"></a>

## Установка

Скачайте OxideTerm со страницы [последнего релиза](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest).

| ОС | x64 | ARM64 |
|---|---|---|
| **macOS** | DMG (Intel) | DMG (Apple Silicon) |
| **Windows** | Установщик (`.exe`) · Портативная версия (`.zip`) | Установщик (`.exe`) · Портативная версия (`.zip`) |
| **Linux** | AppImage · `.deb` · `.rpm` | AppImage · `.deb` · `.rpm` |

На странице релиза также доступны портативные архивы, подписи и файл `sha256sums.txt` для проверки загруженных файлов.

### macOS

```bash
brew install --cask oxideterm
```

### Windows

```powershell
# Winget
winget install AnalyseDeCircuit.OxideTerm

# Scoop
scoop bucket add extras
scoop install oxideterm
```

Если при ручном запуске установщика `.exe` SmartScreen покажет предупреждение, выберите **Подробнее → Выполнить в любом случае**.

### Linux

```bash
# AppImage
chmod +x OxideTerm_*_linux_*.AppImage && ./OxideTerm_*_linux_*.AppImage

# Debian / Ubuntu
sudo apt install ./OxideTerm_*_linux_*.deb

# Fedora / RHEL-compatible
sudo dnf install ./OxideTerm_*_linux_*.rpm

# Arch Linux (AUR)
yay -S oxideterm-bin

# Nix; updates are managed by Nix
nix run github:AnalyseDeCircuit/oxideterm
```

### Если окно не отрисовывается

Задайте переменную окружения `OXIDETERM_RENDER_PROFILE=compatibility` и запустите OxideTerm снова.

### Первые шаги

1. Откройте **Менеджер подключений** и добавьте сервер или импортируйте хосты из `~/.ssh/config`.
2. Подключитесь, чтобы открыть терминал.
3. Для того же сервера откройте SFTP, проброс Port или IDE.
4. Чтобы использовать OxideSens, добавьте ИИ-провайдера в **Настройках**.

Остальные возможности описаны в [документации](https://oxideterm.app). Инструкции по самостоятельной сборке — в разделе [Сборка из исходников](#build-from-source).

---

## Конфиденциальность и безопасность

- Сохранённые пароли и Key хранятся в системном хранилище учётных данных (macOS Keychain, Диспетчер учётных данных Windows или libsecret в Linux). Key ИИ-провайдеров не попадают в журналы приложения.
- Области памяти с секретными данными обнуляются при освобождении.
- Доверие к Key хоста устанавливается при первом использовании, затем он проверяется по `~/.ssh/known_hosts`. Изменённый Key отклоняется.
- Перед отправкой текста ИИ-провайдеру учётные данные скрываются.
- Запись сессий по умолчанию выключена. Записи шифруются на вашем устройстве, не включаются в облачную синхронизацию и не сохраняют вводимый вами текст.
- Раздел «Уведомления и аудит» по умолчанию выключен. После включения данные остаются на вашем устройстве, конфиденциальные сведения шифруются; фиксируются только события внутри OxideTerm.
- Пакеты `.oxide` шифруются с помощью ChaCha20-Poly1305; Key формируется с помощью Argon2id (256 МБ памяти, 4 итерации).

---

## FAQ

- **Нужны ли для OxideTerm учётная запись, телеметрия или ИИ?**
  Нет. В приложении нет системы учётных записей и телеметрии. ИИ OxideSens по умолчанию выключен. Для изолированных сетей используйте `--offline` или включите автономный режим в настройках: это отключит проверку обновлений, запросы истории релизов и каталога плагинов.
- **Как хранятся пароли и Private Key?**
  Учётные данные сохраняются в системном хранилище (macOS Keychain, Диспетчер учётных данных Windows или libsecret в Linux), а области памяти с секретными данными обнуляются при освобождении. В обычных файлах настроек хранятся только неконфиденциальные метаданные и безопасные ссылки.
- **Можно ли импортировать существующие хосты?**
  Да. Доступен импорт из `~/.ssh/config`, SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell, XTerminal, PuTTY и пакетов `.oxide`, с предварительным просмотром перед сохранением.
- **Что делать, если с моей видеокартой окно пустое или не отрисовывается?**
  Запустите OxideTerm с `OXIDETERM_RENDER_PROFILE=compatibility` и откройте [руководство по устранению неполадок](docs/user-guide/en/troubleshooting.md): в нём есть рекомендации по GPU, Wayland/X11 и настройке IME.
- **Где найти справку по CLI, API плагинов и MCP?**
  См. [справочник CLI](docs/user-guide/en/cli.md), [руководство по разработке плагинов и API](docs/user-guide/en/plugin-development.md), [руководство по ИИ и MCP](docs/user-guide/en/ai-and-mcp.md) и полное [руководство пользователя](docs/user-guide/en/README.md).

---

<a id="build-from-source"></a>

## Сборка из исходников

Потребуются Rust (rustup установит версию инструментария, закреплённую в `rust-toolchain.toml`) и графическая среда, в которой может работать GPUI.

```bash
# Run the app
cargo run

# Build the oxideterm CLI
./scripts/build/build-cli.sh

# Build the optional Linux remote agent
./scripts/build/build-agent.sh
```

С Nix используйте `nix build .#oxideterm`, `nix run .#oxideterm` или `nix develop`. Собранный CLI размещается в `crates/app/oxideterm-gpui-app/resources/cli-bin/<target-triple>/oxideterm`.

### Как всё устроено

В настольной версии интерфейс, сессии терминала и SSH работают в одном процессе Rust; необязательный удалённый агент и платформенные вспомогательные программы — в отдельных процессах. Вывод PTY или SSH проходит через эмулятор терминала и поступает на общий холст GPUI. Браузерная версия использует тот же эмулятор, холст и каркас рабочего пространства, но собственные транспортные механизмы.

`NodeRouter` выдаёт подключения из `SshConnectionRegistry` — пула на основе DashMap. Благодаря этому панели терминала, SFTP, проброс Port и редактор используют одно SSH-подключение к серверу, если для терминала не задано отдельное. Каждое подключение проходит состояния `connecting → active → idle → link_down → reconnecting`. При сбое промежуточного хоста серверы за ним переходят в `link_down`. У каждого правила проброса — собственный слушающий сокет. После переподключения сессии SFTP заново создаются на новом подключении; операция, начатая на старом, никогда не переносится на новое без явного уведомления.

```text
crates/
├── oxideterm-gpui-app/        # Desktop windows and runtime integration
├── oxideterm-gpui-web/        # Browser workspace and transports
├── oxideterm-gpui-shell/      # Shared workspace frame, tabs and pane layout
├── oxideterm-gpui-terminal/   # Desktop terminal panes and session integration
├── oxideterm-gpui-terminal-view/ # Shared canvas, input and standalone TerminalView
├── oxideterm-terminal-emulator/  # Grid, escape-sequence parsing and snapshots
├── oxideterm-terminal/        # Native sessions and transport I/O
├── oxideterm-ssh/             # SSH connections, NodeRouter, jump hosts
├── oxideterm-sftp/            # SFTP sessions and transfers
├── oxideterm-forwarding/      # Port forwarding runtime
├── oxideterm-gpui-ide/        # Remote IDE
├── oxideterm-ai/              # OxideSens: providers, MCP, RAG
├── oxideterm-cli/             # The oxideterm command
├── oxideterm-i18n/            # Locale catalogs for the 13 interface languages
└── gpui/                      # Patched Zed GPUI and Linux XIM
```

Далее: [руководство по разработке](docs/development/README.md), [карта крейтов](docs/development/crate-map.md) и [обзор архитектуры](docs/user-guide/en/architecture.md).

---

## Участие в разработке

Приветствуются код, документация, переводы, плагины, тестирование и воспроизводимые примеры ошибок. Перед крупным изменением создайте issue. В [CONTRIBUTING.md](docs/CONTRIBUTING.md) описано, как подготовить pull request.

Диагностический архив со скрытыми конфиденциальными данными помогает быстрее исправить ошибку:

```bash
oxideterm report --bundle ./oxideterm-report.zip
```

Из локальной копии исходников используйте `cargo run -p oxideterm-cli -- report --bundle ./oxideterm-report.zip`.

### Участники

Спасибо всем, кто помогает делать OxideTerm лучше.

<p align="center">
  <a href="https://github.com/AnalyseDeCircuit/oxideterm/graphs/contributors">
    <img src="https://contrib.rocks/image?repo=AnalyseDeCircuit/oxideterm" alt="Участники разработки OxideTerm">
  </a>
</p>

---

## Благодарности

OxideTerm использует следующие проекты с открытым исходным кодом:

- [russh](https://github.com/warp-tech/russh) и [aws-lc-rs](https://github.com/aws/aws-lc-rs): протокол SSH и криптография
- [GPUI](https://gpui.rs/): фреймворк интерфейса с GPU-ускорением из редактора Zed
- [Alacritty](https://github.com/alacritty/alacritty): основа экранного буфера, нативного PTY и эталонных тестов, адаптированных для [терминального движка OxideTerm](crates/terminal/oxideterm-terminal-engine/UPSTREAM.md)
- [portable-pty](https://github.com/wez/wezterm/tree/main/pty): локальные Shell с использованием ConPTY в Windows
- [Tokio](https://tokio.rs): асинхронная среда выполнения
- [Wasmtime](https://wasmtime.dev/): выполнение плагинов WASM
- [tree-sitter](https://tree-sitter.github.io/): подсветка синтаксиса в редакторе

---

## Ссылки

- [LINUX DO](https://linux.do/)

---

## Лицензия

OxideTerm распространяется по лицензии [GPL-3.0-only](LICENSE) без дополнительных ограничений. Уведомления о зависимостях приведены в [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) и [NOTICE](NOTICE).

Используйте OxideTerm только в системах, которые принадлежат вам или к которым у вас есть разрешённый доступ. Полный текст правового уведомления — в [LEGAL.md](LEGAL.md).

## История звёзд

<a href="https://www.star-history.com/?repos=AnalyseDeCircuit%2Foxideterm&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
   <img alt="График истории звёзд" src="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
 </picture>
</a>
