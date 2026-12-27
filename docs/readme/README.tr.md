<div align="center">

<img src="../../docs/media/readme-header/en.png" alt="OxideTerm — Yüksek performanslı terminal öykünücüsü ve yerel SSH istemcisi." width="920">

---

[![Son sürüm](https://img.shields.io/github/v/release/AnalyseDeCircuit/oxideterm?label=release)](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest)
[![Platformlar](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue)](#install)
[![Lisans](https://img.shields.io/badge/license-GPL--3.0-blue)](../../LICENSE)
[![LINUX DO topluluğu](https://img.shields.io/badge/LINUX-DO-FFB003.svg)](https://linux.do/)
[![WeChat](https://img.shields.io/badge/WeChat-Join-07C160?logo=wechat&logoColor=white)](https://github.com/AnalyseDeCircuit/oxideterm/issues/752)
[![OxideTerm Mobile](https://img.shields.io/badge/OxideTerm%20Mobile-iOS%20%26%20Android-E26722?logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZmlsbD0iI2ZmZmZmZiIgZD0iTTguNSAyaDdsMS44IDEuOC00LjEgNC4xSDkuOEw2LjIgNC4zIDguNSAyem0xMC4yIDMuMkwyMC41IDd2OC41bC00LjItMi40VjguNWwyLjQtMy4zek0zLjUgOC41bDQuMiAyLjR2NC42bC0yLjQgMy4zTDMuNSAxN1Y4LjV6bTE0LjMgMTEuMkwxNS41IDIyaC03bC0xLjgtMS44IDQuMS00LjFoMy40bDMuNiAzLjZ6Ii8%2BPC9zdmc%2B)](https://github.com/AnalyseDeCircuit/OxideTerm-mobile)
[![Yıldızlar](https://img.shields.io/github/stars/AnalyseDeCircuit/oxideterm?style=social)](https://github.com/AnalyseDeCircuit/oxideterm/stargazers)

[**İndir**](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest) ·
[**Belgeler**](https://oxideterm.app) ·
[**Değişiklik günlüğü**](../../.github/release-notes/stable-changelog.md) ·
[**SSS**](#faq) ·
[**Sorun bildir**](https://github.com/AnalyseDeCircuit/oxideterm/issues)

[English](../../README.md) | [简体中文](README.zh-Hans.md) | [繁體中文](README.zh-Hant.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | [Français](README.fr.md) | [Deutsch](README.de.md) | [Español](README.es.md) | [Italiano](README.it.md) | [Português](README.pt-BR.md) | [Tiếng Việt](README.vi.md) | [Bahasa Indonesia](README.id.md) | [Türkçe](README.tr.md) | [Polski](README.pl.md) | [Русский](README.ru.md) | [Українська](README.uk.md) | [العربية](README.ar.md)

<img src="../../docs/screenshots/dashboard.png" alt="Yerel havuz istatistiklerini ve etkin SSH, Mosh ile RDP düğümlerini gösteren canlı bağlantı topolojisi panosu" width="920">

</div>

---

## OxideTerm Nedir?

OxideTerm; macOS, Windows ve Linux için ücretsiz ve açık kaynaklı yerel bir SSH istemcisidir. Bir sunucu üzerinde çalışmak çoğu zaman birkaç uygulama arasında gidip gelmek anlamına gelir: terminal için PuTTY veya Xshell, dosyalar için WinSCP, yapılandırma düzenlemek için VS Code ve sistem yükünü izlemek için başka bir araç. Bu hem sürekli pencere değiştirmek hem de yüksek bellek tüketimi demektir. OxideTerm hepsini tek pencerede toplar. Bir sunucuya bağlandığınızda terminalleri, dosyaları, port yönlendirmeleri, kod düzenleyicisi ve sunucu izleme araçları oradadır; isterseniz bir yapay zekâ asistanı da eşlik eder. Doğrudan GPU üzerinde çizilir, boşta 100 MB'ın altında bellek kullanır; açılması, geçiş yapması ve kaydırması hızlıdır.

## Neden OxideTerm?

- **Sunucularınızı yanınızda getirin.** `~/.ssh/config` dosyasından veya SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell ve XTerminal'den içe aktarın. Kaydetmeden önce her şeyi önizleyebilirsiniz.
- **Her yerde çalışır, her şeye bağlanır.** macOS, Windows ve Linux (x64, ARM64, RISC-V, LoongArch64) ile [iOS ve Android](https://github.com/AnalyseDeCircuit/OxideTerm-mobile). Eski OpenSSH sunucularından kuantum sonrası KEX ve SM2/SM3/SM4'e (GMSSL) kadar SSH, SFTP, RDP/VNC/SPICE, Mosh, Eternal Terminal, Docker, Seri port, Telnet ve BLE desteği sunar.
- **Etkin biçimde sürdürülür ve düzenli güncellenir.**
- **Bellek dostudur.** Zed'in arkasındaki [GPUI](https://gpui.rs/) çatısıyla doğrudan GPU'da çizilir. Electron, WebView ve GC yoktur. Sıkıştırılmış kaydırma geçmişiyle boşta macOS'ta yaklaşık 81 MB, Windows'ta 24 MB bellek kullanır.
- **Kendi çalışma ortamınızı kurun.** Uygulama ve terminal için ayrı temalar, yerleşik tema düzenleyici, buzlu cam, görsel ve video arka planları ile tek sekmede 16'ya kadar bölünmüş bölme.
- **Çevrimdışı kullanıma hazır, yapay zekâ isteğe bağlı.** Tek bir anahtar veya `--offline` bayrağıyla güncelleme denetimi, sürüm geçmişi ve eklenti mağazası istekleri kapatılır; yerel ve iç ağ bağlantıları çalışmaya devam eder, böylece yalıtılmış ağlara uygundur. Yapay zekâ siz açmadıkça kapalı kalır. Hesap zorunluluğu ve telemetri yoktur.
- **Kodlama ajanları için tasarlandı.** Claude Code ve Codex, ACP üzerinden bağlanır; diğer ajan CLI'ları tek tıkla başlatılır; MCP sayesinde ajanlar açık terminallerinizi okuyabilir ve geri alabileceğiniz izinlerle sunuculara bağlanabilir. `SKILL.md` becerileri ve yerleşik uzak IDE ile birlikte gelir.

<details>
<summary><b>OxideTerm 1.x ile bellek karşılaştırması</b></summary>

Tauri'den (1.x) yerel GPUI'ye (2.0) geçiş öncesi ve sonrası boşta bellek kullanımı. 1.x değerleri WebView işlemlerini de içerir.

| Platform | 1.x (Tauri) | 2.0 (yerel) | Azalma |
|---|---:|---:|---:|
| macOS | 318.7 MB | 81.3 MB | %74 |
| Windows | 182.4 MB | 23.5 MB | %87 |

![Sistem işlem izleyicilerinde OxideTerm 1.x ve 2.0 boşta bellek kullanımı](../../docs/screenshots/oxideterm-memory-comparison.png)

</details>

<details>
<summary><b>xterm.js ile kaydırma geçmişi depolama karşılaştırması (tahmini)</b></summary>

Her biri bir milyon satırlık 20 terminal için kaydırma geçmişi satırları xterm.js'de **26,82 GiB** yer kaplarken OxideTerm'de **3,28 GiB** tutar; yani **%87,8 daha az**.

![20 milyon satır için tahmini depolama: xterm.js için 26,82 GiB, OxideTerm için 3,28 GiB (%87,8 azalma).](../../docs/screenshots/oxideterm-scrollback-comparison.png)

- **xterm.js 6.0.0** · [hücre başına üç adet 32 bit tam sayı](https://github.com/xtermjs/xterm.js/blob/6.0.0/src/common/buffer/BufferLine.ts#L18-L61) · `120 × 3 × 4 = 1.440 B`
- **OxideTerm 2.5.3** · [56 baytlık satır başlığı](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/grid/row.rs#L14-L34) + [120 bayt metin](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/term/cell/history.rs#L321-L335) · `56 + 120 = 176 B`

Bu tahmin, 64 bit bir sistem ve satır sonlarında yinelenen karakter olmaksızın varsayılan stilde ASCII ile dolu 120 sütun varsayar. JavaScript nesne ek yükünü, yedek kapasiteyi, ayırıcı ek yükünü ve işleme kaynaklarını kapsamaz. Unicode ve stil kullanımı sonucu değiştirebilir.

</details>

---

## Ekran Görüntüleri

Ekran görüntüleri demo bağlantıları, dinleyen portları, dosyaları ve örnek düzenleyici içeriklerini gösterir.

### Karşılama Ekranı

Karşılama ekranından kayıtlı bir bağlantıyı sürdürün, yerel terminal açın veya bağlantıları içe aktarın.

![Kayıtlı bağlantılar ve hızlı eylemler içeren OxideTerm karşılama ekranı](../../docs/screenshots/welcome.png)

### Karma Çalışma Alanı

Bir SSH terminali, yerel terminal, Markdown notları ve SFTP aynı sekmede. Farklı sunuculardan ve kendi makinenizden sayfaları 16 bölmeye kadar birleştirin.

![SSH, yerel terminal, notlar ve SFTP'yi birleştiren dört bölmeli çalışma alanı](../../docs/screenshots/mixed-workspace.png)

### Bağlantı Yöneticisi

Kayıtlı bağlantıları gruplar hâlinde düzenleyin ve SSH yapılandırmasından ya da diğer istemcilerden içe aktarın.

![Gruplanmış demo bağlantılarıyla Bağlantı Yöneticisi](../../docs/screenshots/session-manager.png)

### Terminal

Bir SSH oturumu. Kenar çubuğu bu sunucuda açabileceğiniz araçları listeler: ek terminaller, SFTP, IDE ve port yönlendirme.

![Renkli çıktısı ve kenar çubuğunda bağlantı eylemleri bulunan SSH terminali](../../docs/screenshots/terminal/SSHTERMINAL.png)

### Dosyalar

Yerel ve uzak klasörler yan yana, aktarım kuyruğu hemen altta.

![Aktarım kuyruklu çift bölmeli SFTP dosya yöneticisi](../../docs/screenshots/sftp/sftp.png)

### IDE

Uzak bir projeyi açın ve dosyalarını sekmelerde düzenleyin.

![Yerleşik IDE içinde açılmış uzak proje](../../docs/screenshots/miniIDE/miniide.png)

### Port Yönlendirme

OxideTerm sunucuda dinleyen portları listeler. Herhangi birini tek tıkla yönlendirin veya Jupyter gibi araçlar için hızlı yönlendirme kullanın.

![Hızlı ön ayarlar ve uzak dinleyen port listesi içeren port yönlendirme sayfası](../../docs/screenshots/PORTFORWARD/PORTFORWARD.png)

### Uzak Masaüstü

Çalışma alanı sekmesinde bir RDP masaüstü açın; altta görüntü boyutlandırma ve yeniden bağlanma denetimleri yer alır.

![OxideTerm çalışma alanı içinde RDP masaüstü](../../docs/screenshots/rdp-desktop.png)

### Eklenti Yöneticisi

Kurulu eklentileri yönetin ve mağazaya göz atın.

![Kurulu eklentileri ve kategori filtrelerini gösteren eklenti yöneticisi](../../docs/screenshots/plugin-manager.png)

### Bulut Eşitleme

Şifreli ve kendi sunucunuzda barındırabileceğiniz eşitlemenin durumunu ve geçmişini izleyin.

![Demo sürüm ayrıntıları ve son etkinliklerle Oxide Cloud Sync özeti](../../docs/screenshots/cloud-sync.png)

<details>
<summary><b>Docker konteyneri içinde dosya düzenlemeyi izleyin</b></summary>

![OxideTerm'de bir Docker konteyneri içinde dosya düzenleme ve kaydetme](../../docs/media/container-file-edit.gif)

</details>

---

## Özellikler

*(eklenti)* ile işaretlenen öğeler uygulama içindeki Eklenti Mağazası'ndan kurulur.

### Çalışma Alanı

- İç içe gruplar, etiketler, renkler, simgeler ve notlarla kayıtlı bağlantıları aramak, sıralamak, gruplamak, içe ve dışa aktarmak için Bağlantı Yöneticisi
- `Match` blokları, `ProxyJump` zincirleri ve `RemoteCommand` dâhil `~/.ssh/config` içe aktarma ve içe aktarılan sunucuları güncel tutma
- Kaydetmeden önce önizlemeyle SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell ve XTerminal (SSH) içe aktarma
- Tüm sekmeleri, genel sayfaları, yerel terminalleri veya tek bir sunucuyu gösteren sekme kapsamları; gizlenen oturumlar çalışmaya devam eder
- Tek sekmede terminaller, SFTP, IDE, yönlendirmeler, notlar, ayarlar ve uzak masaüstlerini birleştiren 16'ya kadar bölme
- Ayrık pencereler: bir sekmeyi oturumlarını koparmadan kendi penceresine taşıyıp geri alın
- 2–16 açık terminali yeniden bağlanmadan tek ızgarada döşeme
- Eylemler ve kayıtlı bağlantılar için komut paleti ile tek sayfaya odaklanmak için Zen modu
- Kendi kabuğu, başlangıç dizini ve simgesiyle kayıtlı yerel terminal profilleri
- Açılışta çalışma alanını, pencere boyutunu, tam ekran durumunu ve ekran konumunu geri yükleme

### Terminal

- Yerel kabukları otomatik algılama: Unix kabukları, Komut İstemi, Windows PowerShell, PowerShell Core, Git Bash ve Nushell
- Sürüklenebilir ayırıcılarla bölünmüş bölmeler; yeni yerel bölme aynı çalışma dizininde açılır
- Her bölmede ayrı saklanan düzenli ifade, büyük/küçük harf duyarlılığı ve çok satırlı arama
- Çalışma dizinlerini, çıkış kodlarını ve komut işaretlerini izleyen, uygulamadan uzak sunuculara kurulabilen Bash, Zsh, Fish, Nushell ve PowerShell kabuk tümleştirmesi
- Tamamlanan çıktıyı daraltırken çıkış durumunu koruyan komut katlama
- Çok satırlı giriş, geçmiş, yerleşik ve özel komut tamamlama ile Hızlı Komutlar sunan alt komut çubuğu
- Bulanık geçmiş önerileri ve yeniden başlatmalarda korunan isteğe bağlı bağlantı bazlı geçmiş
- Geçerli komutu fareyle düzenlemek için Serbest Yazım Modu (Free Type Mode)
- Çok satırlı yapıştırmaları göndermeden önce geri alma ve kod bloğu çerçevesi temizleme ile düzenleme
- Çıktıda metin veya regex eşleşmelerini izleyip giriş gönderen, Hızlı Komut çalıştıran, program başlatan veya eşleşmeyi tıklanabilir eyleme dönüştüren tetikleyiciler
- Hatalar, Git durumları, izinler, adresler ve tarihler gibi biçimsiz çıktılar için anlamsal renklendirme ile anahtar sözcük/regex vurgulama
- Tıklanabilir URL ve dosya yolları, milisaniye hassasiyetinde satır zaman damgaları ve sekmelerde okunmamış çıktı işaretleri
- Kitty animasyonları dâhil Sixel ve Kitty grafikleri
- Bölme düzenleri ve sürüklenebilir ayırıcılarla yerel `tmux -CC` denetim modu
- Yazdıklarınızı birden fazla terminale gönderen eşitleme grupları ile hız, aralık ve yineleme ayarlı metin/hex komut gönderici
- Gruplar, sabitleme, metin/seçim/gizli parametreler ve görüneceği sunucu kurallarıyla Hızlı Komutlar
- Dosya adı şablonları, boyut/saklama sınırları ve isteğe bağlı ANSI kodlarıyla çalışırken güncellenen [oturum günlükleri](../../docs/user-guide/en/desktop.md#session-logs)
- Yerleşik oynatıcılı `.cast` kayıtları
- Yerel olarak ve desteklenen SSH oturumlarında Vim, Neovim veya Emacs seçimleri üzerinde çalışan kopyala, kes ve yapıştır
- Bağlantı bazında Backspace/Delete dizileri ve metin kodlamaları

### Bağlantılar

- Parola, özel anahtar, OpenSSH sertifikası, yönetilen anahtar, SSH ajanı, keyboard-interactive istemleri veya Kerberos ile SSH oturum açma
- SSH ajanı bulma veya özel ajan uç noktası (macOS ve Linux'ta `SSH_AUTH_SOCK`, Windows'ta `\\.\pipe\openssh-ssh-agent`) ile ajan yönlendirme
- Ed25519, RSA ve ECDSA anahtarları; ChaCha20-Poly1305 ve AES-GCM şifreleri; ayarlanabilir algoritma sırası ve eski sunucular için uyumluluk seçeneği
- Sunucuda veya herhangi bir atlama sunucusunda eşleşen doğrulama istemi göründüğünde TOTP kodlarını otomatik üretip doldurma
- PIN ve dokunma istemli FIDO güvenlik anahtarları (`ed25519-sk`, `ecdsa-sk`) *(eklenti)*
- Her adım için ayrı oturum açma destekli atlama sunucusu zincirleri, HTTP CONNECT ve SOCKS5 üst proksileri ile ProxyCommand
- Yeni bağlantıda yönlendirmeleri geri yükleyen, aktarımları sürdüren ve düzenleyici dosyalarını yeniden açan Grace Period yeniden bağlanma
- Sunucu başına paylaşılan tek bağlantı veya her yeni terminal için ayrı kimlik doğrulama
- Güvenilen veya güvenilmeyen X11 yönlendirme
- Kaydetmeden geçici bağlantılar ve uygulamada açılan `ssh://`, `telnet://`, `mosh://`, `rdp://`, `vnc://` bağlantıları
- Uyarlanabilir yerel yankı tahminiyle Mosh *(eklenti)*
- SSH önyüklemesi, ağ değişikliklerinde kesilmeyen oturumlar, atlama sunucuları ve yerel/ters port yönlendirmeyle Eternal Terminal (ET) *(eklenti)*
- Seçenek anlaşması, proksi yönlendirme ve yapılandırılabilir satır sonlarıyla Telnet
- Baud hızı, veri biti, eşlik, dur biti, akış denetimi, hex giriş/çıkışı ile Break, DTR ve RTS denetimli seri portlar
- Nordic UART Service veya özel GATT karakteristikleri üzerinden Bluetooth LE terminalleri

### Dosyalar ve Aktarımlar

- Sık kullanılanlar, yol tamamlama ve liste veya ağaç görünümüyle çift bölmeli yerel/uzak dosya yöneticisi
- Bağlantı bazında saklanan eşleştirilmiş yerel ve uzak yer imleri
- Paralel aktarım, hız sınırı, kalan süre, duraklatma, sürdürme ve yeniden denemeli aktarım kuyruğu; yarıda kalan SFTP aktarımları yeniden başlatma sonrası duraklatılmış olarak geri gelir
- Çakışmalarda tek dosya veya tümü için üzerine yaz, atla veya yeniden adlandır
- SFTP alt sistemi olmayan sunucular için otomatik SCP geri dönüşlü SFTP
- Bağımsız SFTP bağlantıları ve uygulama üzerinden aktarılan sunucudan sunucuya aktarımlar
- FTP ve açık FTPS
- Dosyaları geçerli dizine yüklemek için doğrudan SSH terminaline sürükleyip bırakma
- Uzak kabuktan `trz`/`tsz` (trzsz) ve `rz`/`sz` (ZMODEM), seri bağlantılarda XMODEM, YMODEM ve ZMODEM
- Metin, kod, Markdown, görsel, ses, video, hex ve yazı tipi önizlemeleri
- PDF, SQLite, sertifika ve ikili dosya görüntüleyicileri *(eklenti)*
- Terminalden SFTP'de aynı dizine geçme ve SFTP dizinini terminale geri gönderme

### Düzenleyici ve IDE

- SFTP, düz kabuk komutları veya sembol dizinleme, tamamlama ve dosya izleme ekleyen uzak ajan üzerinden Uzak IDE
- Boşta bir terminali aynı kullanıcı, konteyner ve dizinle IDE'ye dönüştürme
- Sekmeler, çoklu seçimli proje ağacı, proje araması ile regex ve yakalama gruplu bul ve değiştir
- Kodlama, BOM ve satır sonlarını koruyarak 100 MiB'a kadar dosyalar
- Çakışma yönetimli güvenli kaydetme ve sekme değiştirirken isteğe bağlı otomatik kaydetme
- Yeniden başlatma sonrasında açık dosyaları ve kaydedilmemiş düzenlemeleri geri yükleme
- Dallar, worktree'ler, hazırlama alanı, geçmiş, ileri/geri sayıları ve merge/rebase durumları için Git görünümleri
- Proje görevi algılama ve çalıştırma
- Yerleşik 15 dil ve eklentilerle 20'den fazla ek dil için sözdizimi vurgulama *(eklenti)*
- Tablolar, formüller ve dipnotlarla Markdown önizlemesi

### Port Yönlendirme ve Ağ

- Bağlantıyla birlikte başlayabilen kayıtlı kurallarla yerel, uzak ve dinamik (SOCKS5) yönlendirme
- Sunucuda dinleyen portları algılayıp tek tıkla yönlendirme
- Terminal olmadan, isteğe bağlı olarak uygulama açılışında çalışan bağımsız SSH tünelleri
- Yeniden bağlanma sonrasında yönlendirmeler geri yüklenir; durdurduğunuz kurallar durmuş kalır
- Uygulama genelinde proksi ayarları ve uygulama ağ istekleri için sistemin güvenilen sertifikaları (kurumsal CA'lar dâhil)
- Bağlantı topolojisi görünümü ve anlık soket hata ayıklama

### Uzak Masaüstü

- Klavye, fare, pano, ölçekleme ve yeniden bağlanmayla RDP ve VNC *(eklenti)*
- Ağ kalitesi profilleriyle çoklu monitör RDP *(eklenti)*
- VeNCrypt TLS üzerinden VNC *(eklenti)*
- SSH atlama sunucuları üzerinden RDP ve VNC *(eklenti)*
- Yerleşik görüntüleyicide WSLg uygulamaları (Windows)

### Sunucu Araçları

- Yerel makinede ve herhangi bir SSH sunucusunda çalışır
- Eğilim grafikleriyle CPU, bellek, takas alanı, diskler, ağ, yük ve gecikme
- İşlemler (sinyaller, durdur/sürdür, nice), servisler (systemd, launchd, BSD ve Windows), zamanlanmış görevler ve Windows'ta winget yükseltme/kaldırma dâhil paketler
- Ön ayarlar ve izleme moduyla günlükler, erişim uyarısıyla dinleyen portlar ve düşük alan uyarısıyla dosya sistemleri
- Docker konteynerleri: durum, portlar, başlat, durdur, yeniden başlat ve günlükler
- NVIDIA, AMD ROCm, Hygon DCU, Huawei Ascend, Intel XPU, Moore Threads MUSA ve Cambricon için GPU ve NPU izleme
- tmux, Zellij ve Herdr oturumları: bağlan, oluştur, böl ve yeniden adlandır
- Bağlantı havuzu ve bağlantı matrisi panoları ile terminal araç çubuğunda SSH gecikmesi

### OxideSens AI

- Düşünme yoğunluğu denetimiyle OpenAI (Responses API dâhil), Anthropic, Gemini, DeepSeek, xAI Grok, Xiaomi MiMo, Ollama veya OpenAI uyumlu herhangi bir uç nokta
- Seçtiğiniz terminallerden, dosyalardan ve ayarlardan bağlam ile komut çalıştıran, etkileşimli programları yöneten, dosya düzenleyen ve veri aktaran araçlar
- Salt okunur, varsayılan veya onaysız modlar; kategori bazlı araç izinleri; komut ilkesi kuralları; yıkıcı veya kimlik bilgisiyle ilgili komutlar için ek inceleme
- Görsel ekleri, konuşma dalları, mesaj düzenleme ve kuyruklu takip iletileri
- Paralel çalışan alt ajanlar, arka plan görevleri ve kesinti sonrası sürdürülebilen görevler
- ACP üzerinden Codex ve Claude Code ile OpenCode, Antigravity, Cursor, Grok Build, GitHub Copilot CLI, Qwen Code ve Kimi CLI başlatıcıları *(eklenti)*
- stdio, Streamable HTTP veya eski SSE üzerinden MCP sunucuları
- Düzenleyicilerin ve diğer yapay zekâ araçlarının kayıtlı bağlantılarınızı OxideTerm üzerinden kullanmasını sağlayan, araç grubu bazında verip geri alabileceğiniz izinlerle Harici MCP Denetimi
- `/skill-name` tamamlamalı [Agent Skills](../../docs/agent-skills.md) (`SKILL.md`)
- BM25 anahtar sözcük ve HNSW vektör araması, CJK belirteçleme ve önizlemelerde Mermaid diyagramlarıyla Markdown not bilgi tabanı

### Güvenlik

- Bağlantılar çalışmayı sürdürürken Touch ID (macOS) veya Windows Hello (Windows) ile Uygulama Kilidi
- İstem göründüğünde sunulan, yerel makineye, tek bağlantıya veya sunucu desenine göre kapsamlandırılmış kayıtlı `sudo` ve `su` parolaları; iki adımlı istemler için isteğe bağlı TOTP
- Filtreler, saklama sınırları ve JSON/CSV dışa aktarmayla işlem denetimi
- Oynatma, konum arama ve hız denetimli şifreli oturum kayıtları
- Herhangi bir eklenti etkinleştirilmeden önce izin incelemesi

### Eşitleme ve Yedekleme

- WebDAV, S3 uyumlu depolama (Alibaba Cloud OSS dâhil), Git deposu, GitHub Gist, Dropbox, OneDrive, Google Drive veya HTTP JSON üzerinden Bulut Eşitleme
- Eşitlenecek verileri seçme, birden fazla cihazdaki değişiklikleri birleştirme ve her çakışmayı kendiniz çözme
- Geri alma yedekleri ve yarıda kalan eşitlemeden kurtarma
- Bağlantılar, yönlendirmeler, ayarlar, Hızlı Komutlar ve anahtarlar için içe aktarmada atla, yeniden adlandır, değiştir veya birleştir seçenekli şifreli `.oxide` paketleri
- Kendi şifreli anahtar deposuyla bir klasörden çalışan taşınabilir mod
- Kararlı veya Beta kanalında uygulama içi güncellemeler

### Kişiselleştirme

- Ayrı uygulama/terminal temaları ve tema düzenleyiciyle açık, koyu veya sistem görünümü
- Sis, parçacık, meteor ve su yansımaları gibi üretken efektlerle arka plan görselleri, animasyonları ve videoları ile ek medya paketleri *(eklenti)*
- Pencere saydamlığı ve köşe stilleri
- Ayrı CJK yazı tipleri, bitişik harfler ve ağırlıklarla yazı tipi yığınları ile ayrı düzenleyici tipografisi
- Arayüz ölçekleme, imleç stili, iç boşluk ve hareket ayarları
- Özel klavye kısayolları ile aranabilir ve yeniden sıralanabilir ayarlar
- 16 arayüz dili, IME girişi ve çift yönlü metin

### Eklentiler

| Tür | Çalışma biçimi | Erişebildiği alan |
|---|---|---|
| **Manifest** | Bildirimsel uzantı | Hiçbir şey; kod çalışmaz |
| **WASM** | Wasmtime/WASI veya yan işlem | Yalnızca verilen ana sistem yetenekleri |
| **İşlem** | Olağan yerel işlem | Yerel bir programın erişebildiği her şey; işletim sistemi korumalı alanı yoktur |

İşlem eklentilerini yalnızca güvendiğiniz kaynaklardan kurun. OxideTerm 1.x için yapılan eklentiler listede görünebilir ancak 2.x bunları çalıştırmaz.

### Komut Satırı Aracı

`oxideterm` komutunu **Ayarlar → Genel → CLI Companion** üzerinden kurun. Uygulamanın yapılandırmasını paylaşır; böylece pencere açmadan kurulumunuzu denetleyebilir, betikleyebilir, yedekleyebilir veya herhangi bir kabuktan yeni sekme açabilirsiniz. Değişiklik yapan komutlar `--dry-run` ile plan gösterir, yalnızca `--yes` ile uygular ve geri alma yedeği tutar.

```bash
oxideterm terminal --cwd ~/project
oxideterm doctor --strict
oxideterm connections search prod
oxideterm forwards list --format json
oxideterm oxide export ./profile.oxide --connection prod --password-stdin
```

Bash, Zsh, Fish, PowerShell ve Elvish için kabuk tamamlaması sunulur. [CLI kılavuzu](../../docs/user-guide/en/cli.md) tüm komutları listeler.

---

<a id="install"></a>

## Kurulum

OxideTerm'i [son sürümden](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest) indirin.

| İşletim Sistemi | x64 | ARM64 |
|---|---|---|
| **macOS** | DMG (Intel) | DMG (Apple Silicon) |
| **Windows** | Kurulum (`.exe`) · Taşınabilir (`.zip`) | Kurulum (`.exe`) · Taşınabilir (`.zip`) |
| **Linux** | AppImage · `.deb` · `.rpm` | AppImage · `.deb` · `.rpm` |

Sürüm sayfasında taşınabilir arşivler, imzalar ve indirmenizi doğrulamak için `sha256sums.txt` dosyası da yer alır.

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

`.exe` kurulum dosyasını elle çalıştırdığınızda SmartScreen uyarısı çıkarsa **Ek bilgi → Yine de çalıştır** seçeneğini kullanın.

### Linux

```bash
# AppImage
chmod +x OxideTerm_*_linux_*.AppImage && ./OxideTerm_*_linux_*.AppImage

# Debian / Ubuntu
sudo apt install ./OxideTerm_*_linux_*.deb

# Fedora / RHEL uyumlu
sudo dnf install ./OxideTerm_*_linux_*.rpm

# Arch Linux (AUR)
yay -S oxideterm-bin

# Nix; güncellemeler Nix tarafından yönetilir
nix run github:AnalyseDeCircuit/oxideterm
```

### Pencere çizilmezse

Ortam değişkeni olarak `OXIDETERM_RENDER_PROFILE=compatibility` ayarlayıp OxideTerm'i yeniden başlatın.

### İlk adımlar

1. **Bağlantı Yöneticisi**'ni açıp bir sunucu ekleyin veya `~/.ssh/config` dosyasından sunucuları içe aktarın.
2. Terminal açmak için bağlanın.
3. Aynı sunucudan SFTP, port yönlendirme veya IDE açın.
4. OxideSens'i kullanmak için **Ayarlar**'dan bir yapay zekâ sağlayıcısı ekleyin.

[Belgeler](https://oxideterm.app) uygulamanın geri kalanını kapsar. OxideTerm'i kendiniz derlemek için [Kaynaktan derleme](#build-from-source) bölümüne bakın.

---

## Gizlilik ve Güvenlik

- Kayıtlı parolalar ve anahtarlar sistem anahtar zincirinizde saklanır (macOS Keychain, Windows Kimlik Bilgisi Yöneticisi veya Linux'ta libsecret). Yapay zekâ sağlayıcı anahtarları uygulama günlüklerine yazılmaz.
- Bellekte tutulan gizli veriler bırakıldıklarında sıfırlanır (zeroize).
- Sunucu anahtarlarına ilk kullanımda güvenilir ve `~/.ssh/known_hosts` ile doğrulanır. Değişen bir anahtar reddedilir.
- Yapay zekâ sağlayıcısına gönderilen metin önce kimlik bilgisi sansüründen geçer.
- Oturum kaydı varsayılan olarak kapalıdır. Kayıtlar cihazınızda şifrelenir, Bulut Eşitleme'nin dışında tutulur ve yazdıklarınızı kaydetmez.
- Bildirimler ve Denetim varsayılan olarak kapalıdır. Açtığınızda veriler hassas ayrıntıları şifrelenmiş biçimde cihazınızda kalır ve yalnızca OxideTerm içindeki işlemleri kapsar.
- `.oxide` paketleri, Argon2id (256 MB bellek, 4 yineleme) ile türetilen bir anahtarla ChaCha20-Poly1305 kullanılarak şifrelenir.

---

<a id="faq"></a>

## SSS

- **OxideTerm hesap, telemetri veya yapay zekâ gerektirir mi?**
  Hayır. Hesap sistemi ve telemetri yoktur. OxideSens AI varsayılan olarak kapalıdır. Yalıtılmış ağlarda güncelleme denetimlerini, sürüm geçmişi isteklerini ve eklenti mağazası isteklerini kapatmak için `--offline` parametresini verin (veya Ayarlar'dan çevrimdışı modu açın).
- **Parolalar ve özel anahtarlar nasıl saklanır?**
  Kimlik bilgileri sistem anahtar zincirinize (macOS Keychain, Windows Kimlik Bilgisi Yöneticisi veya Linux libsecret) kaydedilir; bellekteki gizli veriler bırakıldığında sıfırlanır. Düz ayar dosyaları yalnızca hassas olmayan üst verileri ve güvenli başvuruları saklar.
- **Mevcut sunucularımı içe aktarabilir miyim?**
  Evet. Kaydetmeden önce önizlemeyle doğrudan `~/.ssh/config`, SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell, XTerminal, PuTTY ve `.oxide` paketlerinden içe aktarabilirsiniz.
- **Pencere GPU'mda çizilmiyorsa veya boş görünüyorsa ne yapmalıyım?**
  OxideTerm'i `OXIDETERM_RENDER_PROFILE=compatibility` ile başlatın ve GPU, Wayland/X11 ile IME ayar notları için [sorun giderme kılavuzuna](../../docs/user-guide/en/troubleshooting.md) bakın.
- **CLI, eklenti API'si ve MCP başvuruları nerede?**
  [CLI başvurusuna](../../docs/user-guide/en/cli.md), [eklenti geliştirme ve API kılavuzuna](../../docs/user-guide/en/plugin-development.md), [AI ve MCP kılavuzuna](../../docs/user-guide/en/ai-and-mcp.md) ve tam [kullanıcı kılavuzuna](../../docs/user-guide/en/README.md) göz atın.

---

<a id="build-from-source"></a>

## Kaynaktan Derleme

Rust'a (`rustup`, `rust-toolchain.toml` içinde sabitlenen araç zincirini kurar) ve GPUI çalıştırabilen bir masaüstü ortamına ihtiyacınız vardır.

```bash
# Uygulamayı çalıştırın
cargo run

# oxideterm CLI'sini derleyin
./scripts/build/build-cli.sh

# İsteğe bağlı Linux uzak ajanını derleyin
./scripts/build/build-agent.sh
```

Nix ile `nix build .#oxideterm`, `nix run .#oxideterm` veya `nix develop` kullanın. CLI çıktısı `crates/app/oxideterm-gpui-app/resources/cli-bin/<target-triple>/oxideterm` konumuna yerleştirilir.

### Mimarisi

Masaüstünde arayüz, terminal oturumları ve SSH tek bir Rust işleminde çalışır; isteğe bağlı uzak ajan ve platform yardımcıları ayrı çalışır. PTY veya SSH çıktısı terminal öykünücüsünden geçerek paylaşılan GPUI tuvaline ulaşır. Tarayıcı konağı aynı öykünücüyü, tuvali ve çalışma alanı kabuğunu kendi aktarımlarıyla yeniden kullanır.

`NodeRouter`, DashMap tabanlı bir havuz olan `SshConnectionRegistry`'den bağlantıları dağıtır; böylece bir terminal kendi bağlantısını kullanacak biçimde ayarlanmadıkça terminal bölmeleri, SFTP, yönlendirmeler ve düzenleyici sunucu başına tek bir SSH bağlantısını paylaşır. Her bağlantı `connecting → active → idle → link_down → reconnecting` durumlarından geçer. Bir atlama sunucusu başarısız olduğunda arkasındaki sunucular `link_down` durumuna geçer. Her yönlendirme kuralı kendi dinleyicisini çalıştırır. Yeniden bağlandıktan sonra SFTP oturumları yeni bağlantıda yeniden edinilir ve eski bağlantıda başlatılan bir işlem hiçbir zaman sessizce taşınmaz.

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

Sıradaki okumalar: [geliştirme kılavuzu](../../docs/development/README.md), [crate haritası](../../docs/development/crate-map.md) ve [mimari genel bakışı](../../docs/user-guide/en/architecture.md).

---

## Katkıda Bulunma

Kod, belge, çeviri, eklenti, test ve hata yineleme adımlarının tümüne açığız. Büyük bir değişiklik için önce issue açın. [CONTRIBUTING.md](../../docs/CONTRIBUTING.md) pull request hazırlama adımlarını açıklar.

Hata bildirimleri, hassas verileri temizlenmiş bir tanılama paketiyle çok daha hızlı çözülür:

```bash
oxideterm report --bundle ./oxideterm-report.zip
```

Kaynak kopyasından çalıştırırken `cargo run -p oxideterm-cli -- report --bundle ./oxideterm-report.zip` komutunu kullanın.

### Katkıda Bulunanlar

OxideTerm'i daha iyi hâle getirmeye yardımcı olan herkese teşekkürler.

<p align="center">
  <a href="https://github.com/AnalyseDeCircuit/oxideterm/graphs/contributors">
    <img src="https://contrib.rocks/image?repo=AnalyseDeCircuit/oxideterm" alt="OxideTerm katkıda bulunanları">
  </a>
</p>

---

## Emeği Geçen Açık Kaynak Projeler

OxideTerm şu açık kaynak projeler üzerine kuruludur:

- [russh](https://github.com/warp-tech/russh) ve [aws-lc-rs](https://github.com/aws/aws-lc-rs): SSH protokolü ve kriptografi
- [GPUI](https://gpui.rs/): Zed düzenleyicisinden GPU hızlandırmalı arayüz çatısı
- [Alacritty](https://github.com/alacritty/alacritty): [OxideTerm terminal motoru](../../crates/terminal/oxideterm-terminal-engine/UPSTREAM.md) için uyarlanan ekran, yerel PTY ve başvuru testlerinin kaynağı
- [portable-pty](https://github.com/wez/wezterm/tree/main/pty): Windows'ta ConPTY kullanan yerel kabuklar
- [Tokio](https://tokio.rs): eşzamansız çalışma zamanı
- [Wasmtime](https://wasmtime.dev/): WASM eklentilerini çalıştırır
- [tree-sitter](https://tree-sitter.github.io/): düzenleyicide sözdizimi vurgulama

---

## Bağlantılar

- [LINUX DO](https://linux.do/)

---

## Lisans

OxideTerm ek kısıtlama olmaksızın [GPL-3.0-only](../../LICENSE) altında lisanslanmıştır. Bağımlılık bildirimleri [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md) ve [NOTICE](../../NOTICE) dosyalarındadır.

OxideTerm'i yalnızca sahip olduğunuz veya erişim yetkiniz bulunan sistemlerde kullanın. Tam yasal bildirim [LEGAL.md](../../LEGAL.md) dosyasındadır.

## Star History

<a href="https://www.star-history.com/?repos=AnalyseDeCircuit%2Foxideterm&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
 </picture>
</a>
