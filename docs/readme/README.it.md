<div align="center">

<img src="../../docs/media/readme-header/en.png" alt="OxideTerm — Un client SSH nativo e gratuito per lavorare sui server remoti." width="920">

---

[![Ultima versione](https://img.shields.io/github/v/release/AnalyseDeCircuit/oxideterm?label=release)](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest)
[![Piattaforme](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue)](#install)
[![Licenza](https://img.shields.io/badge/license-GPL--3.0-blue)](../../LICENSE)
[![Community LINUX DO](https://img.shields.io/badge/LINUX-DO-FFB003.svg)](https://linux.do/)
[![WeChat](https://img.shields.io/badge/WeChat-Join-07C160?logo=wechat&logoColor=white)](https://github.com/AnalyseDeCircuit/oxideterm/issues/752)
[![OxideTerm Mobile](https://img.shields.io/badge/OxideTerm%20Mobile-iOS%20%26%20Android-E26722?logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZmlsbD0iI2ZmZmZmZiIgZD0iTTguNSAyaDdsMS44IDEuOC00LjEgNC4xSDkuOEw2LjIgNC4zIDguNSAyem0xMC4yIDMuMkwyMC41IDd2OC41bC00LjItMi40VjguNWwyLjQtMy4zek0zLjUgOC41bDQuMiAyLjR2NC42bC0yLjQgMy4zTDMuNSAxN1Y4LjV6bTE0LjMgMTEuMkwxNS41IDIyaC03bC0xLjgtMS44IDQuMS00LjFoMy40bDMuNiAzLjZ6Ii8%2BPC9zdmc%2B)](https://github.com/AnalyseDeCircuit/OxideTerm-mobile)
[![Stelle](https://img.shields.io/github/stars/AnalyseDeCircuit/oxideterm?style=social)](https://github.com/AnalyseDeCircuit/oxideterm/stargazers)

[**Scarica**](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest) ·
[**Documentazione**](https://oxideterm.app) ·
[**Registro delle modifiche**](../../.github/release-notes/stable-changelog.md) ·
[**FAQ**](#faq) ·
[**Segnala un problema**](https://github.com/AnalyseDeCircuit/oxideterm/issues)

[English](../../README.md) | [简体中文](README.zh-Hans.md) | [繁體中文](README.zh-Hant.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | [Français](README.fr.md) | [Deutsch](README.de.md) | [Español](README.es.md) | [Italiano](README.it.md) | [Português](README.pt-BR.md) | [Tiếng Việt](README.vi.md) | [Bahasa Indonesia](README.id.md) | [Türkçe](README.tr.md) | [Polski](README.pl.md) | [Русский](README.ru.md) | [Українська](README.uk.md) | [العربية](README.ar.md)

<img src="../../docs/screenshots/dashboard.png" alt="Dashboard topologica delle connessioni con statistiche del pool locale e nodi SSH, Mosh e RDP attivi" width="920">

</div>

---

## Che cos’è OxideTerm

OxideTerm è un client SSH nativo, gratuito e open source per macOS, Windows e Linux. Lavorare su un server di solito significa destreggiarsi tra più applicazioni: PuTTY o Xshell per il terminale, WinSCP per i file, VS Code per modificare la configurazione e qualcos’altro per tenere d’occhio il carico. Tanti cambi di finestra e tanta memoria. OxideTerm mette tutto in un’unica finestra. Collegati a un server e trovi subito terminali, file, port forwarding, editor di codice e monitoraggio dell’host, con un assistente IA quando serve. È disegnato nativamente sulla GPU, usa meno di 100 MB a riposo ed è rapido ad aprirsi, a passare da una vista all’altra e a scorrere.

## Perché scegliere OxideTerm

- **Porta con te i tuoi host.** Importa da `~/.ssh/config` oppure da SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell e XTerminal, con anteprima prima del salvataggio.
- **Funziona ovunque, si collega a tutto.** macOS, Windows e Linux (x64, ARM64, RISC-V, LoongArch64), oltre a [iOS e Android](https://github.com/AnalyseDeCircuit/OxideTerm-mobile). SSH, SFTP, RDP/VNC/SPICE, Mosh, Eternal Terminal, Docker, seriale, Telnet e BLE, dai vecchi server OpenSSH al KEX post-quantistico e a SM2/SM3/SM4 (GMSSL).
- **Manutenzione attiva e aggiornamenti regolari.**
- **Leggero sulla memoria.** Disegnato sulla GPU con [GPUI](https://gpui.rs/), il framework alla base di Zed. Niente Electron, niente WebView, niente GC. Circa 81 MB a riposo su macOS e 24 MB su Windows, con scrollback compresso.
- **Su misura per te.** Temi separati per app e terminale, editor di temi integrato, effetto vetro smerigliato, sfondi immagine e video e fino a 16 riquadri divisi per scheda.
- **Pronto per l’offline, IA facoltativa.** Un interruttore, o l’opzione `--offline`, disattiva i controlli degli aggiornamenti, la cronologia delle versioni e le richieste al marketplace dei plugin, mentre le connessioni locali e intranet continuano a funzionare: ideale per reti isolate. L’IA resta disattivata finché non la attivi. Nessun account e nessuna telemetria, in ogni caso.
- **Pensato per gli agenti di programmazione.** Claude Code e Codex si collegano tramite ACP, le altre CLI per agenti si avviano con un clic e, tramite MCP, gli agenti possono leggere i terminali aperti e collegarsi agli host con permessi revocabili. Inclusi skill `SKILL.md` e un IDE remoto integrato.

<details>
<summary><b>Memoria a confronto con OxideTerm 1.x</b></summary>

Memoria a riposo prima e dopo il passaggio da Tauri (1.x) a GPUI nativo (2.0). I dati di 1.x includono i processi WebView.

| Piattaforma | 1.x (Tauri) | 2.0 (nativo) | Riduzione |
|---|---:|---:|---:|
| macOS | 318.7 MB | 81.3 MB | 74% |
| Windows | 182.4 MB | 23.5 MB | 87% |

![Memoria a riposo di OxideTerm 1.x e 2.0 nei monitor dei processi](../../docs/screenshots/oxideterm-memory-comparison.png)

</details>

<details>
<summary><b>Memoria della cronologia del terminale a confronto con xterm.js (stima)</b></summary>

Per 20 terminali con un milione di righe di cronologia ciascuno, la memoria stimata per i dati delle righe è di **3,28 GiB** con OxideTerm contro **26,82 GiB** con xterm.js, l’**87,8%** in meno.

![Per 20 milioni di righe si stimano 26,82 GiB con xterm.js e 3,28 GiB con OxideTerm, l’87,8% in meno.](../../docs/screenshots/oxideterm-scrollback-comparison.png)

- **xterm.js 6.0.0** · [tre interi a 32 bit per cella](https://github.com/xtermjs/xterm.js/blob/6.0.0/src/common/buffer/BufferLine.ts#L18-L61) · `120 × 3 × 4 = 1,440 B`
- **OxideTerm 2.5.3** · [un’intestazione di 56 byte](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/grid/row.rs#L14-L34) + [120 byte di testo](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/term/cell/history.rs#L321-L335) · `56 + 120 = 176 B`

La stima si riferisce a un sistema a 64 bit con 120 colonne riempite di caratteri ASCII nello stile predefinito, senza ripetizioni a fine riga. Sono esclusi i costi aggiuntivi degli oggetti JavaScript e dell’allocatore di memoria, la capacità inutilizzata e le risorse di rendering. I caratteri Unicode e gli stili possono cambiare il risultato.

</details>

---

## Schermate

Le schermate mostrano connessioni, porte in ascolto, file e contenuti dell’editor di esempio.

### Schermata iniziale

Riapri una connessione salvata, apri un terminale locale o importa connessioni dalla schermata iniziale.

![Schermata iniziale di OxideTerm con connessioni salvate e azioni rapide](../../docs/screenshots/welcome.png)

### Area di lavoro mista

Un terminale SSH, un terminale locale, note Markdown e SFTP nella stessa scheda. Combina pagine di server diversi e del tuo computer in un massimo di 16 pannelli.

![Area di lavoro a quattro pannelli con SSH, un terminale locale, note e SFTP](../../docs/screenshots/mixed-workspace.png)

### Gestore connessioni

Organizza le connessioni salvate in gruppi e importale dalla configurazione SSH o da altri client.

![Gruppi di host di esempio nel gestore connessioni](../../docs/screenshots/session-manager.png)

### Terminale

Una sessione SSH. La barra laterale elenca gli strumenti del server: altri terminali, SFTP, IDE e inoltro porte.

![Terminale SSH con output a colori e azioni di connessione nella barra laterale](../../docs/screenshots/terminal/SSHTERMINAL.png)

### File

Cartelle locali e remote affiancate, con la coda dei trasferimenti sotto.

![Gestore SFTP a due pannelli con coda dei trasferimenti](../../docs/screenshots/sftp/sftp.png)

### IDE

Apri un progetto remoto e modificane i file nelle schede.

![Progetto remoto nell’IDE integrato](../../docs/screenshots/miniIDE/miniide.png)

### Inoltro porte

OxideTerm elenca le porte in ascolto sul server. Inoltrale con un clic o usa un inoltro rapido per strumenti come Jupyter.

![Schermata di inoltro con opzioni rapide e l’elenco delle porte in ascolto sul server](../../docs/screenshots/PORTFORWARD/PORTFORWARD.png)

### Desktop remoto

Apri un desktop RDP in una scheda. I controlli in basso permettono di regolare le dimensioni dello schermo o riconnettersi.

![Desktop RDP nell’area di lavoro di OxideTerm](../../docs/screenshots/rdp-desktop.png)

### Gestore dei plugin

Gestisci i plugin installati e sfoglia il catalogo.

![Gestore dei plugin con elenco di quelli installati e filtri per categoria](../../docs/screenshots/plugin-manager.png)

### Sincronizzazione cloud

Controlla lo stato e la cronologia della sincronizzazione cifrata sul tuo server.

![Panoramica della sincronizzazione con versioni e attività recenti di esempio](../../docs/screenshots/cloud-sync.png)

<details>
<summary><b>Guarda come modificare un file in un container Docker</b></summary>

![Modifica e salvataggio di un file in un container Docker con OxideTerm](../../docs/media/container-file-edit.gif)

</details>

---

## Funzionalità

Le voci segnate *(plugin)* si installano dal marketplace dei plugin nell’app.

### Spazio di lavoro

- Gestore connessioni con ricerca, ordinamento, gruppi, importazione/esportazione, gruppi annidati, etichette, colori, icone e note
- Importazione da `~/.ssh/config` con blocchi `Match`, catene `ProxyJump` e `RemoteCommand`; host importati mantenuti aggiornati
- Importazione da SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell e XTerminal (SSH), con anteprima prima del salvataggio
- Filtri delle schede: tutte, pagine globali, terminali locali o un server; le sessioni nascoste restano attive
- Fino a 16 pannelli per scheda combinando terminali, SFTP, IDE, inoltri, note, impostazioni e desktop remoti
- Finestre separate: sposta una scheda in una finestra propria e riportala indietro senza interrompere le sessioni
- Disponi 2–16 terminali aperti in una griglia senza riconnetterli
- Tavolozza comandi per azioni e connessioni salvate, e modalità Zen per concentrarsi su una pagina
- Profili di terminale locale con shell, cartella iniziale e icona proprie
- Ripristino di spazio di lavoro, dimensioni, schermo intero e posizione sui monitor all’avvio

### Terminale

- Rilevamento delle shell locali: Unix, Prompt dei comandi, Windows PowerShell, PowerShell Core, Git Bash e Nushell
- Pannelli con separatori trascinabili; quelli locali nuovi ereditano la cartella di lavoro
- Ricerca con regex, maiuscole/minuscole e query multilinea, indipendente per pannello
- Integrazione Bash, Zsh, Fish, Nushell e PowerShell: cartelle, codici di uscita e marcatori comandi, installabile sui server dall’app
- Comprimi l’output dei comandi terminati conservandone lo stato di uscita
- Barra comandi con inserimento su più righe, cronologia, completamento dei comandi integrato e personalizzato e comandi rapidi
- Suggerimenti approssimati dalla cronologia e cronologia persistente per connessione opzionale
- Modalità di digitazione libera per modificare il comando attuale con il mouse
- Modifica gli incolli multilinea prima dell’invio, con annullamento e rimozione dei delimitatori dei blocchi di codice
- Trigger su testo o regex: invia input, esegui comandi rapidi, avvia programmi o crea azioni cliccabili dai risultati
- Colori semantici per output senza stile: errori, stati Git, permessi, indirizzi e date; evidenziazione per parole e regex
- URL e percorsi cliccabili, timestamp per riga al millisecondo e indicatori di output non letto nelle schede
- Grafica Sixel e Kitty, incluse animazioni Kitty
- Controllo nativo `tmux -CC` con disposizione dei pannelli e separatori trascinabili
- Gruppi di input sincronizzato e invio di testo o esadecimale con ritmo, intervalli e ripetizioni
- Comandi rapidi con gruppi, elementi fissati, parametri testuali, a scelta o segreti e regole di visibilità per host
- [Log di sessione](../user-guide/en/desktop.md#session-logs) aggiornati durante la connessione, con modelli per i nomi dei file, limiti di dimensione e conservazione e codici ANSI facoltativi
- Registrazioni `.cast` con lettore integrato
- Copia, taglia e incolla sulle selezioni di Vim, Neovim o Emacs, localmente e nelle sessioni SSH supportate
- Sequenze Backspace/Delete e codifiche del testo per connessione

### Connessioni

- Accesso SSH con password, chiavi private, certificati OpenSSH, chiavi gestite, agente SSH, richieste interattive da tastiera o Kerberos
- Agente SSH rilevato o endpoint personalizzato (`SSH_AUTH_SOCK` su macOS/Linux, `\\.\pipe\openssh-ssh-agent` su Windows), e inoltro agente
- Chiavi Ed25519, RSA ed ECDSA, cifratura ChaCha20-Poly1305 e AES-GCM, ordine algoritmi regolabile e compatibilità con server datati
- Codici TOTP generati e inseriti a richieste corrispondenti, sul server o su qualsiasi host di salto
- Chiavi FIDO (`ed25519-sk`, `ecdsa-sk`) con richieste di PIN e tocco *(plugin)*
- Catene di host di salto con accessi separati, proxy HTTP CONNECT/SOCKS5 e ProxyCommand
- Riconnessione con periodo di tolleranza: ripristina inoltri, riprende trasferimenti e riapre file dell’editor sulla nuova connessione
- Connessione condivisa per server o autenticazione separata per ogni nuovo terminale
- Inoltro X11 attendibile o non attendibile
- Connessioni temporanee senza salvataggio e link `ssh://`, `telnet://`, `mosh://`, `rdp://` e `vnc://` che aprono l’app
- Mosh con previsione adattiva dell’eco locale *(plugin)*
- Eternal Terminal (ET) con avvio tramite SSH, sessioni persistenti ai cambi di rete, jump host e inoltro porte locale e inverso *(plugin)*
- Telnet con negoziazione opzioni, proxy e fine riga configurabile
- Seriale: baud, bit dati, parità, bit di stop, controllo flusso, input/output esadecimale e controlli Break, DTR e RTS
- Terminali Bluetooth LE tramite Nordic UART Service o caratteristiche GATT personalizzate

### File e trasferimenti

- Gestore locale/remoto a due pannelli con preferiti, completamento percorsi e viste elenco o albero
- Segnalibri abbinati locali/remoti per connessione
- Coda parallela con limiti di velocità, tempo residuo, pausa, ripresa e nuovi tentativi; SFTP interrotti ripristinati in pausa dopo riavvio
- Sovrascrivi, salta o rinomina nei conflitti, per un file o tutti
- SFTP con ripiego automatico su SCP se manca il sottosistema SFTP
- Connessioni SFTP autonome e trasferimenti server-server tramite l’app
- FTP e FTPS esplicito
- Trascina file nel terminale SSH per caricarli nella sua cartella corrente
- `trz`/`tsz` (trzsz) e `rz`/`sz` (ZMODEM) dalla shell remota; XMODEM, YMODEM e ZMODEM sulle connessioni seriali
- Anteprime di testo, codice, Markdown, immagini, audio, video, esadecimale e font
- Visualizzatori PDF, SQLite, certificati e binari *(plugin)*
- Dal terminale alla stessa cartella SFTP e invio della cartella SFTP al terminale

### Editor e IDE

- IDE remoto via SFTP, semplici comandi shell o agente remoto con indice simboli, completamento e controllo modifiche dei file
- Converti un terminale inattivo in IDE con lo stesso utente, contenitore e cartella
- Schede, albero con selezione multipla, ricerca nel progetto e sostituzione con regex e gruppi di cattura
- File fino a 100 MiB conservando codifica, BOM e fine riga
- Salvataggi sicuri con conflitti e salvataggio automatico opzionale al cambio scheda
- Ripristino dei file aperti e modifiche non salvate dopo riavvio
- Viste Git per rami, worktree, staging, cronologia, commit avanti/indietro e stati merge/rebase
- Rilevamento ed esecuzione delle attività del progetto
- Evidenziazione integrata per 15 linguaggi e oltre 20 aggiuntivi via plugin *(plugin)*
- Anteprima Markdown con tabelle, formule e note a piè di pagina

### Inoltro porte e rete

- Inoltri locali, remoti e dinamici SOCKS5, con regole salvate avviabili con la connessione
- Rilevamento delle porte in ascolto e inoltro con un clic
- Tunnel SSH autonomi senza terminale, avviabili anche con l’app
- Ripristino degli inoltri alla riconnessione; le regole fermate manualmente restano ferme
- Proxy globale e certificati fidati del sistema, incluse CA aziendali, per le richieste dell’app
- Topologia delle connessioni e debug occasionale dei socket

### Desktop remoto

- RDP e VNC con tastiera, mouse, appunti, scala e riconnessione *(plugin)*
- RDP su più monitor con profili di qualità rete *(plugin)*
- VNC tramite VeNCrypt TLS *(plugin)*
- RDP e VNC tramite host di salto SSH *(plugin)*
- Applicazioni WSLg nel visualizzatore integrato (Windows)

### Strumenti host

- Su macchina locale e qualsiasi server SSH
- CPU, memoria, swap, dischi, rete, carico e latenza con grafici storici
- Processi (segnali, pausa/ripresa, nice), servizi (systemd, launchd, BSD, Windows), attività pianificate e pacchetti; aggiornamenti e disinstallazioni winget su Windows
- Log con preset e monitoraggio continuo, porte in ascolto con avvisi di esposizione e filesystem con avvisi di spazio insufficiente
- Container Docker: stato, porte, avvio, arresto, riavvio e log
- Monitoraggio GPU/NPU per NVIDIA, AMD ROCm, Hygon DCU, Huawei Ascend, Intel XPU, Moore Threads MUSA e Cambricon
- Sessioni tmux, Zellij e Herdr: collega, crea, dividi e rinomina
- Dashboard del pool e della matrice connessioni; latenza SSH nella barra del terminale

### IA OxideSens

- OpenAI (Responses API inclusa), Anthropic, Gemini, DeepSeek, xAI Grok, Xiaomi MiMo, Ollama o endpoint compatibili OpenAI, con regolazione dello sforzo di ragionamento
- Contesto da terminali, file e impostazioni selezionati; strumenti per comandi, programmi interattivi, modifica file e trasferimento dati
- Modalità sola lettura, predefinita o senza approvazione, permessi per categoria, politiche comandi e revisione aggiuntiva per azioni distruttive o credenziali
- Immagini allegate, ramificazioni delle conversazioni, modifica messaggi e richieste successive in coda
- Sottoagenti paralleli, attività in background e ripresa dopo interruzioni
- Codex e Claude Code via ACP; avvio di OpenCode, Antigravity, Cursor, Grok Build, GitHub Copilot CLI, Qwen Code e Kimi CLI *(plugin)*
- Server MCP via stdio, Streamable HTTP o SSE precedente
- Controllo MCP esterno per usare connessioni salvate da editor e altri strumenti IA, con permessi revocabili per gruppo
- [Agent Skills](../../docs/agent-skills.md) (`SKILL.md`) con completamento `/skill-name`
- Note Markdown con ricerca BM25 e vettoriale HNSW, tokenizzazione CJK e diagrammi Mermaid nelle anteprime

### Sicurezza

- Blocco con Touch ID (macOS) o Windows Hello (Windows), mantenendo le connessioni attive
- Password sudo/su salvate proposte alle richieste, limitate a macchina locale, connessione o schema host; TOTP opzionale per richieste in due passaggi
- Audit con filtri, conservazione ed esportazione JSON o CSV
- Registrazioni cifrate con riproduzione, ricerca temporale e velocità regolabile
- Revisione dei permessi prima di attivare ogni plugin

### Sincronizzazione e backup

- WebDAV, archiviazione compatibile S3 (Alibaba Cloud OSS incluso), repository Git, GitHub Gist, Dropbox, OneDrive, Google Drive o HTTP JSON
- Scegli cosa sincronizzare, unisci modifiche tra dispositivi e risolvi ogni conflitto
- Backup per ripristino e recupero da sincronizzazioni interrotte
- Pacchetti `.oxide` cifrati per connessioni, inoltri, impostazioni, comandi rapidi e chiavi; salta, rinomina, sostituisci o unisci all’importazione
- Modalità portatile da una cartella con archivio chiavi cifrato proprio
- Aggiornamenti nell’app tramite canali stabile o beta

### Personalizzazione

- Aspetto chiaro, scuro o di sistema, temi separati per app e terminale ed editor di temi
- Sfondi con immagini, animazioni e video; effetti di nebbia, particelle, meteore e caustiche acquatiche e pacchetti multimediali aggiuntivi *(plugin)*
- Opacità e stili degli angoli delle finestre
- Liste di font con caratteri CJK dedicati, legature e pesi, e tipografia separata per l’editor
- Scala interfaccia, stile cursore, spazi interni e animazioni
- Scorciatoie personalizzate e impostazioni ricercabili e riordinabili
- 16 lingue di interfaccia, input IME e testo bidirezionale

### Plugin

| Tipo | Esecuzione | Accesso |
|---|---|---|
| **Manifesto** | Estensione dichiarativa | Nessuno; non esegue codice |
| **WASM** | Wasmtime/WASI o processo ausiliario | Solo capacità autorizzate dall’host |
| **Processo** | Normale programma locale | Accesso di un programma locale; nessuna sandbox del sistema operativo |

Installa plugin di processo solo da fonti fidate. Quelli per OxideTerm 1.x possono comparire nell’elenco, ma 2.x non li esegue.

### Strumento a riga di comando

Installa `oxideterm` da **Impostazioni → Generale → CLI Companion**. Condivide la configurazione dell’app per verifiche, script e backup senza finestra, o per aprire schede da una shell. Le modifiche si pianificano con `--dry-run`, si applicano solo con `--yes` e conservano un backup reversibile.

```bash
oxideterm terminal --cwd ~/project
oxideterm doctor --strict
oxideterm connections search prod
oxideterm forwards list --format json
oxideterm oxide export ./profile.oxide --connection prod --password-stdin
```

Completamento per Bash, Zsh, Fish, PowerShell ed Elvish. La [guida CLI (inglese)](../../docs/user-guide/en/cli.md) elenca tutti i comandi.

---

<a id="install"></a>

## Installazione

Scarica OxideTerm dall’[ultima versione](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest).

| Sistema operativo | x64 | ARM64 |
|---|---|---|
| **macOS** | DMG (Intel) | DMG (Apple Silicon) |
| **Windows** | Programma di installazione (`.exe`) · Portatile (`.zip`) | Programma di installazione (`.exe`) · Portatile (`.zip`) |
| **Linux** | AppImage · `.deb` · `.rpm` | AppImage · `.deb` · `.rpm` |

La pagina della versione include archivi portatili, firme e `sha256sums.txt` per verificare il download.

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

Se avvii manualmente il programma di installazione `.exe` e SmartScreen mostra un avviso, scegli **Ulteriori informazioni → Esegui comunque**.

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

### Se la finestra non viene disegnata

Imposta `OXIDETERM_RENDER_PROFILE=compatibility` nell’ambiente e riavvia OxideTerm.

### Primi passi

1. Apri il **gestore connessioni** e aggiungi un server, o importa host da `~/.ssh/config`.
2. Connettiti per aprire un terminale.
3. Dallo stesso server, apri SFTP, inoltri o IDE.
4. Per OxideSens, aggiungi un fornitore IA nelle **Impostazioni**.

La [documentazione](https://oxideterm.app) descrive il resto. Per compilare, vedi [Compilare dai sorgenti](#build-from-source).

---

## Privacy e sicurezza

- Password e chiavi salvate nel portachiavi di sistema (macOS Keychain, Windows Credential Manager o libsecret su Linux). Le chiavi IA non entrano nei log.
- I segreti in memoria vengono azzerati con zeroize al rilascio.
- Chiavi host accettate al primo uso e confrontate con `~/.ssh/known_hosts`; i cambiamenti vengono rifiutati.
- Il testo per i fornitori IA passa prima attraverso il mascheramento delle credenziali.
- Registrazione disattivata per default, cifrata sul dispositivo, esclusa dal cloud e senza acquisizione di ciò che digiti.
- Notifiche e audit disattivati per default. Attivandoli, i dati restano sul dispositivo con dettagli sensibili cifrati e coprono solo operazioni interne a OxideTerm.
- Pacchetti `.oxide` cifrati con ChaCha20-Poly1305 e chiave Argon2id (256 MB di memoria, 4 iterazioni).

---

<a id="faq"></a>

## Domande frequenti (FAQ)

- **Serve un account, telemetria o l’IA per usarlo?**
  No. Non esistono account né telemetria e OxideSens AI è disattivato per impostazione predefinita. Con `--offline` (o la modalità offline nelle Impostazioni) disattivi controlli di aggiornamento, cronologia versioni e richieste al marketplace dei plugin mantenendo attive le connessioni locali e intranet.
- **Dove vengono salvate password e chiavi private?**
  Le credenziali vanno nel portachiavi di sistema (macOS Keychain, Gestione credenziali di Windows o libsecret su Linux) e i segreti in memoria vengono azzerati al rilascio. I normali file di configurazione conservano solo metadati non sensibili e riferimenti sicuri.
- **Posso importare i miei host esistenti?**
  Sì. Importa direttamente da `~/.ssh/config`, SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell, XTerminal, PuTTY e pacchetti `.oxide`, con anteprima prima del salvataggio.
- **Cosa fare se la finestra non si disegna o resta vuota?**
  Avvia OxideTerm con `OXIDETERM_RENDER_PROFILE=compatibility` e consulta la [guida alla risoluzione dei problemi](../user-guide/en/troubleshooting.md) per GPU, Wayland/X11 e IME.
- **Dove trovo i riferimenti di CLI, API dei plugin e MCP?**
  Vedi il [riferimento CLI](../user-guide/en/cli.md), la [guida sviluppo e API plugin](../user-guide/en/plugin-development.md), la [guida IA e MCP](../user-guide/en/ai-and-mcp.md) e la [guida utente completa](../user-guide/en/README.md).

---

<a id="build-from-source"></a>

## Compilare dai sorgenti

Servono Rust (rustup installa la toolchain fissata in `rust-toolchain.toml`) e un desktop capace di eseguire GPUI.

```bash
# Run the app
cargo run

# Build the oxideterm CLI
./scripts/build/build-cli.sh

# Build the optional Linux remote agent
./scripts/build/build-agent.sh
```

Con Nix: `nix build .#oxideterm`, `nix run .#oxideterm` o `nix develop`. La CLI viene preparata in `crates/app/oxideterm-gpui-app/resources/cli-bin/<target-triple>/oxideterm`.

### Architettura

Sul desktop, interfaccia, sessioni di terminale e SSH condividono un processo Rust. L’agente remoto opzionale e i programmi ausiliari della piattaforma vengono eseguiti separatamente. L’emulatore elabora l’output del PTY o del canale SSH e GPUI lo visualizza. La versione per browser riutilizza l’emulatore, la superficie di disegno e l’interfaccia dello spazio di lavoro, ma gestisce le connessioni in modo indipendente.

`NodeRouter` distribuisce connessioni dal pool DashMap `SshConnectionRegistry`. Terminali, SFTP, inoltri ed editor condividono una connessione per server salvo un terminale configurato per usarne una propria. Stati: `connecting → active → idle → link_down → reconnecting`. Se un host di salto fallisce, i server a valle passano a `link_down`. Ogni regola di inoltro ha il proprio listener. Dopo la riconnessione, le sessioni SFTP vengono riacquisite; le operazioni della vecchia connessione non vengono trasferite silenziosamente.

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

Approfondimenti (inglese): [sviluppo](../../docs/development/README.md), [mappa dei crate](../../docs/development/crate-map.md) e [architettura](../../docs/user-guide/en/architecture.md).

---

## Contribuire

Sono benvenuti codice, documentazione, traduzioni, plugin, test e riproduzioni di bug. Per modifiche grandi, apri prima una issue. [CONTRIBUTING.md](../../docs/CONTRIBUTING.md) spiega come preparare un PR.

Un pacchetto diagnostico con dati sensibili mascherati facilita le correzioni:

```bash
oxideterm report --bundle ./oxideterm-report.zip
```

Dai sorgenti, usa invece `cargo run -p oxideterm-cli -- report --bundle ./oxideterm-report.zip`.

### Collaboratori

Grazie a tutte le persone che contribuiscono a migliorare OxideTerm.

<p align="center">
  <a href="https://github.com/AnalyseDeCircuit/oxideterm/graphs/contributors">
    <img src="https://contrib.rocks/image?repo=AnalyseDeCircuit/oxideterm" alt="Collaboratori di OxideTerm">
  </a>
</p>

---

## Ringraziamenti

OxideTerm si basa su questi progetti open source:

- [russh](https://github.com/warp-tech/russh) e [aws-lc-rs](https://github.com/aws/aws-lc-rs): SSH e crittografia
- [GPUI](https://gpui.rs/): framework grafico GPU di Zed
- [Alacritty](https://github.com/alacritty/alacritty): base per la gestione dello schermo, la PTY nativa e i test di riferimento del [motore di terminale di OxideTerm](../../crates/terminal/oxideterm-terminal-engine/UPSTREAM.md)
- [portable-pty](https://github.com/wez/wezterm/tree/main/pty): shell locali con ConPTY su Windows
- [Tokio](https://tokio.rs): runtime asincrono
- [Wasmtime](https://wasmtime.dev/): esecuzione di plugin WASM
- [tree-sitter](https://tree-sitter.github.io/): evidenziazione sintattica dell’editor

---

## Collegamenti

- [LINUX DO](https://linux.do/)

---

## Licenza

OxideTerm usa [GPL-3.0-only](../../LICENSE), senza restrizioni aggiuntive. Gli avvisi dipendenze sono in [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md) e [NOTICE](../../NOTICE).

Usa OxideTerm solo su sistemi tuoi o con accesso autorizzato. [LEGAL.md](../../LEGAL.md) contiene l’avviso legale completo.

## Star History

<a href="https://www.star-history.com/?repos=AnalyseDeCircuit%2Foxideterm&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
 </picture>
</a>
