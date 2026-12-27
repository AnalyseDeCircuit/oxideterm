<div align="center">

<img src="../../docs/media/readme-header/en.png" alt="OxideTerm — Ein kostenloser, nativer SSH-Client für die Arbeit auf entfernten Servern." width="920">

---

[![Neueste Version](https://img.shields.io/github/v/release/AnalyseDeCircuit/oxideterm?label=release)](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest)
[![Plattformen](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue)](#install)
[![Lizenz](https://img.shields.io/badge/license-GPL--3.0-blue)](../../LICENSE)
[![LINUX DO-Community](https://img.shields.io/badge/LINUX-DO-FFB003.svg)](https://linux.do/)
[![WeChat](https://img.shields.io/badge/WeChat-Join-07C160?logo=wechat&logoColor=white)](https://github.com/AnalyseDeCircuit/oxideterm/issues/752)
[![OxideTerm Mobile](https://img.shields.io/badge/OxideTerm%20Mobile-iOS%20%26%20Android-E26722?logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZmlsbD0iI2ZmZmZmZiIgZD0iTTguNSAyaDdsMS44IDEuOC00LjEgNC4xSDkuOEw2LjIgNC4zIDguNSAyem0xMC4yIDMuMkwyMC41IDd2OC41bC00LjItMi40VjguNWwyLjQtMy4zek0zLjUgOC41bDQuMiAyLjR2NC42bC0yLjQgMy4zTDMuNSAxN1Y4LjV6bTE0LjMgMTEuMkwxNS41IDIyaC03bC0xLjgtMS44IDQuMS00LjFoMy40bDMuNiAzLjZ6Ii8%2BPC9zdmc%2B)](https://github.com/AnalyseDeCircuit/OxideTerm-mobile)
[![Sterne](https://img.shields.io/github/stars/AnalyseDeCircuit/oxideterm?style=social)](https://github.com/AnalyseDeCircuit/oxideterm/stargazers)

[**Herunterladen**](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest) ·
[**Dokumentation**](https://oxideterm.app) ·
[**Änderungsprotokoll**](../../.github/release-notes/stable-changelog.md) ·
[**FAQ**](#faq) ·
[**Problem melden**](https://github.com/AnalyseDeCircuit/oxideterm/issues)

[English](../../README.md) | [简体中文](README.zh-Hans.md) | [繁體中文](README.zh-Hant.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | [Français](README.fr.md) | [Deutsch](README.de.md) | [Español](README.es.md) | [Italiano](README.it.md) | [Português](README.pt-BR.md) | [Tiếng Việt](README.vi.md) | [Bahasa Indonesia](README.id.md) | [Türkçe](README.tr.md) | [Polski](README.pl.md) | [Русский](README.ru.md) | [Українська](README.uk.md) | [العربية](README.ar.md)

<img src="../../docs/screenshots/dashboard.png" alt="Verbindungs-Dashboard mit lokalem Pool-Status und aktiven SSH-, Mosh- und RDP-Knoten" width="920">

</div>

---

## Was ist OxideTerm?

OxideTerm ist ein kostenloser, quelloffener nativer SSH-Client für macOS, Windows und Linux. Wer auf Servern arbeitet, jongliert meist mit mehreren Programmen: PuTTY oder Xshell fürs Terminal, WinSCP für Dateien, VS Code für Konfigurationsdateien und noch etwas, um die Last im Blick zu behalten. Das bedeutet viel Hin- und Herschalten und viel Arbeitsspeicher. OxideTerm bündelt alles in einem Fenster. Nach dem Verbinden sind Terminals, Dateien, Portweiterleitungen, Code-Editor und Host-Monitoring sofort da, auf Wunsch auch ein KI-Assistent. Die Oberfläche wird nativ auf der GPU gezeichnet, braucht im Leerlauf unter 100 MB und reagiert beim Öffnen, Wechseln und Scrollen sofort.

## Warum OxideTerm

- **Hosts einfach mitnehmen.** Import aus `~/.ssh/config` sowie aus SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell und XTerminal, mit Vorschau vor dem Speichern.
- **Läuft überall, verbindet sich mit allem.** macOS, Windows und Linux (x64, ARM64, RISC-V, LoongArch64) sowie [iOS & Android](https://github.com/AnalyseDeCircuit/OxideTerm-mobile). SSH, SFTP, RDP/VNC/SPICE, Mosh, Eternal Terminal, Docker, seriell, Telnet und BLE, von älteren OpenSSH-Servern bis zu Post-Quantum-KEX und SM2/SM3/SM4 (GMSSL).
- **Aktiv gepflegt und regelmäßig aktualisiert.**
- **Sparsam beim Arbeitsspeicher.** Auf der GPU gezeichnet mit [GPUI](https://gpui.rs/), dem Framework hinter Zed. Kein Electron, kein WebView, kein GC. Etwa 81 MB im Leerlauf auf macOS und 24 MB auf Windows, mit komprimiertem Scrollback.
- **Ganz nach Wunsch.** Getrennte App- und Terminal-Themes, integrierter Theme-Editor, Milchglas, Bild- und Videohintergründe und bis zu 16 Split-Bereiche pro Tab.
- **Offline-tauglich, KI optional.** Ein Schalter oder das Flag `--offline` deaktiviert Update-Prüfungen, Versionsverlauf und Anfragen an den Plugin-Marktplatz, während lokale und Intranet-Verbindungen weiter funktionieren, passend für abgeschottete Netze. KI bleibt aus, bis Sie sie einschalten. Kein Konto und keine Telemetrie, so oder so.
- **Gemacht für Coding-Agenten.** Claude Code und Codex verbinden sich über ACP, andere Agent-CLIs starten mit einem Klick, und über MCP können Agenten offene Terminals lesen und sich mit Hosts verbinden, mit widerrufbaren Berechtigungen. Dazu `SKILL.md`-Skills und eine integrierte Remote-IDE.

<details>
<summary><b>Speichervergleich mit OxideTerm 1.x</b></summary>

Leerlaufspeicher vor und nach dem Wechsel von Tauri (1.x) zu nativem GPUI (2.0). Die 1.x-Werte enthalten die WebView-Prozesse.

| Plattform | 1.x (Tauri) | 2.0 (nativ) | Rückgang |
|---|---:|---:|---:|
| macOS | 318.7 MB | 81.3 MB | 74% |
| Windows | 182.4 MB | 23.5 MB | 87% |

![Leerlaufspeicher von OxideTerm 1.x und 2.0 in der Prozessüberwachung](../../docs/screenshots/oxideterm-memory-comparison.png)

</details>

<details>
<summary><b>Speicherbedarf des Scrollbacks im Vergleich zu xterm.js (Schätzung)</b></summary>

Bei 20 Terminals mit jeweils einer Million Zeilen Verlauf benötigen die Zeilendaten in OxideTerm rechnerisch **3,28 GiB** statt **26,82 GiB** in xterm.js. Das sind **87,8 %** weniger.

![Für 20 Millionen Zeilen benötigt xterm.js rechnerisch 26,82 GiB und OxideTerm 3,28 GiB, also 87,8 % weniger.](../../docs/screenshots/oxideterm-scrollback-comparison.png)

- **xterm.js 6.0.0** · [drei 32-Bit-Ganzzahlen pro Zelle](https://github.com/xtermjs/xterm.js/blob/6.0.0/src/common/buffer/BufferLine.ts#L18-L61) · `120 × 3 × 4 = 1,440 B`
- **OxideTerm 2.5.3** · [einen 56 Byte großen Zeilenkopf](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/grid/row.rs#L14-L34) + [120 Byte Text](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/term/cell/history.rs#L321-L335) · `56 + 120 = 176 B`

Die Schätzung gilt für ein 64-Bit-System mit 120 vollständig belegten Spalten, ASCII-Zeichen im Standardstil und ohne Zeichenwiederholung am Zeilenende. Zusätzlicher Speicher für JavaScript-Objekte, Speicherverwaltung, ungenutzte Kapazität und Rendering ist nicht enthalten. Unicode-Zeichen und Formatierungen können das Ergebnis verändern.

</details>

---

## Screenshots

Die Screenshots zeigen Beispielverbindungen, Beispielwerte für lauschende Ports, Beispieldateien und Beispielinhalte im Editor.

### Startseite

Stellen Sie eine gespeicherte Verbindung wieder her, öffnen Sie ein lokales Terminal oder importieren Sie Verbindungen direkt von der Startseite.

![OxideTerm-Startseite mit gespeicherten Verbindungen und Schnellaktionen](../../docs/screenshots/welcome.png)

### Gemischter Arbeitsbereich

Ein SSH-Terminal, ein lokales Terminal, Markdown-Notizen und SFTP gemeinsam in einem Tab. Kombinieren Sie Seiten verschiedener Server und Ihres eigenen Rechners in bis zu 16 Bereichen.

![Arbeitsbereich mit vier Bereichen für SSH, ein lokales Terminal, Notizen und SFTP](../../docs/screenshots/mixed-workspace.png)

### Verbindungsmanager

Gespeicherte Verbindungen in Gruppen organisieren und aus der SSH-Konfiguration oder anderen Clients importieren.

![Verbindungsmanager mit gruppierten Beispielverbindungen](../../docs/screenshots/session-manager.png)

### Terminal

Eine SSH-Sitzung. Die Seitenleiste zeigt die Werkzeuge dieses Servers: weitere Terminals, SFTP, IDE und Portweiterleitung.

![SSH-Terminal mit farbiger Ausgabe und Verbindungsaktionen in der Seitenleiste](../../docs/screenshots/terminal/SSHTERMINAL.png)

### Dateien

Lokale und entfernte Ordner nebeneinander, darunter die Übertragungswarteschlange.

![SFTP-Dateimanager mit zwei Bereichen und Übertragungswarteschlange](../../docs/screenshots/sftp/sftp.png)

### IDE

Remote-Projekt öffnen und Dateien in Tabs bearbeiten.

![Remote-Projekt in der integrierten IDE](../../docs/screenshots/miniIDE/miniide.png)

### Portweiterleitung

OxideTerm zeigt die lauschenden Ports des Servers. Leiten Sie sie mit einem Klick weiter oder nutzen Sie eine Schnellweiterleitung für Werkzeuge wie Jupyter.

![Portweiterleitung mit Schnellvorlagen und einer Liste lauschender Ports auf dem Server](../../docs/screenshots/PORTFORWARD/PORTFORWARD.png)

### Remotedesktop

Öffnen Sie einen RDP-Desktop in einem Tab. Darunter können Sie die Anzeigegröße anpassen oder die Verbindung wiederherstellen.

![RDP-Desktop im OxideTerm-Arbeitsbereich](../../docs/screenshots/rdp-desktop.png)

### Plugin-Verwaltung

Verwalten Sie installierte Plugins und stöbern Sie im Plugin-Marktplatz.

![Plugin-Verwaltung mit installierten Plugins und Kategoriefiltern](../../docs/screenshots/plugin-manager.png)

### Cloud-Synchronisierung

Sehen Sie den Status und Verlauf der verschlüsselten Synchronisierung auf Ihrem eigenen Server.

![Übersicht der Cloud-Synchronisierung mit Beispielversionen und letzten Aktivitäten](../../docs/screenshots/cloud-sync.png)

<details>
<summary><b>So bearbeiten Sie eine Datei in einem Docker-Container</b></summary>

![Eine Datei in einem Docker-Container mit OxideTerm bearbeiten und speichern](../../docs/media/container-file-edit.gif)

</details>

---

## Funktionen

Mit *(Plugin)* markierte Funktionen werden über den Plugin-Marktplatz der App installiert.

### Arbeitsbereich

- Verbindungsmanager mit Suche, Sortierung, Gruppen, Import/Export, verschachtelten Gruppen, Tags, Farben, Symbolen und Notizen
- Import aus `~/.ssh/config` mit `Match`-Blöcken, `ProxyJump`-Ketten und `RemoteCommand`; importierte Hosts bleiben aktuell
- Import aus SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell und XTerminal (SSH) mit Vorschau vor dem Speichern
- Tab-Bereiche für alle Tabs, globale Seiten, lokale Terminals oder einen Server; ausgeblendete Sitzungen laufen weiter
- Bis zu 16 Bereiche pro Tab mit Terminals, SFTP, IDE, Weiterleitungen, Notizen, Einstellungen und Remote-Desktops
- Abgetrennte Fenster: Tabs ohne Sitzungsabbruch auslagern und zurückholen
- 2–16 offene Terminals ohne erneute Verbindung als Raster anordnen
- Befehlspalette für Aktionen und gespeicherte Verbindungen sowie Zen-Modus für eine einzelne Seite
- Lokale Terminalprofile mit eigener Shell, Startverzeichnis und Symbol
- Wiederherstellung von Arbeitsbereich, Fenstergröße, Vollbild und Bildschirmposition beim Start

### Terminal

- Automatische Erkennung lokaler Shells: Unix-Shells, Eingabeaufforderung, Windows PowerShell, PowerShell Core, Git Bash und Nushell
- Geteilte Bereiche mit verschiebbaren Trennlinien; neue lokale Bereiche übernehmen das Arbeitsverzeichnis
- Suche mit regulären Ausdrücken, Groß-/Kleinschreibung und mehrzeiligen Abfragen, getrennt je Bereich
- Shell-Integration für Bash, Zsh, Fish, Nushell und PowerShell: Arbeitsverzeichnisse, Exitcodes, Befehlsmarkierungen und Remote-Installation aus der App
- Abgeschlossene Befehlsausgaben einklappen und Exitstatus behalten
- Befehlsleiste mit mehrzeiliger Eingabe, Verlauf, integrierter und benutzerdefinierter Befehlsvervollständigung sowie Schnellbefehlen
- Unscharfe Verlaufsvorschläge und optionaler, neustartfester Verlauf pro Verbindung
- Freier Eingabemodus zum Bearbeiten des aktuellen Befehls mit der Maus
- Mehrzeiliges Einfügen vor dem Senden bearbeiten, mit Rückgängig und Entfernen von Codeblock-Begrenzungen
- Auslöser für Text oder reguläre Ausdrücke: Eingaben senden, Schnellbefehle ausführen, Programme starten oder Treffer anklickbar machen
- Semantische Färbung unformatierter Ausgaben wie Fehler, Git-Zustände, Rechte, Adressen und Daten; Schlüsselwort- und Regex-Hervorhebung
- Anklickbare URLs und Dateipfade, Zeitstempel je Zeile mit Millisekunden und Markierungen ungelesener Tab-Ausgaben
- Sixel- und Kitty-Grafik einschließlich Kitty-Animationen
- Nativer `tmux -CC`-Steuerungsmodus mit Bereichsanordnung und verschiebbaren Trennlinien
- Synchronisierte Eingabegruppen und Befehlsversand als Text oder Hex mit Tempo, Intervallen und Wiederholungen
- Schnellbefehle mit Gruppen, Anheften, Text-, Auswahl- oder geheimen Parametern und Host-Anzeigeregeln
- [Sitzungsprotokolle](../user-guide/en/desktop.md#session-logs) werden bereits während der Sitzung aktualisiert. Dateinamensvorlagen, Größenlimits, Aufbewahrungsfristen und ANSI-Codes sind konfigurierbar
- `.cast`-Aufzeichnungen mit integriertem Player
- Kopieren, Ausschneiden und Einfügen für Vim-, Neovim- und Emacs-Auswahlen, lokal und in unterstützten SSH-Sitzungen
- Backspace-/Delete-Sequenzen und Textkodierung pro Verbindung

### Verbindungen

- SSH-Anmeldung per Passwort, privatem Schlüssel, OpenSSH-Zertifikat, verwaltetem Schlüssel, SSH-Agent, interaktiver Tastaturabfrage oder Kerberos
- SSH-Agent-Erkennung oder eigener Endpunkt (`SSH_AUTH_SOCK` unter macOS/Linux, `\\.\pipe\openssh-ssh-agent` unter Windows) und Agent-Weiterleitung
- Ed25519-, RSA- und ECDSA-Schlüssel, ChaCha20-Poly1305 und AES-GCM, einstellbare Algorithmusreihenfolge und Kompatibilität für ältere Server
- TOTP-Codes bei passenden Abfragen automatisch erzeugen und einfügen, auf Server und Sprunghosts
- FIDO-Sicherheitsschlüssel (`ed25519-sk`, `ecdsa-sk`) mit PIN- und Berührungsabfrage *(Plugin)*
- Sprunghost-Ketten mit separater Anmeldung je Hop, HTTP-CONNECT-/SOCKS5-Proxys und ProxyCommand
- Grace-Period-Wiederverbindung mit Wiederherstellung von Weiterleitungen, Fortsetzung von Übertragungen und erneutem Öffnen der Editordateien
- Eine gemeinsame Verbindung pro Server oder getrennte Anmeldung für jedes neue Terminal
- Vertrauenswürdige oder nicht vertrauenswürdige X11-Weiterleitung
- Temporäre Verbindungen ohne Speichern sowie `ssh://`-, `telnet://`-, `mosh://`-, `rdp://`- und `vnc://`-Links zur App
- Mosh mit adaptiver lokaler Echo-Vorhersage *(Plugin)*
- Eternal Terminal (ET) mit SSH-Bootstrap, dauerhaften Sitzungen bei Netzwerkwechseln, Jump-Hosts sowie lokaler und umgekehrter Portweiterleitung *(Plugin)*
- Telnet mit Optionsaushandlung, Proxy-Routing und konfigurierbaren Zeilenenden
- Serielle Ports mit Baudrate, Datenbits, Parität, Stoppbits, Flusskontrolle, Hex-Ein-/Ausgabe sowie Break, DTR und RTS
- Bluetooth-LE-Terminals über Nordic UART Service oder eigene GATT-Charakteristiken

### Dateien und Übertragungen

- Lokaler/entfernter Dateimanager mit zwei Bereichen, Favoriten, Pfadvervollständigung und Listen-/Baumansicht
- Zusammengehörige lokale und entfernte Lesezeichen je Verbindung
- Parallele Übertragungen mit Tempolimit, Restzeit, Pause, Fortsetzung und Wiederholung; unterbrochene SFTP-Transfers erscheinen nach Neustart pausiert
- Konflikte durch Überschreiben, Überspringen oder Umbenennen behandeln, einzeln oder für alle Dateien
- SFTP mit automatischem SCP-Rückgriff bei fehlendem SFTP-Subsystem
- Eigenständige SFTP-Verbindungen und Server-zu-Server-Übertragungen über die App
- FTP und explizites FTPS
- Dateien auf ein SSH-Terminal ziehen, um sie ins aktuelle Verzeichnis hochzuladen
- `trz`/`tsz` (trzsz) und `rz`/`sz` (ZMODEM) in der Remote-Shell; XMODEM, YMODEM und ZMODEM seriell
- Vorschau für Text, Code, Markdown, Bilder, Audio, Video, Hex und Schriftarten
- PDF-, SQLite-, Zertifikat- und Binärbetrachter *(Plugin)*
- Vom Terminal ins gleiche SFTP-Verzeichnis wechseln und SFTP-Verzeichnisse ans Terminal übergeben

### Editor und IDE

- Remote-IDE über SFTP, einfache Shell-Befehle oder Remote-Agent mit Symbolindex, Vervollständigung und Dateiüberwachung
- Inaktives Terminal mit gleichem Benutzer, Container und Verzeichnis in eine IDE umwandeln
- Tabs, Projektbaum mit Mehrfachauswahl, Projektsuche und Ersetzen mit Regex und Erfassungsgruppen
- Dateien bis 100 MiB, unter Erhalt von Kodierung, BOM und Zeilenenden
- Sicheres Speichern mit Konfliktbehandlung und optionalem automatischem Speichern beim Tab-Wechsel
- Offene Dateien und ungespeicherte Änderungen nach Neustart wiederherstellen
- Git-Ansichten für Branches, Worktrees, Staging, Verlauf, voraus-/zurückliegende Commits sowie Merge-/Rebase-Zustände
- Projektaufgaben erkennen und ausführen
- Syntaxhervorhebung für 15 eingebaute und über 20 weitere Plugin-Sprachen *(Plugin)*
- Markdown-Vorschau mit Tabellen, Formeln und Fußnoten

### Portweiterleitung und Netzwerk

- Lokale, entfernte und dynamische SOCKS5-Weiterleitungen mit gespeicherten, beim Verbinden startbaren Regeln
- Lauschende Serverports erkennen und mit einem Klick weiterleiten
- Eigenständige SSH-Tunnel ohne Terminal, optional beim App-Start
- Weiterleitungen nach Wiederverbindung herstellen; manuell gestoppte Regeln bleiben gestoppt
- App-weiter Proxy und vertrauenswürdige Systemzertifikate einschließlich Unternehmens-CAs für Netzwerkanfragen
- Verbindungstopologie und gezieltes Socket-Debugging

### Remote-Desktop

- RDP und VNC mit Tastatur, Maus, Zwischenablage, Skalierung und Wiederverbindung *(Plugin)*
- RDP mit mehreren Monitoren und Netzwerkqualitätsprofilen *(Plugin)*
- VNC über VeNCrypt TLS *(Plugin)*
- RDP und VNC über SSH-Sprunghosts *(Plugin)*
- WSLg-Anwendungen im integrierten Betrachter (Windows)

### Host-Werkzeuge

- Für den lokalen Rechner und beliebige SSH-Server
- CPU, Speicher, Swap, Datenträger, Netzwerk, Last und Latenz mit Verlaufskurven
- Prozesse (Signale, Anhalten/Fortsetzen, nice), Dienste (systemd, launchd, BSD, Windows), geplante Aufgaben und Pakete; winget-Upgrades und Deinstallationen unter Windows
- Protokolle mit Vorlagen und Live-Verfolgung, lauschende Ports mit Expositionshinweisen und Dateisysteme mit Speicherplatzwarnungen
- Docker-Container: Status, Ports, Start, Stopp, Neustart und Protokolle
- GPU-/NPU-Überwachung für NVIDIA, AMD ROCm, Hygon DCU, Huawei Ascend, Intel XPU, Moore Threads MUSA und Cambricon
- tmux-, Zellij- und Herdr-Sitzungen: anhängen, erstellen, teilen und umbenennen
- Verbindungspool- und Verbindungsmatrix-Dashboards sowie SSH-Latenz in der Terminalleiste

### OxideSens-KI

- OpenAI (einschließlich Responses API), Anthropic, Gemini, DeepSeek, xAI Grok, Xiaomi MiMo, Ollama oder OpenAI-kompatible Endpunkte mit einstellbarem Denkaufwand
- Kontext aus ausgewählten Terminals, Dateien und Einstellungen; Werkzeuge für Befehle, interaktive Programme, Dateibearbeitung und Datentransfer
- Nur-Lesen-, Standard- oder freigabefreier Modus, Berechtigungen je Werkzeugkategorie, Befehlsregeln und zusätzliche Prüfung destruktiver oder zugangsdatenbezogener Befehle
- Bildanhänge, Gesprächsverzweigungen, bearbeitbare Nachrichten und wartende Folgefragen
- Parallele Unteragenten, Hintergrundaufgaben und Fortsetzung unterbrochener Aufgaben
- Codex und Claude Code über ACP sowie Starter für OpenCode, Antigravity, Cursor, Grok Build, GitHub Copilot CLI, Qwen Code und Kimi CLI *(Plugin)*
- MCP-Server über stdio, Streamable HTTP oder älteres SSE
- Externe MCP-Steuerung: Editoren und andere KI-Werkzeuge nutzen gespeicherte Verbindungen über OxideTerm mit widerrufbaren Rechten je Werkzeuggruppe
- [Agent Skills](../../docs/agent-skills.md) (`SKILL.md`) mit `/skill-name`-Vervollständigung
- Markdown-Wissensbasis mit BM25- und HNSW-Vektorsuche, CJK-Tokenisierung und Mermaid-Vorschau

### Sicherheit

- App-Sperre mit Touch ID (macOS) oder Windows Hello (Windows), während Verbindungen weiterlaufen
- Gespeicherte sudo-/su-Passwörter bei Abfragen anbieten, begrenzt auf lokalen Rechner, Verbindung oder Host-Muster; optionales TOTP für zweistufige Abfragen
- Aktionsaudit mit Filtern, Aufbewahrungsgrenzen und JSON-/CSV-Export
- Verschlüsselte Sitzungsaufzeichnung mit Wiedergabe, Positionssuche und Geschwindigkeitssteuerung
- Berechtigungen vor Plugin-Aktivierung prüfen

### Synchronisierung und Sicherung

- Cloud-Synchronisierung über WebDAV, S3-kompatible Speicher einschließlich Alibaba Cloud OSS, Git-Repository, GitHub Gist, Dropbox, OneDrive, Google Drive oder HTTP JSON
- Synchronisierte Daten wählen, Änderungen mehrerer Geräte zusammenführen und Konflikte einzeln lösen
- Wiederherstellbare Sicherungen und Wiederaufnahme unterbrochener Synchronisierungen
- Verschlüsselte `.oxide`-Pakete für Verbindungen, Weiterleitungen, Einstellungen, Schnellbefehle und Schlüssel; beim Import überspringen, umbenennen, ersetzen oder zusammenführen
- Portabler Betrieb aus einem Ordner mit eigenem verschlüsseltem Schlüsselspeicher
- App-interne Updates über Stable- oder Beta-Kanal

### Personalisierung

- Helles, dunkles oder Systemdesign mit getrennten App-/Terminal-Themes und Theme-Editor
- Hintergrundbilder, Animationen und Videos sowie erzeugter Nebel, Partikel, Meteore und Wasserkaustiken; zusätzliche Medienpakete *(Plugin)*
- Fenstertransparenz und Eckenstile
- Schriftstapel mit eigenen CJK-Schriften, Ligaturen und Gewichten sowie unabhängiger Editortypografie
- Oberflächenskalierung, Cursorstil, Innenabstände und Bewegungseinstellungen
- Eigene Tastenkürzel und durchsuchbare, neu anordenbare Einstellungen
- 16 Oberflächensprachen, IME-Eingabe und bidirektionaler Text

### Plugins

| Typ | Ausführung | Zugriff |
|---|---|---|
| **Manifest** | Deklarative Erweiterung | Keiner; kein Code wird ausgeführt |
| **WASM** | Wasmtime/WASI oder Hilfsprozess | Nur gewährte Host-Fähigkeiten |
| **Prozess** | Gewöhnlicher lokaler Prozess | Zugriff wie ein lokales Programm; keine Betriebssystem-Sandbox |

Prozess-Plugins nur aus vertrauenswürdigen Quellen installieren. Plugins für OxideTerm 1.x können noch erscheinen, werden von 2.x jedoch nicht ausgeführt.

### Kommandozeilenwerkzeug

Installieren Sie `oxideterm` unter **Einstellungen → Allgemein → CLI Companion**. Es teilt die App-Konfiguration für Prüfung, Skripte und Sicherung ohne Fenster oder öffnet neue Tabs aus einer Shell. Änderungen lassen sich mit `--dry-run` planen, gelten erst mit `--yes` und behalten eine Rückrollsicherung.

```bash
oxideterm terminal --cwd ~/project
oxideterm doctor --strict
oxideterm connections search prod
oxideterm forwards list --format json
oxideterm oxide export ./profile.oxide --connection prod --password-stdin
```

Shell-Vervollständigung für Bash, Zsh, Fish, PowerShell und Elvish. Alle Befehle stehen im [CLI-Handbuch (Englisch)](../../docs/user-guide/en/cli.md).

---

<a id="install"></a>

## Installation

Laden Sie OxideTerm aus der [neuesten Veröffentlichung](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest) herunter.

| Betriebssystem | x64 | ARM64 |
|---|---|---|
| **macOS** | DMG (Intel) | DMG (Apple Silicon) |
| **Windows** | Installationsprogramm (`.exe`) · Portabel (`.zip`) | Installationsprogramm (`.exe`) · Portabel (`.zip`) |
| **Linux** | AppImage · `.deb` · `.rpm` | AppImage · `.deb` · `.rpm` |

Die Release-Seite enthält außerdem portable Archive, Signaturen und `sha256sums.txt` zur Downloadprüfung.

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

Wenn Sie den `.exe`-Installer manuell ausführen und SmartScreen eine Warnung anzeigt, wählen Sie **Weitere Informationen → Trotzdem ausführen**.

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

### Wenn das Fenster nicht gezeichnet wird

Setzen Sie `OXIDETERM_RENDER_PROFILE=compatibility` in der Umgebung und starten Sie OxideTerm neu.

### Erste Schritte

1. Öffnen Sie den **Verbindungsmanager** und fügen Sie einen Server hinzu oder importieren Sie Hosts aus `~/.ssh/config`.
2. Verbinden Sie sich, um ein Terminal zu öffnen.
3. Öffnen Sie vom selben Server aus SFTP, Weiterleitungen oder die IDE.
4. Für OxideSens fügen Sie in den **Einstellungen** einen KI-Anbieter hinzu.

Die [Dokumentation](https://oxideterm.app) erläutert weitere Funktionen. Zum Selbstbauen siehe [Aus dem Quellcode bauen](#build-from-source).

---

## Datenschutz und Sicherheit

- Passwörter und Schlüssel liegen im Systemschlüsselbund (macOS Keychain, Windows Credential Manager oder libsecret unter Linux). KI-Schlüssel werden nicht protokolliert.
- Geheimnisse im Speicher werden beim Freigeben mit zeroize gelöscht.
- Host-Schlüssel werden bei Erstkontakt vertraut und mit `~/.ssh/known_hosts` geprüft; geänderte Schlüssel werden abgelehnt.
- Text an KI-Anbieter durchläuft zuerst die Maskierung von Zugangsdaten.
- Sitzungsaufzeichnung ist standardmäßig aus, lokal verschlüsselt, nicht Teil der Cloud-Synchronisierung und erfasst keine Tastatureingaben.
- Benachrichtigungen und Audit sind standardmäßig aus. Nach Aktivierung bleiben Daten lokal, sensible Details verschlüsselt; erfasst werden nur Vorgänge innerhalb OxideTerms.
- `.oxide`-Pakete nutzen ChaCha20-Poly1305 mit Argon2id-Schlüsselableitung (256 MB Speicher, 4 Iterationen).

---

<a id="faq"></a>

## Häufige Fragen (FAQ)

- **Erfordert OxideTerm ein Konto, Telemetrie oder KI?**
  Nein. Es gibt weder Konten noch Telemetrie, und OxideSens AI ist standardmäßig deaktiviert. Mit `--offline` (oder dem Offline-Modus in den Einstellungen) werden Update-Prüfungen, Versionshistorie und Plugin-Marktplatz-Anfragen abgeschaltet, während lokale und Intranet-Verbindungen weiterlaufen.
- **Wo werden Passwörter und private Schlüssel gespeichert?**
  Zugangsdaten landen im System-Schlüsselbund (macOS Keychain, Windows Credential Manager oder Linux libsecret), und Geheimnisse im Arbeitsspeicher werden beim Freigeben genullt. Normale Einstellungsdateien enthalten nur unkritische Metadaten und sichere Referenzen.
- **Kann ich bestehende Hosts importieren?**
  Ja. Importieren Sie direkt aus `~/.ssh/config`, SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell, XTerminal, PuTTY und `.oxide`-Paketen mit Vorschau vor dem Speichern.
- **Was tun, wenn das Fenster nicht gerendert wird oder leer bleibt?**
  Starten Sie OxideTerm mit `OXIDETERM_RENDER_PROFILE=compatibility` und prüfen Sie die [Fehlerbehebung](../user-guide/en/troubleshooting.md) für GPU-, Wayland/X11- und IME-Hinweise.
- **Wo finde ich CLI-, Plugin-API- und MCP-Dokumentation?**
  Siehe [CLI-Referenz](../user-guide/en/cli.md), [Plugin-Entwicklung & API-Leitfaden](../user-guide/en/plugin-development.md), [KI- & MCP-Leitfaden](../user-guide/en/ai-and-mcp.md) sowie das vollständige [Benutzerhandbuch](../user-guide/en/README.md).

---

<a id="build-from-source"></a>

## Aus dem Quellcode bauen

Benötigt werden Rust (rustup installiert die in `rust-toolchain.toml` festgelegte Toolchain) und eine GPUI-fähige Desktop-Umgebung.

```bash
# Run the app
cargo run

# Build the oxideterm CLI
./scripts/build/build-cli.sh

# Build the optional Linux remote agent
./scripts/build/build-agent.sh
```

Mit Nix: `nix build .#oxideterm`, `nix run .#oxideterm` oder `nix develop`. Die CLI wird unter `crates/app/oxideterm-gpui-app/resources/cli-bin/<target-triple>/oxideterm` abgelegt.

### Aufbau

Auf dem Desktop laufen Oberfläche, Terminalsitzungen und SSH im selben Rust-Prozess. Der optionale Remote-Agent und die Plattformhilfsprogramme laufen separat. Der Terminalemulator verarbeitet die Ausgabe von PTY oder SSH für die gemeinsame GPUI-Zeichenfläche. Die Browserversion nutzt denselben Emulator, dieselbe Zeichenfläche und dieselbe Arbeitsbereichsoberfläche, aber eigene Transportwege.

`NodeRouter` verteilt Verbindungen aus dem DashMap-Pool `SshConnectionRegistry`. Terminalbereiche, SFTP, Weiterleitungen und Editor teilen eine Verbindung je Server, außer ein Terminal nutzt eine eigene. Die Zustände sind `connecting → active → idle → link_down → reconnecting`. Bei Sprunghost-Ausfall wechseln nachgelagerte Server zu `link_down`. Jede Weiterleitungsregel besitzt einen Listener. Nach Wiederverbindung werden SFTP-Sitzungen neu bezogen; Vorgänge der alten Verbindung werden nie stillschweigend übertragen.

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

Weiterlesen (Englisch): [Entwicklungsleitfaden](../../docs/development/README.md), [Crate-Übersicht](../../docs/development/crate-map.md) und [Architektur](../../docs/user-guide/en/architecture.md).

---

## Mitwirken

Beiträge zu Code, Dokumentation, Übersetzungen, Plugins, Tests und Fehlerreproduktionen sind willkommen. Größere Änderungen zuerst als Issue besprechen. [CONTRIBUTING.md](../../docs/CONTRIBUTING.md) erklärt Pull Requests.

Ein Diagnosepaket mit maskierten sensiblen Daten erleichtert die Fehlerbehebung:

```bash
oxideterm report --bundle ./oxideterm-report.zip
```

Aus dem Quellcode verwenden Sie stattdessen `cargo run -p oxideterm-cli -- report --bundle ./oxideterm-report.zip`.

### Mitwirkende

Vielen Dank an alle, die OxideTerm verbessern.

<p align="center">
  <a href="https://github.com/AnalyseDeCircuit/oxideterm/graphs/contributors">
    <img src="https://contrib.rocks/image?repo=AnalyseDeCircuit/oxideterm" alt="Mitwirkende bei OxideTerm">
  </a>
</p>

---

## Danksagungen

OxideTerm baut auf folgenden Open-Source-Projekten auf:

- [russh](https://github.com/warp-tech/russh) und [aws-lc-rs](https://github.com/aws/aws-lc-rs): SSH und Kryptografie
- [GPUI](https://gpui.rs/): GPU-Oberflächenframework des Zed-Editors
- [Alacritty](https://github.com/alacritty/alacritty): Grundlage für die Bildschirmverwaltung, das native PTY und die Referenztests der [OxideTerm-Terminal-Engine](../../crates/terminal/oxideterm-terminal-engine/UPSTREAM.md)
- [portable-pty](https://github.com/wez/wezterm/tree/main/pty): lokale Shells, unter Windows mit ConPTY
- [Tokio](https://tokio.rs): asynchrone Laufzeit
- [Wasmtime](https://wasmtime.dev/): führt WASM-Plugins aus
- [tree-sitter](https://tree-sitter.github.io/): Syntaxhervorhebung im Editor

---

## Links

- [LINUX DO](https://linux.do/)

---

## Lizenz

OxideTerm steht unter [GPL-3.0-only](../../LICENSE), ohne zusätzliche Einschränkungen. Abhängigkeitshinweise: [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md) und [NOTICE](../../NOTICE).

OxideTerm nur auf eigenen oder ausdrücklich freigegebenen Systemen verwenden. Der vollständige Rechtshinweis steht in [LEGAL.md](../../LEGAL.md).

## Star History

<a href="https://www.star-history.com/?repos=AnalyseDeCircuit%2Foxideterm&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
 </picture>
</a>
