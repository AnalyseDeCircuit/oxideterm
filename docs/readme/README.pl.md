<div align="center">

<img src="../../docs/media/readme-header/en.png" alt="OxideTerm — wysokowydajny emulator terminala i natywny klient SSH." width="920">

---

[![Najnowsze wydanie](https://img.shields.io/github/v/release/AnalyseDeCircuit/oxideterm?label=release)](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest)
[![Platformy](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue)](#install)
[![Licencja](https://img.shields.io/badge/license-GPL--3.0-blue)](../../LICENSE)
[![Społeczność LINUX DO](https://img.shields.io/badge/LINUX-DO-FFB003.svg)](https://linux.do/)
[![WeChat](https://img.shields.io/badge/WeChat-Join-07C160?logo=wechat&logoColor=white)](https://github.com/AnalyseDeCircuit/oxideterm/issues/752)
[![OxideTerm Mobile](https://img.shields.io/badge/OxideTerm%20Mobile-iOS%20%26%20Android-E26722?logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZmlsbD0iI2ZmZmZmZiIgZD0iTTguNSAyaDdsMS44IDEuOC00LjEgNC4xSDkuOEw2LjIgNC4zIDguNSAyem0xMC4yIDMuMkwyMC41IDd2OC41bC00LjItMi40VjguNWwyLjQtMy4zek0zLjUgOC41bDQuMiAyLjR2NC42bC0yLjQgMy4zTDMuNSAxN1Y4LjV6bTE0LjMgMTEuMkwxNS41IDIyaC03bC0xLjgtMS44IDQuMS00LjFoMy40bDMuNiAzLjZ6Ii8%2BPC9zdmc%2B)](https://github.com/AnalyseDeCircuit/OxideTerm-mobile)
[![Gwiazdki](https://img.shields.io/github/stars/AnalyseDeCircuit/oxideterm?style=social)](https://github.com/AnalyseDeCircuit/oxideterm/stargazers)

[**Pobierz**](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest) ·
[**Dokumentacja**](https://oxideterm.app) ·
[**Lista zmian**](../../.github/release-notes/stable-changelog.md) ·
[**FAQ**](#faq) ·
[**Zgłoś problem**](https://github.com/AnalyseDeCircuit/oxideterm/issues)

[English](../../README.md) | [简体中文](README.zh-Hans.md) | [繁體中文](README.zh-Hant.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | [Français](README.fr.md) | [Deutsch](README.de.md) | [Español](README.es.md) | [Italiano](README.it.md) | [Português](README.pt-BR.md) | [Tiếng Việt](README.vi.md) | [Bahasa Indonesia](README.id.md) | [Türkçe](README.tr.md) | [Polski](README.pl.md) | [Русский](README.ru.md) | [Українська](README.uk.md) | [العربية](README.ar.md)

<img src="../../docs/screenshots/dashboard.png" alt="Panel topologii połączeń na żywo ze statystykami lokalnej puli oraz aktywnymi węzłami SSH, Mosh i RDP" width="920">

</div>

---

## Czym jest OxideTerm

OxideTerm to darmowy, otwartoźródłowy i natywny klient SSH dla systemów macOS, Windows i Linux. Praca na serwerze zazwyczaj wymaga żonglowania kilkoma aplikacjami: PuTTY lub Xshell do terminala, WinSCP do plików, VS Code do edycji konfiguracji oraz kolejnego narzędzia do podglądu obciążenia. Oznacza to ciągłe przełączanie okien i duże zużycie pamięci. OxideTerm łączy to wszystko w jednym oknie. Po połączeniu z serwerem od razu dostępne są terminale, pliki, przekierowania portów, edytor kodu i monitorowanie hosta, a gdy zajdzie potrzeba — również asystent AI. Interfejs jest renderowany natywnie na GPU, zużywa poniżej 100 MB pamięci w stanie spoczynku i zapewnia błyskawiczne uruchamianie, przełączanie i przewijanie.

## Dlaczego OxideTerm

- **Przenieś swoje hosty.** Importuj konfigurację z `~/.ssh/config` lub z programów SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell i XTerminal. Przed zapisaniem wszystko można podejrzeć.
- **Działa wszędzie, łączy się ze wszystkim.** macOS, Windows i Linux (x64, ARM64, RISC-V, LoongArch64), a także [iOS i Android](https://github.com/AnalyseDeCircuit/OxideTerm-mobile). Obsługuje SSH, SFTP, RDP/VNC/SPICE, Mosh, Eternal Terminal, Docker, port szeregowy, Telnet i BLE — od starszych serwerów OpenSSH po postkwantowe KEX oraz SM2/SM3/SM4 (GMSSL).
- **Aktywnie rozwijany i regularnie aktualizowany.**
- **Niskie zużycie pamięci.** Renderowany na GPU przy użyciu [GPUI](https://gpui.rs/) — frameworka stojącego za edytorem Zed. Bez Electrona, bez WebView i bez odśmiecacza pamięci (GC). Około 81 MB w spoczynku na macOS i 24 MB na Windows, z kompresją bufora przewijania.
- **Dopasuj go do siebie.** Oddzielne motywy aplikacji i terminala, wbudowany edytor motywów, efekt matowego szkła, tła w postaci obrazów i wideo oraz do 16 podzielonych paneli na jednej karcie.
- **Gotowy do pracy offline, AI opcjonalne.** Jeden przełącznik lub flaga `--offline` wyłącza sprawdzanie aktualizacji, pobieranie historii wersji i zapytania do sklepu z wtyczkami, pozostawiając połączenia lokalne i intranetowe w pełni sprawne — idealne dla sieci odizolowanych (air-gapped). Funkcje AI pozostają wyłączone do czasu ich ręcznego włączenia. W żadnym trybie nie ma kont ani telemetrii.
- **Stworzony z myślą o agentach programistycznych.** Claude Code i Codex łączą się przez ACP, inne narzędzia CLI agentów uruchamiają się jednym kliknięciem, a MCP pozwala agentom odczytywać otwarte terminale i łączyć się z hostami z uprawnieniami, które można w każdej chwili cofnąć. W zestawie znajdują się umiejętności `SKILL.md` oraz wbudowane zdalne IDE.

<details>
<summary><b>Zużycie pamięci w porównaniu z OxideTerm 1.x</b></summary>

Zużycie pamięci w stanie spoczynku przed i po przejściu z Tauri (1.x) na natywne GPUI (2.0). Wartości dla wersji 1.x obejmują jej procesy WebView.

| Platforma | 1.x (Tauri) | 2.0 (natywne) | Redukcja |
|---|---:|---:|---:|
| macOS | 318,7 MB | 81,3 MB | 74% |
| Windows | 182,4 MB | 23,5 MB | 87% |

![Zużycie pamięci w stanie spoczynku przez OxideTerm 1.x i 2.0 w systemowych monitorach procesów](../../docs/screenshots/oxideterm-memory-comparison.png)

</details>

<details>
<summary><b>Rozmiar bufora przewijania w porównaniu z xterm.js (szacunek)</b></summary>

Dla 20 terminali po milion linii każdy wiersze bufora przewijania zajęłyby **3,28 GiB** w OxideTerm wobec **26,82 GiB** w xterm.js, czyli o **87,8% mniej**.

![Szacowane zużycie pamięci dla 20 milionów linii: 26,82 GiB w xterm.js i 3,28 GiB w OxideTerm, redukcja o 87,8%.](../../docs/screenshots/oxideterm-scrollback-comparison.png)

- **xterm.js 6.0.0** · [trzy 32-bitowe liczby całkowite na komórkę](https://github.com/xtermjs/xterm.js/blob/6.0.0/src/common/buffer/BufferLine.ts#L18-L61) · `120 × 3 × 4 = 1,440 B`
- **OxideTerm 2.5.3** · [56-bajtowy nagłówek wiersza](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/grid/row.rs#L14-L34) + [120 bajtów tekstu](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/term/cell/history.rs#L321-L335) · `56 + 120 = 176 B`

Szacunek zakłada system 64-bitowy oraz 120 kolumn wypełnionych znakami ASCII o domyślnym stylu, bez powtarzających się znaków na końcu wiersza. Nie uwzględnia narzutu obiektów JavaScript, zapasowej pojemności buforów, narzutu alokatora ani zasobów renderowania. Znaki Unicode oraz formatowanie mogą zmienić wynik.

</details>

---

## Zrzuty ekranu

Zrzuty ekranu przedstawiają przykładowe połączenia, nasłuchujące porty, pliki i zawartość edytora.

### Ekran powitalny

Wznów zapisane połączenie, otwórz terminal lokalny lub zaimportuj połączenia bezpośrednio z ekranu powitalnego.

![Ekran powitalny OxideTerm z zapisanymi połączeniami i szybkimi akcjami](../../docs/screenshots/welcome.png)

### Mieszana przestrzeń robocza

Terminal SSH, terminal lokalny, notatki Markdown i SFTP razem na jednej karcie. Łącz strony z różnych serwerów oraz własnego komputera nawet w 16 panelach.

![Czteropanelowa przestrzeń robocza łącząca SSH, terminal lokalny, notatki i SFTP](../../docs/screenshots/mixed-workspace.png)

### Menedżer połączeń

Organizuj zapisane połączenia w grupy i importuj je z konfiguracji SSH lub innych klientów.

![Menedżer połączeń z pogrupowanymi przykładowymi połączeniami](../../docs/screenshots/session-manager.png)

### Terminal

Sesja SSH. Pasek boczny pokazuje wszystko, co można otworzyć na tym serwerze: kolejne terminale, SFTP, IDE oraz przekierowanie portów.

![Terminal SSH z kolorowanym wyjściem i akcjami połączenia na pasku bocznym](../../docs/screenshots/terminal/SSHTERMINAL.png)

### Pliki

Lokalne i zdalne foldery obok siebie, z kolejką transferów u dołu.

![Dwupanelowy menedżer plików SFTP z kolejką transferów](../../docs/screenshots/sftp/sftp.png)

### IDE

Otwórz zdalny projekt i edytuj jego pliki w kartach.

![Zdalny projekt otwarty we wbudowanym IDE](../../docs/screenshots/miniIDE/miniide.png)

### Przekierowanie portów

OxideTerm wykrywa porty nasłuchujące na serwerze. Przekieruj dowolny z nich jednym kliknięciem albo użyj szybkiego przekierowania dla narzędzi takich jak Jupyter.

![Widok przekierowania portów z szybkimi presetami i listą zdalnych portów nasłuchujących](../../docs/screenshots/PORTFORWARD/PORTFORWARD.png)

### Pulpit zdalny

Otwórz pulpit RDP na karcie przestrzeni roboczej, z kontrolkami skalowania ekranu i ponownego łączenia poniżej.

![Pulpit RDP w przestrzeni roboczej OxideTerm](../../docs/screenshots/rdp-desktop.png)

### Menedżer wtyczek

Zarządzaj zainstalowanymi wtyczkami i przeglądaj katalog wtyczek.

![Menedżer wtyczek z listą zainstalowanych wtyczek i filtrami kategorii](../../docs/screenshots/plugin-manager.png)

### Synchronizacja w chmurze

Sprawdzaj stan i historię szyfrowanej, samodzielnie hostowanej synchronizacji.

![Przegląd Oxide Cloud Sync z przykładowymi szczegółami wersji i ostatnią aktywnością](../../docs/screenshots/cloud-sync.png)

<details>
<summary><b>Zobacz, jak edytować plik w kontenerze Docker</b></summary>

![Edycja i zapisywanie pliku wewnątrz kontenera Docker w OxideTerm](../../docs/media/container-file-edit.gif)

</details>

---

## Funkcje

Pozycje oznaczone jako *(wtyczka)* są instalowane ze Sklepu wtyczek bezpośrednio w aplikacji.

### Przestrzeń robocza

- Menedżer połączeń umożliwiający wyszukiwanie, sortowanie, grupowanie, import i eksport zapisanych połączeń, z zagnieżdżonymi grupami, tagami, kolorami, ikonami i notatkami
- Import z `~/.ssh/config`, w tym bloków `Match`, łańcuchów `ProxyJump` i `RemoteCommand`, z automatycznym utrzymywaniem aktualności zaimportowanych hostów
- Import z programów SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell oraz XTerminal (SSH), z podglądem przed zapisaniem
- Zakresy kart wyświetlające wszystkie karty, strony globalne, terminale lokalne lub pojedynczy serwer, podczas gdy ukryte sesje nadal działają w tle
- Do 16 paneli na jednej karcie, łączących terminale, SFTP, IDE, przekierowania, notatki, ustawienia i pulpity zdalne
- Odłączane okna: przenoszenie karty do osobnego okna i z powrotem bez przerywania sesji
- Układanie od 2 do 16 otwartych terminali w jedną siatkę bez ponownego łączenia
- Paleta poleceń dla akcji i zapisanych połączeń oraz tryb Zen do skupienia się na jednej stronie
- Zapisane profile terminala lokalnego z własną powłoką, katalogiem startowym i ikoną
- Przywracanie przestrzeni roboczej, rozmiaru okna, trybu pełnoekranowego i położenia na ekranach przy uruchomieniu

### Terminal

- Automatyczne wykrywanie powłok lokalnych: powłoki uniksowe, Wiersz polecenia, Windows PowerShell, PowerShell Core, Git Bash i Nushell
- Podzielone panele z przeciąganymi separatorami, w których nowy lokalny podział otwiera się w tym samym katalogu roboczym
- Wyszukiwanie z wyrażeniami regularnymi, rozróżnianiem wielkości liter i zapytaniami wieloliniowymi, zapamiętywane oddzielnie dla każdego panelu
- Integracja z powłoką dla Bash, Zsh, Fish, Nushell i PowerShell śledząca katalog roboczy, kody wyjścia i znaczniki poleceń, z możliwością instalacji na zdalnych serwerach z poziomu aplikacji
- Zwijanie poleceń ukrywające zakończone wyjście przy zachowaniu jego kodu wyjścia
- Dolny pasek poleceń z wieloliniowym wpisywaniem, historią, wbudowanymi i własnymi podpowiedziami poleceń oraz Szybkimi poleceniami
- Rozmyte podpowiedzi z historii oraz opcjonalna historia dla poszczególnych połączeń zachowywana między uruchomieniami
- Tryb swobodnej edycji pozwalający edytować bieżące polecenie za pomocą myszy
- Edycja wieloliniowego tekstu przed wklejeniem, z cofaniem zmian i usuwaniem znaczników bloków kodu
- Wyzwalacze obserwujące wyjście pod kątem dopasowań tekstu lub wyrażeń regularnych, które potrafią wysłać dane wejściowe, uruchomić Szybkie polecenie, włączyć program lub zamienić dopasowanie w klikalną akcję
- Kolorowanie semantyczne niesformatowanego wyjścia (np. błędów, statusów Git, uprawnień, adresów i dat) oraz podświetlanie słów kluczowych i wyrażeń regularnych
- Klikalne adresy URL i ścieżki plików, znaczniki czasu dla każdego wiersza z dokładnością do milisekund oraz wskaźniki nieprzeczytanego wyjścia na kartach
- Grafika Sixel i Kitty, w tym animacje Kitty
- Natywny tryb sterowania `tmux -CC` z układami paneli i przeciąganymi separatorami
- Grupy synchronizacji wysyłające wpisywany tekst do wielu terminali naraz oraz nadajnik poleceń dla tekstu lub danych szesnastkowych z kontrolą tempa, interwałów i powtórzeń
- Szybkie polecenia z grupami, przypinaniem, parametrami tekstowymi, wyboru lub tajnymi oraz regułami określającymi, na których hostach są widoczne
- [Dzienniki sesji](../user-guide/en/desktop.md#session-logs) aktualizowane na bieżąco podczas pracy, z szablonami nazw plików, limitami rozmiaru i retencji oraz opcjonalnymi kodami ANSI
- Nagrania `.cast` z wbudowanym odtwarzaczem
- Kopiowanie, wycinanie i wklejanie działające na zaznaczeniach w Vim, Neovim lub Emacs — lokalnie i w obsługiwanych sesjach SSH
- Indywidualne dla każdego połączenia sekwencje Backspace i Delete oraz kodowania tekstu

### Połączenia

- Logowanie SSH za pomocą haseł, kluczy prywatnych, certyfikatów OpenSSH, zarządzanych kluczy, agenta SSH, uwierzytelniania `keyboard-interactive` lub Kerberos
- Automatyczne wykrywanie agenta SSH lub własny punkt końcowy agenta (`SSH_AUTH_SOCK` w macOS i Linux, `\\.\pipe\openssh-ssh-agent` w Windows) oraz przekazywanie agenta
- Klucze Ed25519, RSA i ECDSA, szyfry ChaCha20-Poly1305 i AES-GCM, regulowana kolejność algorytmów oraz tryb zgodności dla starszych serwerów
- Generowanie i automatyczne wpisywanie kodów TOTP przy pasującym monicie weryfikacyjnym — na serwerze docelowym lub dowolnym hoście przesiadkowym
- Klucze sprzętowe FIDO (`ed25519-sk`, `ecdsa-sk`) z obsługą kodu PIN i potwierdzenia dotykowego *(wtyczka)*
- Łańcuchy hostów przesiadkowych z oddzielnym uwierzytelnianiem dla każdego skoku, proxy nadrzędne HTTP CONNECT i SOCKS5 oraz `ProxyCommand`
- Ponowne łączenie w okresie karencji (Grace Period), które przywraca przekierowania, wznawia transfery i ponownie otwiera pliki w edytorze na nowym połączeniu
- Jedno współdzielone połączenie na serwer lub osobne uwierzytelnianie dla każdego nowego terminala
- Przekierowanie X11, zaufane lub niezaufane
- Połączenia tymczasowe bez zapisywania oraz obsługa linków `ssh://`, `telnet://`, `mosh://`, `rdp://` i `vnc://` otwieranych bezpośrednio w aplikacji
- Mosh z adaptacyjnym przewidywaniem lokalnego echa *(wtyczka)*
- Eternal Terminal (ET) z inicjowaniem przez SSH, trwałymi sesjami mimo zmian sieci, hostami przesiadkowymi oraz lokalnym i odwrotnym przekierowaniem portów *(wtyczka)*
- Telnet z negocjacją opcji, routingiem przez proxy i konfigurowalnymi końcami linii
- Porty szeregowe z konfiguracją prędkości transmisji, bitów danych, parzystości, bitów stopu i sterowania przepływem, wejściem/wyjściem hex oraz sygnałami Break, DTR i RTS
- Terminale Bluetooth LE poprzez Nordic UART Service lub własne charakterystyki GATT

### Pliki i transfery

- Dwupanelowy menedżer plików lokalnych i zdalnych z ulubionymi, uzupełnianiem ścieżek oraz widokiem listy lub drzewa
- Powiązane zakładki lokalne i zdalne, zapisywane osobno dla każdego połączenia
- Kolejka transferów z transferami równoległymi, limitami prędkości, szacowanym czasem (ETA), wstrzymywaniem, wznawianiem i ponawianiem oraz przywracaniem przerwanych transferów SFTP w stanie wstrzymania po restarcie
- Nadpisywanie, pomijanie lub zmiana nazwy przy konfliktach — dla pojedynczego pliku lub wszystkich
- SFTP z automatycznym przełączeniem na SCP dla hostów bez podsystemu SFTP
- Samodzielne połączenia SFTP oraz transfery serwer-serwer pośredniczone przez aplikację
- FTP oraz jawne FTPS
- Przeciąganie i upuszczanie plików na okno terminala SSH w celu przesłania ich do bieżącego katalogu
- `trz`/`tsz` (trzsz) oraz `rz`/`sz` (ZMODEM) ze zdalnej powłoki, a także XMODEM, YMODEM i ZMODEM na połączeniach szeregowych
- Podgląd plików tekstowych, kodu, Markdown, obrazów, dźwięku, wideo, widoku szesnastkowego i czcionek
- Przeglądarki PDF, baz SQLite, certyfikatów i plików binarnych *(wtyczka)*
- Przechodzenie z terminala do tego samego katalogu w SFTP oraz wysyłanie katalogu z SFTP z powrotem do terminala

### Edytor i IDE

- Zdalne IDE działające przez SFTP, zwykłe polecenia powłoki lub zdalnego agenta dodającego indeksowanie symboli, uzupełnianie kodu i obserwację zmian w plikach
- Zamiana bezczynnego terminala w IDE z tym samym użytkownikiem, kontenerem i katalogiem
- Karty, drzewo projektu z wielokrotnym zaznaczaniem, wyszukiwanie w całym projekcie oraz znajdowanie i zamiana z wyrażeniami regularnymi i grupami przechwytującymi
- Obsługa plików o rozmiarze do 100 MiB z zachowaniem kodowania, znacznika BOM i końców linii
- Bezpieczne zapisywanie z obsługą konfliktów oraz opcjonalny autozapis przy przełączaniu kart
- Przywracanie otwartych plików i niezapisanych zmian po restarcie aplikacji
- Widoki Git dla gałęzi, worktrees, poczekalni (staging), historii, liczby commitów przed/za gałęzią zdalną oraz stanów scalania i rebase
- Wykrywanie i uruchamianie zadań projektu
- Wbudowane podświetlanie składni dla 15 języków oraz ponad 20 kolejnych jako wtyczki *(wtyczka)*
- Podgląd Markdown z tabelami, wzorami matematycznymi i przypisami

### Przekierowanie portów i sieć

- Lokalne, zdalne i dynamiczne (SOCKS5) przekierowanie portów z zapisanymi regułami uruchamianymi razem z połączeniem
- Wykrywanie portów nasłuchujących na serwerze i ich przekierowywanie jednym kliknięciem
- Samodzielne tunele SSH działające bez terminala, opcjonalnie uruchamiane ze startem aplikacji
- Przywracanie przekierowań po ponownym połączeniu, przy zachowaniu zatrzymanych reguł jako zatrzymanych
- Globalne ustawienia proxy aplikacji oraz obsługa systemowych zaufanych certyfikatów (w tym korporacyjnych CA) dla żądań sieciowych aplikacji
- Widok topologii połączeń oraz doraźna diagnostyka gniazd sieciowych

### Pulpit zdalny

- RDP i VNC z obsługą klawiatury, myszy, schowka, skalowania i ponownego łączenia *(wtyczka)*
- RDP na wielu monitorach z profilami jakości łącza *(wtyczka)*
- VNC po szyfrowanym połączeniu VeNCrypt TLS *(wtyczka)*
- RDP i VNC przez hosty przesiadkowe SSH *(wtyczka)*
- Aplikacje WSLg we wbudowanej przeglądarce (Windows)

### Narzędzia hosta

- Działają na komputerze lokalnym oraz na każdym serwerze SSH
- Monitorowanie CPU, pamięci, przestrzeni wymiany (swap), dysków, sieci, obciążenia i opóźnień z wykresami trendów
- Procesy (sygnały, zatrzymywanie i wznawianie, priorytet nice), usługi (systemd, launchd, BSD i Windows), zadania zaplanowane oraz pakiety — w tym aktualizacje i odinstalowywanie przez winget w Windows
- Dzienniki z presetami i trybem śledzenia na żywo, porty nasłuchujące ze wskazówkami ekspozycji oraz systemy plików z ostrzeżeniami o niskim poziomie wolnego miejsca
- Kontenery Docker: status, porty, uruchamianie, zatrzymywanie, restartowanie i logi
- Monitorowanie GPU i NPU dla NVIDIA, AMD ROCm, Hygon DCU, Huawei Ascend, Intel XPU, Moore Threads MUSA oraz Cambricon
- Sesje tmux, Zellij i Herdr: podłączanie, tworzenie, dzielenie i zmiana nazw
- Panele puli połączeń i macierzy połączeń oraz wskaźnik opóźnienia SSH na pasku narzędzi terminala

### OxideSens AI

- OpenAI (w tym Responses API), Anthropic, Gemini, DeepSeek, xAI Grok, Xiaomi MiMo, Ollama lub dowolny punkt końcowy zgodny z OpenAI, z regulacją poziomu rozumowania
- Kontekst z wybranych terminali, plików i ustawień oraz narzędzia do uruchamiania poleceń, obsługi programów interaktywnych, edycji plików i przesyłania danych
- Tryb tylko do odczytu, domyślny lub bez zatwierdzania, uprawnienia narzędzi per kategoria, reguły polityki poleceń oraz dodatkowa weryfikacja dla poleceń destrukcyjnych lub dotyczących poświadczeń
- Załączniki graficzne, rozgałęzianie rozmów, edycja wiadomości i kolejkowanie kolejnych poleceń
- Podagenci pracujący równolegle, zadania w tle oraz zadania wznawiane po przerwaniu
- Codex i Claude Code przez ACP oraz programy uruchamiające dla OpenCode, Antigravity, Cursor, Grok Build, GitHub Copilot CLI, Qwen Code i Kimi CLI *(wtyczka)*
- Serwery MCP działające przez stdio, Streamable HTTP lub starsze SSE
- Zewnętrzne sterowanie MCP pozwalające edytorom i innym narzędziom AI korzystać z zapisanych połączeń za pośrednictwem OxideTerm, z uprawnieniami przyznawanymi per grupa narzędzi i możliwością ich cofnięcia
- [Umiejętności agentów](../agent-skills.md) (`SKILL.md`) z autouzupełnianiem `/skill-name`
- Baza wiedzy z notatek Markdown z wyszukiwaniem słów kluczowych BM25 i wektorowym HNSW, tokenizacją CJK oraz diagramami Mermaid na podglądzie

### Bezpieczeństwo

- Blokada aplikacji z Touch ID (macOS) lub Windows Hello (Windows), podczas gdy aktywne połączenia działają nieprzerwanie
- Zapisane hasła `sudo` i `su` podpowiadane przy monicie, z zakresem ograniczonym do maszyny lokalnej, pojedynczego połączenia lub wzorca hosta oraz opcjonalnym kodem TOTP dla weryfikacji dwuetapowej
- Audyt operacji z filtrami, limitami retencji oraz eksportem do JSON lub CSV
- Szyfrowane nagrania sesji z odtwarzaniem, przewijaniem i regulacją prędkości
- Przegląd uprawnień przed aktywacją każdej wtyczki

### Synchronizacja i kopie zapasowe

- Synchronizacja w chmurze przez WebDAV, pamięć zgodną z S3 (w tym Alibaba Cloud OSS), repozytorium Git, GitHub Gist, Dropbox, OneDrive, Google Drive lub HTTP JSON
- Wybór synchronizowanych danych, scalanie zmian z wielu urządzeń oraz ręczne rozwiązywanie każdego konfliktu
- Kopie zapasowe umożliwiające wycofanie zmian oraz odzyskiwanie po przerwanej synchronizacji
- Szyfrowane archiwa `.oxide` dla połączeń, przekierowań, ustawień, Szybkich poleceń i kluczy, z opcjami pominięcia, zmiany nazwy, zastąpienia lub scalenia przy imporcie
- Tryb przenośny działający z jednego katalogu z własnym szyfrowanym magazynem kluczy
- Aktualizacje w aplikacji z kanału Stable lub Beta

### Personalizacja

- Jasny, ciemny lub systemowy wygląd z oddzielnymi motywami aplikacji i terminala oraz edytorem motywów
- Tła w postaci obrazów, animacji i wideo, generowane efekty (mgła, cząsteczki, meteory, kaustyka wody) oraz dodatkowe pakiety multimedialne *(wtyczka)*
- Przezroczystość okna i style narożników
- Stosy czcionek z oddzielnymi czcionkami CJK, ligaturami i grubościami oraz osobna typografia edytora
- Skalowanie interfejsu, styl kursora, odstępy i ustawienia animacji
- Własne skróty klawiszowe oraz przeszukiwalne ustawienia o konfigurowalnym układzie
- 16 języków interfejsu, obsługa IME oraz tekstu dwukierunkowego

### Wtyczki

| Typ | Sposób uruchamiania | Zakres dostępu |
|---|---|---|
| **Manifest** | Rozszerzenie deklaratywne | Brak; żaden kod nie jest uruchamiany |
| **WASM** | Wasmtime/WASI lub proces pomocniczy (sidecar) | Wyłącznie przyznane uprawnienia hosta |
| **Process** | Zwykły proces lokalny | Wszystko, do czego ma dostęp lokalny program; system operacyjny nie izoluje go w piaskownicy |

Wtyczki typu Process należy instalować wyłącznie z zaufanych źródeł. Wtyczki stworzone dla OxideTerm 1.x mogą nadal pojawiać się na liście, ale wersja 2.x ich nie uruchamia.

### Narzędzie wiersza poleceń

Polecenie `oxideterm` można zainstalować w **Ustawienia → Ogólne → Towarzyszące CLI**. Współdzieli ono konfigurację aplikacji, pozwalając sprawdzać, automatyzować i archiwizować ustawienia bez otwierania okna lub otwierać nową kartę z dowolnej powłoki. Polecenia wprowadzające zmiany wyświetlają plan z flagą `--dry-run`, wykonują zmiany dopiero z `--yes` i tworzą kopię zapasową do wycofania zmian.

```bash
oxideterm terminal --cwd ~/project
oxideterm doctor --strict
oxideterm connections search prod
oxideterm forwards list --format json
oxideterm oxide export ./profile.oxide --connection prod --password-stdin
```

Dostępne są uzupełnienia dla powłok Bash, Zsh, Fish, PowerShell i Elvish. Pełną listę poleceń zawiera [przewodnik CLI](../user-guide/en/cli.md).

---

<a id="install"></a>

## Instalacja

Pobierz OxideTerm ze strony [najnowszego wydania](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest).

| System | x64 | ARM64 |
|---|---|---|
| **macOS** | DMG (Intel) | DMG (Apple Silicon) |
| **Windows** | Instalator (`.exe`) · Wersja przenośna (`.zip`) | Instalator (`.exe`) · Wersja przenośna (`.zip`) |
| **Linux** | AppImage · `.deb` · `.rpm` | AppImage · `.deb` · `.rpm` |

Na stronie wydania znajdują się także archiwa przenośne, podpisy oraz plik `sha256sums.txt` do weryfikacji pobranych plików.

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

Jeśli podczas ręcznego uruchamiania instalatora `.exe` filtr SmartScreen wyświetli ostrzeżenie, wybierz **Więcej informacji → Uruchom mimo to**.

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

### Gdy okno się nie rysuje

Ustaw zmienną środowiskową `OXIDETERM_RENDER_PROFILE=compatibility` i uruchom OxideTerm ponownie.

### Pierwsze kroki

1. Otwórz **Menedżer połączeń** i dodaj serwer albo zaimportuj hosty z `~/.ssh/config`.
2. Połącz się, aby otworzyć terminal.
3. Dla tego samego serwera otwórz SFTP, przekierowanie portów lub IDE.
4. Aby korzystać z OxideSens, dodaj dostawcę AI w **Ustawieniach**.

Pozostałe możliwości opisuje [dokumentacja](https://oxideterm.app). Instrukcje samodzielnej kompilacji znajdują się w sekcji [Budowanie ze źródeł](#build-from-source).

---

## Prywatność i bezpieczeństwo

- Zapisane hasła i klucze są przechowywane w systemowym pęku kluczy (macOS Keychain, Menedżer poświadczeń Windows lub libsecret w Linux). Klucze dostawców AI nigdy nie trafiają do logów aplikacji.
- Dane poufne przechowywane w pamięci są zerowane przy zwalnianiu (zeroize).
- Klucze hostów są akceptowane przy pierwszym połączeniu i weryfikowane względem `~/.ssh/known_hosts`. Zmieniony klucz zostaje odrzucony.
- Tekst wysyłany do dostawcy AI przechodzi wcześniej przez redakcję poświadczeń.
- Nagrywanie sesji jest domyślnie wyłączone. Nagrania są szyfrowane lokalnie na urządzeniu, wyłączone z Synchronizacji w chmurze i nie zapisują wpisywanych danych.
- Sekcja **Powiadomienia i audyt** jest domyślnie wyłączona. Po włączeniu dane pozostają na urządzeniu z zaszyfrowanymi szczegółami wrażliwymi i obejmują wyłącznie zdarzenia wewnątrz OxideTerm.
- Archiwa `.oxide` są szyfrowane algorytmem ChaCha20-Poly1305 z kluczem wyprowadzanym przez Argon2id (256 MB pamięci, 4 iteracje).

---

## FAQ

- **Czy OxideTerm wymaga konta, telemetrii lub korzystania z AI?**
  Nie. Aplikacja nie ma systemu kont ani telemetrii. OxideSens AI jest domyślnie wyłączone. Użycie flagi `--offline` (lub włączenie trybu offline w Ustawieniach) wyłącza sprawdzanie aktualizacji oraz zapytania o historię wydań i katalog wtyczek w sieciach odizolowanych.
- **Jak przechowywane są hasła i klucze prywatne?**
  Poświadczenia trafiają do systemowego pęku kluczy (macOS Keychain, Menedżer poświadczeń Windows lub libsecret w Linux), a dane poufne w pamięci są zerowane przy zwalnianiu. Zwykłe pliki ustawień przechowują jedynie niewrażliwe metadane i bezpieczne odniesienia.
- **Czy można zaimportować istniejące hosty?**
  Tak. Bezpośredni import obsługuje `~/.ssh/config`, SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell, XTerminal, PuTTY oraz archiwa `.oxide`, zawsze z podglądem przed zapisaniem.
- **Co zrobić, jeśli okno nie renderuje się lub jest puste na moim GPU?**
  Uruchom OxideTerm ze zmienną `OXIDETERM_RENDER_PROFILE=compatibility` i sprawdź [przewodnik rozwiązywania problemów](../user-guide/en/troubleshooting.md), gdzie opisano konfigurację GPU, Wayland/X11 oraz IME.
- **Gdzie znaleźć dokumentację CLI, API wtyczek i MCP?**
  Zobacz [dokumentację CLI](../user-guide/en/cli.md), [przewodnik tworzenia wtyczek i API](../user-guide/en/plugin-development.md), [przewodnik AI i MCP](../user-guide/en/ai-and-mcp.md) oraz pełny [podręcznik użytkownika](../user-guide/en/README.md).

---

<a id="build-from-source"></a>

## Budowanie ze źródeł

Wymagany jest Rust (`rustup` zainstaluje wersję łańcucha narzędzi określoną w `rust-toolchain.toml`) oraz środowisko graficzne zdolne uruchomić GPUI.

```bash
# Run the app
cargo run

# Build the oxideterm CLI
./scripts/build/build-cli.sh

# Build the optional Linux remote agent
./scripts/build/build-agent.sh
```

Z Nix można użyć `nix build .#oxideterm`, `nix run .#oxideterm` lub `nix develop`. Zbudowany plik binarny CLI trafia do `crates/app/oxideterm-gpui-app/resources/cli-bin/<target-triple>/oxideterm`.

### Jak to wszystko ze sobą współpracuje

Na komputerach stacjonarnych interfejs użytkownika, sesje terminala i SSH działają w jednym procesie Rust; opcjonalny zdalny agent oraz pomocniki platformowe uruchamiane są osobno. Wyjście PTY lub SSH przechodzi przez emulator terminala na wspólne płótno GPUI. Host przeglądarkowy ponownie wykorzystuje emulator, płótno i szkielet przestrzeni roboczej z własnymi warstwami transportowymi.

`NodeRouter` udostępnia połączenia z puli `SshConnectionRegistry` opartej na DashMap, dzięki czemu panele terminala, SFTP, przekierowania i edytor współdzielą jedno połączenie SSH na serwer, chyba że dany terminal skonfigurowano do używania osobnego połączenia. Każde połączenie przechodzi przez stany `connecting → active → idle → link_down → reconnecting`. Gdy zawiedzie host przesiadkowy, serwery za nim przechodzą w stan `link_down`. Każda reguła przekierowania uruchamia własny listener. Po ponownym połączeniu sesje SFTP są odnawiane na nowym połączeniu, a operacja rozpoczęta na starym nigdy nie jest po cichu przenoszona.

```text
crates/
├── app/oxideterm-gpui-app/            # Desktop windows and runtime integration
├── app/oxideterm-gpui-web/            # Browser workspace and transports
├── app/oxideterm-cli/                 # The oxideterm command
├── ui/oxideterm-gpui-shell/           # Shared workspace frame, tabs and pane layout
├── terminal/oxideterm-gpui-terminal/  # Desktop terminal panes and session integration
├── terminal/oxideterm-gpui-terminal-view/ # Shared canvas, input and standalone TerminalView
├── terminal/oxideterm-terminal-engine/    # Grid, escape-sequence parsing and snapshots
├── terminal/oxideterm-terminal/       # Native sessions and transport I/O
├── connection/oxideterm-ssh/          # SSH connections, NodeRouter, jump hosts
├── connection/oxideterm-forwarding/   # Port forwarding runtime
├── transfer/oxideterm-sftp/           # SFTP sessions and transfers
├── editor/oxideterm-gpui-ide/         # Remote IDE
├── ai/oxideterm-ai/                   # OxideSens: providers, MCP, RAG
├── foundation/oxideterm-i18n/         # Locale catalogs for the 16 interface languages
└── gpui/                              # Patched Zed GPUI and Linux XIM
```

Czytaj dalej: [przewodnik dla programistów](../development/README.md), [mapa pakietów crate](../development/crate-map.md) oraz [przegląd architektury](../user-guide/en/architecture.md).

---

## Współtworzenie

Mile widziane są: kod, dokumentacja, tłumaczenia, wtyczki, testy i reprodukcje błędów. Przed większą zmianą warto najpierw otworzyć zgłoszenie (issue). Plik [CONTRIBUTING.md](../CONTRIBUTING.md) wyjaśnia, jak przygotować pull request.

Zgłoszenia błędów najłatwiej naprawić, gdy zawierają zredagowany pakiet diagnostyczny:

```bash
oxideterm report --bundle ./oxideterm-report.zip
```

Przy pracy z lokalnym repozytorium źródeł uruchom zamiast tego `cargo run -p oxideterm-cli -- report --bundle ./oxideterm-report.zip`.

### Współtwórcy

Podziękowania dla wszystkich osób pomagających rozwijać OxideTerm.

<p align="center">
  <a href="https://github.com/AnalyseDeCircuit/oxideterm/graphs/contributors">
    <img src="https://contrib.rocks/image?repo=AnalyseDeCircuit/oxideterm" alt="Współtwórcy OxideTerm">
  </a>
</p>

---

## Podziękowania

OxideTerm powstaje w oparciu o następujące projekty open source:

- [russh](https://github.com/warp-tech/russh) i [aws-lc-rs](https://github.com/aws/aws-lc-rs): protokół SSH i kryptografia
- [GPUI](https://gpui.rs/): akcelerowany przez GPU framework interfejsu użytkownika z edytora Zed
- [Alacritty](https://github.com/alacritty/alacritty): źródło ekranu, natywnego PTY i testów referencyjnych zaadaptowanych dla [silnika terminala OxideTerm](../../crates/terminal/oxideterm-terminal-engine/UPSTREAM.md)
- [portable-pty](https://github.com/wez/wezterm/tree/main/pty): powłoki lokalne, z użyciem ConPTY w systemie Windows
- [Tokio](https://tokio.rs): asynchroniczne środowisko uruchomieniowe
- [Wasmtime](https://wasmtime.dev/): uruchamianie wtyczek WASM
- [tree-sitter](https://tree-sitter.github.io/): podświetlanie składni w edytorze

---

## Linki

- [LINUX DO](https://linux.do/)

---

## Licencja

OxideTerm jest objęty licencją [GPL-3.0-only](../../LICENSE) bez dodatkowych ograniczeń. Informacje o zależnościach znajdują się w plikach [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md) oraz [NOTICE](../../NOTICE).

Korzystaj z OxideTerm wyłącznie w systemach, które należą do Ciebie lub do których masz upoważnienie dostępu. Pełna nota prawna znajduje się w pliku [LEGAL.md](../../LEGAL.md).

## Historia gwiazdek

<a href="https://www.star-history.com/?repos=AnalyseDeCircuit%2Foxideterm&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
   <img alt="Wykres historii gwiazdek" src="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
 </picture>
</a>
