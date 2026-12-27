<div align="center">

<img src="../../docs/media/readme-header/en.png" alt="OxideTerm — Un cliente SSH nativo y gratuito para trabajar con servidores remotos." width="920">

---

[![Última versión](https://img.shields.io/github/v/release/AnalyseDeCircuit/oxideterm?label=release)](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest)
[![Plataformas](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue)](#install)
[![Licencia](https://img.shields.io/badge/license-GPL--3.0-blue)](../../LICENSE)
[![Comunidad LINUX DO](https://img.shields.io/badge/LINUX-DO-FFB003.svg)](https://linux.do/)
[![WeChat](https://img.shields.io/badge/WeChat-Join-07C160?logo=wechat&logoColor=white)](https://github.com/AnalyseDeCircuit/oxideterm/issues/752)
[![OxideTerm Mobile](https://img.shields.io/badge/OxideTerm%20Mobile-iOS%20%26%20Android-E26722?logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZmlsbD0iI2ZmZmZmZiIgZD0iTTguNSAyaDdsMS44IDEuOC00LjEgNC4xSDkuOEw2LjIgNC4zIDguNSAyem0xMC4yIDMuMkwyMC41IDd2OC41bC00LjItMi40VjguNWwyLjQtMy4zek0zLjUgOC41bDQuMiAyLjR2NC42bC0yLjQgMy4zTDMuNSAxN1Y4LjV6bTE0LjMgMTEuMkwxNS41IDIyaC03bC0xLjgtMS44IDQuMS00LjFoMy40bDMuNiAzLjZ6Ii8%2BPC9zdmc%2B)](https://github.com/AnalyseDeCircuit/OxideTerm-mobile)
[![Estrellas](https://img.shields.io/github/stars/AnalyseDeCircuit/oxideterm?style=social)](https://github.com/AnalyseDeCircuit/oxideterm/stargazers)

[**Descargar**](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest) ·
[**Documentación**](https://oxideterm.app) ·
[**Historial de cambios**](../../.github/release-notes/stable-changelog.md) ·
[**FAQ**](#faq) ·
[**Informar de un problema**](https://github.com/AnalyseDeCircuit/oxideterm/issues)

[English](../../README.md) | [简体中文](README.zh-Hans.md) | [繁體中文](README.zh-Hant.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | [Français](README.fr.md) | [Deutsch](README.de.md) | [Español](README.es.md) | [Italiano](README.it.md) | [Português](README.pt-BR.md) | [Tiếng Việt](README.vi.md) | [Bahasa Indonesia](README.id.md) | [Türkçe](README.tr.md) | [Polski](README.pl.md) | [Русский](README.ru.md) | [Українська](README.uk.md) | [العربية](README.ar.md)

<img src="../../docs/screenshots/dashboard.png" alt="Panel de topología de conexiones en vivo con estadísticas del grupo local y nodos SSH, Mosh y RDP activos" width="920">

</div>

---

## Qué es OxideTerm

OxideTerm es un cliente SSH nativo, gratuito y de código abierto para macOS, Windows y Linux. Trabajar en un servidor suele implicar varias aplicaciones a la vez: PuTTY o Xshell para el terminal, WinSCP para los archivos, VS Code para editar configuraciones y algo más para vigilar la carga. Mucho cambio de ventana y mucha memoria. OxideTerm lo reúne todo en una sola ventana. Al conectarte a un servidor tienes a mano sus terminales, archivos, redirecciones de puertos, editor de código y monitorización del host, con un asistente de IA cuando lo necesites. Se dibuja de forma nativa en la GPU, usa menos de 100 MB en reposo y es rápido al abrir, cambiar de vista y desplazarse.

## Por qué elegir OxideTerm

- **Trae tus hosts contigo.** Importa desde `~/.ssh/config` o desde SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell y XTerminal, con vista previa antes de guardar.
- **Funciona en todas partes y se conecta a todo.** macOS, Windows y Linux (x64, ARM64, RISC-V, LoongArch64), además de [iOS y Android](https://github.com/AnalyseDeCircuit/OxideTerm-mobile). SSH, SFTP, RDP/VNC/SPICE, Mosh, Eternal Terminal, Docker, serie, Telnet y BLE, desde servidores OpenSSH antiguos hasta KEX poscuántico y SM2/SM3/SM4 (GMSSL).
- **Mantenimiento activo y actualizaciones frecuentes.**
- **Poca memoria.** Dibujado en la GPU con [GPUI](https://gpui.rs/), el framework detrás de Zed. Sin Electron, sin WebView, sin GC. Unos 81 MB en reposo en macOS y 24 MB en Windows, con historial del terminal comprimido.
- **A tu gusto.** Temas independientes para la interfaz y el terminal, editor de temas integrado, efecto cristal esmerilado, fondos de imagen y vídeo, y hasta 16 paneles divididos por pestaña.
- **Funciona sin conexión, IA opcional.** Un interruptor, o la opción `--offline`, desactiva las comprobaciones de actualizaciones, el historial de versiones y las solicitudes a la tienda de plugins, mientras las conexiones locales y de intranet siguen funcionando, ideal para redes aisladas. La IA permanece desactivada hasta que la actives. Sin cuenta ni telemetría, en ningún caso.
- **Pensado para agentes de programación.** Claude Code y Codex se conectan por ACP, otras CLI de agentes se abren con un clic y, mediante MCP, los agentes pueden leer los terminales abiertos y conectarse a hosts con permisos revocables. Incluye skills `SKILL.md` y un IDE remoto integrado.

<details>
<summary><b>Memoria comparada con OxideTerm 1.x</b></summary>

Memoria en reposo antes y después del cambio de Tauri (1.x) a GPUI nativo (2.0). Los valores de 1.x incluyen sus procesos WebView.

| Plataforma | 1.x (Tauri) | 2.0 (nativo) | Reducción |
|---|---:|---:|---:|
| macOS | 318.7 MB | 81.3 MB | 74% |
| Windows | 182.4 MB | 23.5 MB | 87% |

![Memoria en reposo de OxideTerm 1.x y 2.0 en los monitores de procesos](../../docs/screenshots/oxideterm-memory-comparison.png)

</details>

<details>
<summary><b>Memoria del historial de la terminal frente a xterm.js (estimación)</b></summary>

Para 20 terminales con un millón de líneas de historial cada una, se estima que los datos de las líneas ocupan **3,28 GiB** en OxideTerm frente a **26,82 GiB** en xterm.js, un **87,8 %** menos.

![Para 20 millones de líneas, se estiman 26,82 GiB con xterm.js y 3,28 GiB con OxideTerm, un 87,8 % menos.](../../docs/screenshots/oxideterm-scrollback-comparison.png)

- **xterm.js 6.0.0** · [tres enteros de 32 bits por celda](https://github.com/xtermjs/xterm.js/blob/6.0.0/src/common/buffer/BufferLine.ts#L18-L61) · `120 × 3 × 4 = 1,440 B`
- **OxideTerm 2.5.3** · [una cabecera de 56 bytes](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/grid/row.rs#L14-L34) + [120 bytes de texto](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/term/cell/history.rs#L321-L335) · `56 + 120 = 176 B`

Se supone un sistema de 64 bits con 120 columnas llenas de caracteres ASCII en el estilo predeterminado, sin repeticiones al final de la línea. Se excluyen la sobrecarga de los objetos JavaScript y del asignador de memoria, la capacidad sin usar y los recursos de renderizado. Los caracteres Unicode y los estilos pueden cambiar el resultado.

</details>

---

## Capturas de pantalla

Las capturas muestran conexiones, puertos en escucha, archivos y contenido del editor de ejemplo.

### Pantalla de inicio

Vuelve a abrir una conexión guardada, abre un terminal local o importa conexiones desde la pantalla de inicio.

![Pantalla de inicio de OxideTerm con conexiones guardadas y acciones rápidas](../../docs/screenshots/welcome.png)

### Espacio de trabajo mixto

Un terminal SSH, un terminal local, notas Markdown y SFTP en una sola pestaña. Combina páginas de distintos servidores y de tu equipo en hasta 16 paneles.

![Espacio de trabajo de cuatro paneles con SSH, un terminal local, notas y SFTP](../../docs/screenshots/mixed-workspace.png)

### Gestor de conexiones

Organiza las conexiones guardadas en grupos e impórtalas desde la configuración SSH u otros clientes.

![Gestor de conexiones con conexiones de ejemplo agrupadas](../../docs/screenshots/session-manager.png)

### Terminal

Una sesión SSH. La barra lateral muestra las herramientas del servidor: más terminales, SFTP, IDE y reenvío de puertos.

![Terminal SSH con salida en color y acciones de conexión en la barra lateral](../../docs/screenshots/terminal/SSHTERMINAL.png)

### Archivos

Carpetas locales y remotas en paralelo, con la cola de transferencias debajo.

![Gestor SFTP de dos paneles con cola de transferencias](../../docs/screenshots/sftp/sftp.png)

### IDE

Abre un proyecto remoto y edita sus archivos en pestañas.

![Proyecto remoto abierto en el IDE integrado](../../docs/screenshots/miniIDE/miniide.png)

### Reenvío de puertos

OxideTerm enumera los puertos en escucha del servidor. Reenvíalos con un clic o usa un reenvío rápido para herramientas como Jupyter.

![Pantalla de reenvío con opciones rápidas y una lista de puertos en escucha en el servidor](../../docs/screenshots/PORTFORWARD/PORTFORWARD.png)

### Escritorio remoto

Abre un escritorio RDP en una pestaña. Los controles inferiores permiten ajustar el tamaño de la pantalla o volver a conectar.

![Escritorio RDP dentro del espacio de trabajo de OxideTerm](../../docs/screenshots/rdp-desktop.png)

### Gestor de complementos

Gestiona los complementos instalados y explora el catálogo.

![Gestor de complementos con la lista de instalados y filtros por categoría](../../docs/screenshots/plugin-manager.png)

### Sincronización en la nube

Consulta el estado y el historial de la sincronización cifrada en tu propio servidor.

![Resumen de la sincronización con datos de versión y actividad reciente de ejemplo](../../docs/screenshots/cloud-sync.png)

<details>
<summary><b>Mira cómo editar un archivo en un contenedor Docker</b></summary>

![Edición y guardado de un archivo en un contenedor Docker con OxideTerm](../../docs/media/container-file-edit.gif)

</details>

---

## Funcionalidades

Las funciones marcadas como *(plugin)* se instalan desde el mercado de plugins de la aplicación.

### Espacio de trabajo

- Gestor de conexiones: buscar, ordenar, agrupar, importar y exportar conexiones guardadas, con grupos anidados, etiquetas, colores, iconos y notas
- Importación de `~/.ssh/config`, incluidos bloques `Match`, cadenas `ProxyJump` y `RemoteCommand`; los equipos importados se mantienen actualizados
- Importación de SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell y XTerminal (SSH), con vista previa antes de guardar
- Filtros de pestañas: todas, páginas globales, terminales locales o un servidor; las sesiones ocultas siguen ejecutándose
- Hasta 16 paneles por pestaña, combinando terminales, SFTP, IDE, reenvíos, notas, ajustes y escritorios remotos
- Ventanas independientes: mover una pestaña a otra ventana y devolverla sin interrumpir sesiones
- Organizar de 2–16 terminales abiertos en una cuadrícula sin reconectar
- Paleta de comandos para acciones y conexiones guardadas, y modo Zen centrado en una página
- Perfiles de terminal local con intérprete, directorio inicial e icono propios
- Restauración del espacio de trabajo, tamaño de ventana, pantalla completa y ubicación en los monitores

### Terminal

- Detección de intérpretes locales: Unix, Símbolo del sistema, Windows PowerShell, PowerShell Core, Git Bash y Nushell
- Paneles con separadores arrastrables; los nuevos paneles locales heredan el directorio de trabajo
- Búsqueda con expresiones regulares, distinción de mayúsculas y consultas multilínea, independiente por panel
- Integración de Bash, Zsh, Fish, Nushell y PowerShell: directorios, códigos de salida y marcas de comandos; instalación remota desde la aplicación
- Plegado de la salida de comandos terminados, conservando su estado de salida
- Barra de comandos con entrada multilínea, historial, autocompletado de comandos integrado y personalizado, y comandos rápidos
- Sugerencias aproximadas del historial y, opcionalmente, historial persistente por conexión
- Modo de escritura libre para editar el comando actual con el ratón
- Edición de pegados multilínea antes de enviarlos, con deshacer y retirada de delimitadores de bloques de código
- Disparadores por texto o expresiones regulares: enviar entrada, ejecutar un comando rápido, iniciar un programa o crear una acción clicable
- Color semántico para salida sin formato: errores, estados Git, permisos, direcciones y fechas; resaltado por palabras y expresiones regulares
- URL y rutas clicables, marcas de tiempo por línea con milisegundos e indicadores de salida sin leer en las pestañas
- Gráficos Sixel y Kitty, incluidas animaciones Kitty
- Control nativo `tmux -CC` con distribución de paneles y separadores arrastrables
- Grupos de entrada sincronizada y envío de texto o hexadecimal con ritmo, intervalos y repeticiones
- Comandos rápidos con grupos, fijación, parámetros de texto, elección o secretos y reglas de visibilidad por equipo
- [Registros de sesión](../user-guide/en/desktop.md#session-logs) que se actualizan durante la conexión, con plantillas de nombres de archivo, límites de tamaño y conservación y códigos ANSI opcionales
- Grabaciones `.cast` con reproductor integrado
- Copiar, cortar y pegar sobre selecciones de Vim, Neovim o Emacs, localmente y en sesiones SSH compatibles
- Secuencias de Backspace y Delete y codificación de texto por conexión

### Conexiones

- SSH con contraseña, clave privada, certificados OpenSSH, claves gestionadas, agente SSH, autenticación interactiva por teclado o Kerberos
- Agente SSH detectado o endpoint personalizado (`SSH_AUTH_SOCK` en macOS/Linux, `\\.\pipe\openssh-ssh-agent` en Windows), y reenvío del agente
- Claves Ed25519, RSA y ECDSA; ChaCha20-Poly1305 y AES-GCM; orden de algoritmos ajustable y compatibilidad con servidores antiguos
- Generación y relleno de TOTP ante una solicitud coincidente, en el servidor o cualquier equipo de salto
- Claves FIDO (`ed25519-sk`, `ecdsa-sk`), con solicitudes de PIN y contacto *(plugin)*
- Cadenas de salto con autenticación independiente, proxies HTTP CONNECT y SOCKS5 y ProxyCommand
- Reconexión con periodo de gracia: restaura reenvíos, reanuda transferencias y reabre archivos del editor en la nueva conexión
- Una conexión compartida por servidor o autenticación independiente para cada terminal nuevo
- Reenvío X11 de confianza o no confiable
- Conexiones temporales sin guardar; enlaces `ssh://`, `telnet://`, `mosh://`, `rdp://` y `vnc://` que abren la aplicación
- Mosh con predicción adaptativa del eco local *(plugin)*
- Eternal Terminal (ET) con arranque por SSH, sesiones persistentes ante cambios de red, servidores salto y reenvío de puertos local e inverso *(plugin)*
- Telnet con negociación, rutas por proxy y finales de línea configurables
- Puertos serie: velocidad, bits de datos, paridad, bits de parada, control de flujo, entrada/salida hexadecimal, Break, DTR y RTS
- Terminales Bluetooth LE mediante Nordic UART Service o características GATT personalizadas

### Archivos y transferencias

- Gestor local/remoto de dos paneles con favoritos, autocompletado de rutas y vistas de lista o árbol
- Marcadores emparejados de rutas locales y remotas por conexión
- Cola paralela con límites de velocidad, tiempo restante, pausa, reanudación y reintento; transferencias SFTP interrumpidas recuperadas en pausa tras reiniciar
- Sobrescribir, omitir o renombrar ante conflictos, para un archivo o todos
- SFTP con alternativa automática SCP si falta el subsistema SFTP
- Conexiones SFTP independientes y transferencias entre servidores a través de la aplicación
- FTP y FTPS explícito
- Soltar archivos en un terminal SSH para subirlos a su directorio actual
- `trz`/`tsz` (trzsz) y `rz`/`sz` (ZMODEM) desde el intérprete remoto; XMODEM, YMODEM y ZMODEM por serie
- Vistas previas de texto, código, Markdown, imágenes, audio, vídeo, hexadecimal y fuentes
- Visores PDF, SQLite, certificados y binarios *(plugin)*
- Ir del terminal al mismo directorio SFTP y enviar un directorio SFTP al terminal

### Editor e IDE

- IDE remoto por SFTP, comandos de shell o agente remoto con índice de símbolos, autocompletado y vigilancia de archivos
- Conversión de terminal inactivo a IDE con el mismo usuario, contenedor y directorio
- Pestañas, árbol con selección múltiple, búsqueda de proyecto y sustituciones con expresiones regulares y grupos de captura
- Archivos de hasta 100 MiB, conservando codificación, BOM y finales de línea
- Guardado seguro con conflictos y guardado automático opcional al cambiar de pestaña
- Recuperación de archivos abiertos y cambios sin guardar tras reiniciar
- Vistas Git de ramas, worktrees, área de preparación, historial, diferencias de commits y estados de fusión o rebase
- Detección y ejecución de tareas del proyecto
- Resaltado de 15 lenguajes integrado y más de 20 adicionales mediante plugins *(plugin)*
- Vista previa Markdown con tablas, fórmulas y notas al pie

### Reenvío de puertos y redes

- Reenvíos locales, remotos y dinámicos SOCKS5 con reglas guardadas que pueden iniciarse con la conexión
- Detección de puertos en escucha y reenvío con un clic
- Túneles SSH independientes sin terminal, opcionalmente al iniciar la aplicación
- Restauración de reenvíos tras reconectar; las reglas detenidas manualmente siguen detenidas
- Proxy global y certificados de confianza del sistema, incluidas CA corporativas, para las peticiones de la aplicación
- Topología de conexiones y depuración puntual de sockets

### Escritorio remoto

- RDP y VNC con teclado, ratón, portapapeles, escala y reconexión *(plugin)*
- RDP multimonitor con perfiles de calidad de red *(plugin)*
- VNC mediante VeNCrypt TLS *(plugin)*
- RDP y VNC a través de equipos de salto SSH *(plugin)*
- Aplicaciones WSLg en un visor integrado (Windows)

### Herramientas del equipo

- Para el equipo local y cualquier servidor SSH
- CPU, memoria, swap, discos, red, carga y latencia con gráficas históricas
- Procesos (señales, pausa, continuación, nice), servicios (systemd, launchd, BSD, Windows), tareas y paquetes; actualizaciones y desinstalaciones winget en Windows
- Registros con preajustes y seguimiento, puertos en escucha con avisos de exposición y sistemas de archivos con alertas de espacio
- Contenedores Docker: estado, puertos, inicio, parada, reinicio y registros
- GPU/NPU: NVIDIA, AMD ROCm, Hygon DCU, Huawei Ascend, Intel XPU, Moore Threads MUSA y Cambricon
- Sesiones tmux, Zellij y Herdr: conectar, crear, dividir y renombrar
- Paneles de grupo y matriz de conexiones; latencia SSH en la barra del terminal

### IA OxideSens

- OpenAI (incluida Responses API), Anthropic, Gemini, DeepSeek, xAI Grok, Xiaomi MiMo, Ollama o endpoints compatibles con OpenAI, con ajuste del esfuerzo de razonamiento
- Contexto de los terminales, archivos y ajustes seleccionados; herramientas para ejecutar comandos, manejar programas interactivos, editar y transferir archivos
- Modos de solo lectura, predeterminado o sin aprobación; permisos por categoría, políticas de comandos y revisión adicional de acciones destructivas o con credenciales
- Imágenes adjuntas, ramas de conversación, edición de mensajes y consultas en cola
- Subagentes paralelos, tareas en segundo plano y reanudación tras interrupciones
- Codex y Claude Code mediante ACP; lanzadores OpenCode, Antigravity, Cursor, Grok Build, GitHub Copilot CLI, Qwen Code y Kimi CLI *(plugin)*
- Servidores MCP mediante stdio, Streamable HTTP o SSE heredado
- Control MCP externo para usar conexiones guardadas desde editores y otras herramientas IA, con permisos revocables por grupo
- [Agent Skills](../../docs/agent-skills.md) (`SKILL.md`) con autocompletado `/skill-name`
- Notas Markdown con búsqueda BM25 y vectores HNSW, segmentación CJK y diagramas Mermaid en la vista previa

### Seguridad

- Bloqueo con Touch ID (macOS) o Windows Hello (Windows), sin detener conexiones
- Contraseñas sudo/su guardadas ofrecidas en la solicitud, limitadas al equipo local, una conexión o patrón de equipo; TOTP opcional para solicitudes de dos pasos
- Auditoría con filtros, retención y exportación JSON o CSV
- Grabaciones cifradas con reproducción, búsqueda temporal y velocidad ajustable
- Revisión de permisos antes de activar cada plugin

### Sincronización y copias de seguridad

- WebDAV, almacenamiento compatible S3 (incluido Alibaba Cloud OSS), repositorio Git, GitHub Gist, Dropbox, OneDrive, Google Drive o HTTP JSON
- Selección de datos, fusión de cambios entre dispositivos y resolución individual de conflictos
- Copias de restauración y recuperación de sincronizaciones interrumpidas
- Paquetes `.oxide` cifrados para conexiones, reenvíos, ajustes, comandos rápidos y claves; omitir, renombrar, sustituir o fusionar al importar
- Modo portátil desde una carpeta con almacén de claves cifrado propio
- Actualizaciones integradas en los canales estable o beta

### Personalización

- Apariencia clara, oscura o del sistema, temas separados de aplicación y terminal, y editor de temas
- Fondos con imágenes, animaciones o vídeo; efectos de niebla, partículas, meteoros y cáusticas acuáticas, con paquetes adicionales *(plugin)*
- Opacidad y estilo de esquinas de las ventanas
- Pilas de fuentes con CJK, ligaduras y grosores independientes, y tipografía propia del editor
- Escala de interfaz, estilo de cursor, relleno y animaciones
- Atajos personalizados y ajustes con búsqueda y organización modificable
- 16 idiomas, entrada IME y texto bidireccional

### Plugins

| Tipo | Ejecución | Acceso |
|---|---|---|
| **Manifiesto** | Extensión declarativa | Ninguno; no ejecuta código |
| **WASM** | Wasmtime/WASI o proceso auxiliar | Solo capacidades concedidas por el anfitrión |
| **Proceso** | Programa local normal | Acceso de un programa local, sin aislamiento del sistema operativo |

Instala plugins de proceso solo de fuentes fiables. Los de OxideTerm 1.x pueden seguir en la lista, pero 2.x no los ejecuta.

### Herramienta de línea de comandos

Instala `oxideterm` desde **Ajustes → General → CLI Companion**. Comparte la configuración de la aplicación para comprobar, automatizar y hacer copias sin ventana, o abrir una pestaña desde cualquier intérprete. Los cambios se previsualizan con `--dry-run`, se aplican solo con `--yes` y guardan una copia reversible.

```bash
oxideterm terminal --cwd ~/project
oxideterm doctor --strict
oxideterm connections search prod
oxideterm forwards list --format json
oxideterm oxide export ./profile.oxide --connection prod --password-stdin
```

Autocompletado para Bash, Zsh, Fish, PowerShell y Elvish. La [guía CLI (inglés)](../../docs/user-guide/en/cli.md) enumera todos los comandos.

---

<a id="install"></a>

## Instalación

Descarga OxideTerm desde la [última versión](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest).

| Sistema operativo | x64 | ARM64 |
|---|---|---|
| **macOS** | DMG (Intel) | DMG (Apple Silicon) |
| **Windows** | Instalador (`.exe`) · Portable (`.zip`) | Instalador (`.exe`) · Portable (`.zip`) |
| **Linux** | AppImage · `.deb` · `.rpm` | AppImage · `.deb` · `.rpm` |

La página de versiones incluye archivos portátiles, firmas y `sha256sums.txt` para verificar la descarga.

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

Si ejecutas el instalador `.exe` manualmente y SmartScreen muestra una advertencia, selecciona **Más información → Ejecutar de todas formas**.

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

### Si la ventana no se dibuja

Define `OXIDETERM_RENDER_PROFILE=compatibility` en el entorno y reinicia OxideTerm.

### Primeros pasos

1. Abre el **gestor de conexiones** y añade un servidor, o importa equipos desde `~/.ssh/config`.
2. Conéctate para abrir un terminal.
3. Desde el mismo servidor, abre SFTP, reenvíos o el IDE.
4. Para usar OxideSens, añade un proveedor IA en **Ajustes**.

La [documentación](https://oxideterm.app) cubre el resto. Para compilar, consulta [Compilar desde el código fuente](#build-from-source).

---

## Privacidad y seguridad

- Contraseñas y claves guardadas en el llavero del sistema (macOS Keychain, Windows Credential Manager o libsecret en Linux). Las claves de IA no se incluyen en los registros.
- Los secretos en memoria se borran mediante zeroize al liberarse.
- Las claves del servidor se confían al primer uso y se verifican con `~/.ssh/known_hosts`; se rechazan si cambian.
- El texto enviado a proveedores IA pasa primero por el filtro de credenciales.
- Grabación desactivada por defecto: cifrada en el dispositivo, excluida de la sincronización y sin capturar lo que escribes.
- Notificaciones y auditoría desactivadas por defecto. Al activarlas, los datos quedan en el dispositivo con detalles sensibles cifrados y solo cubren acciones dentro de OxideTerm.
- Paquetes `.oxide` cifrados con ChaCha20-Poly1305 y una clave Argon2id (256 MB de memoria, 4 iteraciones).

---

<a id="faq"></a>

## Preguntas frecuentes (FAQ)

- **¿Requiere cuenta, telemetría o IA?**
  No. No tiene sistema de cuentas ni telemetría, y OxideSens AI viene desactivado por defecto. Con `--offline` (o el modo sin conexión en Ajustes) se desactivan las comprobaciones de actualización, el historial de versiones y las consultas al catálogo de plugins, manteniendo intactas las conexiones locales y de intranet.
- **¿Dónde se guardan las contraseñas y claves privadas?**
  Las credenciales se almacenan en el llavero del sistema (macOS Keychain, Administrador de credenciales de Windows o libsecret en Linux) y los secretos en memoria se borran a cero al liberarse. Los archivos de configuración solo guardan metadatos no sensibles y referencias seguras.
- **¿Puedo importar mis hosts existentes?**
  Sí. Importa directamente desde `~/.ssh/config`, SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell, XTerminal, PuTTY y paquetes `.oxide`, con vista previa antes de guardar.
- **¿Qué hago si la ventana no se dibuja o aparece en blanco?**
  Inicia OxideTerm con `OXIDETERM_RENDER_PROFILE=compatibility` y revisa la [guía de solución de problemas](../user-guide/en/troubleshooting.md) para GPU, Wayland/X11 e IME.
- **¿Dónde están las referencias de CLI, API de plugins y MCP?**
  Consulta la [referencia de CLI](../user-guide/en/cli.md), la [guía de desarrollo y API de plugins](../user-guide/en/plugin-development.md), la [guía de IA y MCP](../user-guide/en/ai-and-mcp.md) y la [guía de usuario completa](../user-guide/en/README.md).

---

<a id="build-from-source"></a>

## Compilar desde el código fuente

Necesitas Rust (rustup instala la versión fijada en `rust-toolchain.toml`) y un escritorio que pueda ejecutar GPUI.

```bash
# Run the app
cargo run

# Build the oxideterm CLI
./scripts/build/build-cli.sh

# Build the optional Linux remote agent
./scripts/build/build-agent.sh
```

Con Nix: `nix build .#oxideterm`, `nix run .#oxideterm` o `nix develop`. La CLI se prepara en `crates/app/oxideterm-gpui-app/resources/cli-bin/<target-triple>/oxideterm`.

### Arquitectura

En el escritorio, la interfaz, las sesiones de terminal y SSH se ejecutan en un mismo proceso de Rust. El agente remoto opcional y las utilidades de la plataforma se ejecutan por separado. El emulador procesa la salida del PTY o de SSH para que GPUI la dibuje. La versión para navegador comparte el emulador, la superficie de dibujo y la interfaz del espacio de trabajo, pero usa sus propios medios de conexión.

`NodeRouter` distribuye conexiones desde `SshConnectionRegistry`, un grupo basado en DashMap. Terminales, SFTP, reenvíos y editor comparten una conexión por servidor salvo que un terminal use una propia. Los estados son `connecting → active → idle → link_down → reconnecting`. Si falla un salto, sus servidores descendientes pasan a `link_down`. Cada regla de reenvío tiene su escucha. Tras reconectar se vuelven a adquirir sesiones SFTP; una operación de la conexión anterior nunca se traslada silenciosamente.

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
├── oxideterm-i18n/            # Locale catalogs for the 16 interface languages
└── gpui/                      # Patched Zed GPUI and Linux XIM
```

Lecturas (inglés): [desarrollo](../../docs/development/README.md), [mapa de crates](../../docs/development/crate-map.md) y [arquitectura](../../docs/user-guide/en/architecture.md).

---

## Contribuir

Se agradecen código, documentación, traducciones, plugins, pruebas y reproducciones de errores. Para cambios grandes, abre primero una incidencia. [CONTRIBUTING.md](../../docs/CONTRIBUTING.md) explica cómo preparar un PR.

Un diagnóstico con datos sensibles ocultos facilita corregir errores:

```bash
oxideterm report --bundle ./oxideterm-report.zip
```

Desde el código fuente, usa `cargo run -p oxideterm-cli -- report --bundle ./oxideterm-report.zip`.

### Colaboradores

Gracias a todas las personas que ayudan a mejorar OxideTerm.

<p align="center">
  <a href="https://github.com/AnalyseDeCircuit/oxideterm/graphs/contributors">
    <img src="https://contrib.rocks/image?repo=AnalyseDeCircuit/oxideterm" alt="Colaboradores de OxideTerm">
  </a>
</p>

---

## Agradecimientos

OxideTerm utiliza estos proyectos de código abierto:

- [russh](https://github.com/warp-tech/russh) y [aws-lc-rs](https://github.com/aws/aws-lc-rs): SSH y criptografía
- [GPUI](https://gpui.rs/): interfaz acelerada por GPU de Zed
- [Alacritty](https://github.com/alacritty/alacritty): base de la pantalla, la PTY nativa y las pruebas de referencia del [motor de terminal de OxideTerm](../../crates/terminal/oxideterm-terminal-engine/UPSTREAM.md)
- [portable-pty](https://github.com/wez/wezterm/tree/main/pty): intérpretes locales con ConPTY en Windows
- [Tokio](https://tokio.rs): ejecución asíncrona
- [Wasmtime](https://wasmtime.dev/): ejecución de plugins WASM
- [tree-sitter](https://tree-sitter.github.io/): resaltado de sintaxis del editor

---

## Enlaces

- [LINUX DO](https://linux.do/)

---

## Licencia

OxideTerm usa [GPL-3.0-only](../../LICENSE), sin restricciones adicionales. Los avisos de dependencias están en [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md) y [NOTICE](../../NOTICE).

Usa OxideTerm solo en sistemas propios o con autorización. [LEGAL.md](../../LEGAL.md) contiene el aviso legal completo.

## Star History

<a href="https://www.star-history.com/?repos=AnalyseDeCircuit%2Foxideterm&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
 </picture>
</a>
