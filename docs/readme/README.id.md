<div align="center">

<img src="../../docs/media/readme-header/en.png" alt="OxideTerm — Emulator terminal berperforma tinggi & klien SSH native." width="920">

---

[![Rilis terbaru](https://img.shields.io/github/v/release/AnalyseDeCircuit/oxideterm?label=release)](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest)
[![Platform](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue)](#install)
[![Lisensi](https://img.shields.io/badge/license-GPL--3.0-blue)](../../LICENSE)
[![Komunitas LINUX DO](https://img.shields.io/badge/LINUX-DO-FFB003.svg)](https://linux.do/)
[![WeChat](https://img.shields.io/badge/WeChat-Join-07C160?logo=wechat&logoColor=white)](https://github.com/AnalyseDeCircuit/oxideterm/issues/752)
[![OxideTerm Mobile](https://img.shields.io/badge/OxideTerm%20Mobile-iOS%20%26%20Android-E26722?logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZmlsbD0iI2ZmZmZmZiIgZD0iTTguNSAyaDdsMS44IDEuOC00LjEgNC4xSDkuOEw2LjIgNC4zIDguNSAyem0xMC4yIDMuMkwyMC41IDd2OC41bC00LjItMi40VjguNWwyLjQtMy4zek0zLjUgOC41bDQuMiAyLjR2NC42bC0yLjQgMy4zTDMuNSAxN1Y4LjV6bTE0LjMgMTEuMkwxNS41IDIyaC03bC0xLjgtMS44IDQuMS00LjFoMy40bDMuNiAzLjZ6Ii8%2BPC9zdmc%2B)](https://github.com/AnalyseDeCircuit/OxideTerm-mobile)
[![Bintang](https://img.shields.io/github/stars/AnalyseDeCircuit/oxideterm?style=social)](https://github.com/AnalyseDeCircuit/oxideterm/stargazers)

[**Unduh**](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest) ·
[**Dokumentasi**](https://oxideterm.app) ·
[**Catatan perubahan**](../../.github/release-notes/stable-changelog.md) ·
[**FAQ**](#faq) ·
[**Laporkan masalah**](https://github.com/AnalyseDeCircuit/oxideterm/issues)

[English](../../README.md) | [简体中文](README.zh-Hans.md) | [繁體中文](README.zh-Hant.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | [Français](README.fr.md) | [Deutsch](README.de.md) | [Español](README.es.md) | [Italiano](README.it.md) | [Português](README.pt-BR.md) | [Tiếng Việt](README.vi.md) | [Bahasa Indonesia](README.id.md) | [Türkçe](README.tr.md) | [Polski](README.pl.md) | [Русский](README.ru.md) | [Українська](README.uk.md) | [العربية](README.ar.md)

<img src="../../docs/screenshots/dashboard.png" alt="Dasbor topologi koneksi langsung yang menampilkan statistik pool lokal serta node SSH, Mosh, dan RDP aktif" width="920">

</div>

---

## Apa itu OxideTerm

OxideTerm adalah klien SSH native yang gratis dan sumber terbuka untuk macOS, Windows, dan Linux. Bekerja di server biasanya berarti berpindah-pindah di antara beberapa aplikasi: PuTTY atau Xshell untuk terminal, WinSCP untuk file, VS Code untuk menyunting konfigurasi, dan alat lain untuk memantau beban sistem. Itu banyak perpindahan jendela dan banyak konsumsi memori. OxideTerm menyatukan semuanya dalam satu jendela. Hubungkan ke server, dan terminal, file, penerusan port, editor kode, serta pemantauan host langsung tersedia di sana, lengkap dengan asisten AI saat Anda membutuhkannya. Antarmukanya digambar secara native di GPU, tetap di bawah 100 MB saat diam, serta cepat dibuka, dipindah, dan digulir.

## Mengapa OxideTerm

- **Bawa host Anda bersama Anda.** Impor dari `~/.ssh/config` atau dari SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell, dan XTerminal. Anda dapat mempratinjau semuanya sebelum disimpan.
- **Berjalan di mana saja, terhubung ke apa saja.** macOS, Windows, dan Linux (x64, ARM64, RISC-V, LoongArch64), ditambah [iOS & Android](https://github.com/AnalyseDeCircuit/OxideTerm-mobile). SSH, SFTP, RDP/VNC/SPICE, Mosh, Eternal Terminal, Docker, Serial, Telnet, dan BLE, dari server OpenSSH lawas hingga KEX pasca-kuantum dan SM2/SM3/SM4 (GMSSL).
- **Dipelihara secara aktif dan diperbarui secara berkala.**
- **Hemat memori.** Digambar di GPU menggunakan [GPUI](https://gpui.rs/), kerangka kerja di balik Zed. Tanpa Electron, tanpa WebView, tanpa GC. Sekitar 81 MB saat diam di macOS dan 24 MB di Windows, dengan scrollback terkompresi.
- **Sesuaikan dengan gaya Anda.** Tema aplikasi dan terminal terpisah, editor tema bawaan, efek kaca buram, latar belakang gambar dan video, serta hingga 16 panel terpisah dalam satu tab.
- **Siap luring, AI opsional.** Satu sakelar, atau opsi `--offline`, menonaktifkan pemeriksaan pembaruan, riwayat versi, dan permintaan marketplace plugin, sementara koneksi lokal dan intranet tetap berjalan, cocok untuk jaringan terisolasi. AI tetap mati sampai Anda menyalakannya. Tanpa akun dan tanpa telemetri.
- **Dibangun untuk agen pemrograman.** Claude Code dan Codex terhubung melalui ACP, CLI agen lain dapat diluncurkan dengan satu klik, dan MCP memungkinkan agen membaca terminal yang terbuka serta terhubung ke host dengan izin yang dapat Anda cabut. Dilengkapi keterampilan `SKILL.md` dan IDE jarak jauh bawaan.

<details>
<summary><b>Perbandingan memori dengan OxideTerm 1.x</b></summary>

Penggunaan memori saat diam sebelum dan sesudah perpindahan dari Tauri (1.x) ke GPUI native (2.0). Angka 1.x mencakup proses WebView-nya.

| Platform | 1.x (Tauri) | 2.0 (native) | Pengurangan |
|---|---:|---:|---:|
| macOS | 318.7 MB | 81.3 MB | 74% |
| Windows | 182.4 MB | 23.5 MB | 87% |

![Memori saat diam OxideTerm 1.x dan 2.0 di monitor proses sistem](../../docs/screenshots/oxideterm-memory-comparison.png)

</details>

<details>
<summary><b>Perbandingan penyimpanan scrollback dengan xterm.js (perkiraan)</b></summary>

Untuk 20 terminal dengan masing-masing satu juta baris, baris scrollback memakan **3,28 GiB** di OxideTerm dibandingkan **26,82 GiB** di xterm.js, atau **87,8% lebih hemat**.

![Perkiraan penyimpanan untuk 20 juta baris: 26,82 GiB untuk xterm.js dan 3,28 GiB untuk OxideTerm, pengurangan 87,8%.](../../docs/screenshots/oxideterm-scrollback-comparison.png)

- **xterm.js 6.0.0** · [tiga bilangan bulat 32-bit per sel](https://github.com/xtermjs/xterm.js/blob/6.0.0/src/common/buffer/BufferLine.ts#L18-L61) · `120 × 3 × 4 = 1.440 B`
- **OxideTerm 2.5.3** · [header baris 56 byte](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/grid/row.rs#L14-L34) + [teks 120 byte](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/term/cell/history.rs#L321-L335) · `56 + 120 = 176 B`

Perkiraan ini mengasumsikan sistem 64-bit dan 120 kolom yang diisi ASCII bergaya bawaan, tanpa karakter berulang di akhir baris. Ini tidak mencakup overhead objek JavaScript, kapasitas cadangan, overhead alokator, dan sumber daya rendering. Unicode dan gaya teks dapat mengubah hasilnya.

</details>

---

## Tangkapan Layar

Tangkapan layar berikut menggunakan koneksi demo, port yang mendengarkan, file, dan isi editor contoh.

### Layar Selamat Datang

Lanjutkan koneksi tersimpan, buka terminal lokal, atau impor koneksi dari layar selamat datang.

![Layar selamat datang OxideTerm dengan koneksi tersimpan dan tindakan cepat](../../docs/screenshots/welcome.png)

### Ruang Kerja Campuran

Terminal SSH, terminal lokal, catatan Markdown, dan SFTP bersama dalam satu tab. Campurkan halaman dari berbagai server dan mesin lokal Anda hingga 16 panel.

![Ruang kerja empat panel yang menggabungkan SSH, terminal lokal, catatan, dan SFTP](../../docs/screenshots/mixed-workspace.png)

### Pengelola Koneksi

Atur koneksi tersimpan dalam grup serta impor dari konfigurasi SSH atau klien lain.

![Pengelola Koneksi dengan koneksi demo yang dikelompokkan](../../docs/screenshots/session-manager.png)

### Terminal

Sesi SSH. Bilah samping mencantumkan apa saja yang bisa dibuka di server ini: terminal tambahan, SFTP, IDE, dan penerusan port.

![Terminal SSH dengan keluaran berwarna dan tindakan koneksi di bilah samping](../../docs/screenshots/terminal/SSHTERMINAL.png)

### File

Folder lokal dan jarak jauh berdampingan, dengan antrean transfer di bagian bawah.

![Pengelola file SFTP dua panel dengan antrean transfer](../../docs/screenshots/sftp/sftp.png)

### IDE

Buka proyek jarak jauh dan sunting file-nya di dalam tab.

![Proyek jarak jauh terbuka di IDE bawaan](../../docs/screenshots/miniIDE/miniide.png)

### Penerusan Port

OxideTerm mencantumkan port yang sedang mendengarkan di server. Teruskan port mana pun dengan satu klik, atau gunakan penerusan cepat untuk alat seperti Jupyter.

![Halaman penerusan port dengan prasetel cepat dan daftar port yang mendengarkan di jarak jauh](../../docs/screenshots/PORTFORWARD/PORTFORWARD.png)

### Desktop Jarak Jauh

Buka desktop RDP di tab ruang kerja, dengan kontrol ukuran tampilan dan penyambungan ulang di bawah.

![Desktop RDP di dalam ruang kerja OxideTerm](../../docs/screenshots/rdp-desktop.png)

### Pengelola Plugin

Kelola plugin terpasang dan jelajahi marketplace.

![Pengelola plugin yang menampilkan plugin terpasang dan filter kategori](../../docs/screenshots/plugin-manager.png)

### Sinkronisasi Cloud

Periksa status dan riwayat sinkronisasi terenkripsi yang dihosting sendiri.

![Ringkasan Oxide Cloud Sync dengan detail versi demo dan aktivitas terbaru](../../docs/screenshots/cloud-sync.png)

<details>
<summary><b>Lihat cara menyunting file di dalam kontainer Docker</b></summary>

![Menyunting dan menyimpan file di dalam kontainer Docker pada OxideTerm](../../docs/media/container-file-edit.gif)

</details>

---

## Fitur

Item bertanda *(plugin)* dipasang dari Marketplace Plugin di dalam aplikasi.

### Ruang Kerja

- Pengelola Koneksi untuk mencari, mengurutkan, mengelompokkan, mengimpor, dan mengekspor koneksi tersimpan, lengkap dengan grup bersarang, tag, warna, ikon, dan catatan
- Impor dari `~/.ssh/config`, termasuk blok `Match`, rantai `ProxyJump`, dan `RemoteCommand`, dengan sinkronisasi pembaruan host yang diimpor
- Impor dari SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell, dan XTerminal (SSH), dengan pratinjau sebelum menyimpan
- Cakupan tab untuk menampilkan semua tab, halaman global, terminal lokal, atau satu server tertentu, sementara sesi tersembunyi tetap berjalan
- Hingga 16 panel dalam satu tab, menggabungkan terminal, SFTP, IDE, penerusan port, catatan, pengaturan, dan desktop jarak jauh
- Jendela terpisah: pindahkan tab ke jendelanya sendiri lalu kembalikan tanpa memutus sesinya
- Susun 2–16 terminal yang terbuka ke dalam satu kisi tanpa menyambung ulang
- Palet perintah untuk tindakan dan koneksi tersimpan, serta mode Zen untuk fokus pada satu halaman
- Profil terminal lokal tersimpan dengan shell, direktori awal, dan ikon masing-masing
- Pemulihan ruang kerja, ukuran jendela, status layar penuh, dan penempatan layar saat aplikasi dibuka kembali

### Terminal

- Deteksi otomatis shell lokal: shell Unix, Command Prompt, Windows PowerShell, PowerShell Core, Git Bash, dan Nushell
- Panel terpisah dengan pembatas yang dapat diseret, di mana pembagian lokal baru terbuka di direktori kerja yang sama
- Pencarian dengan ekspresi reguler, pencocokan huruf besar/kecil, dan kueri multibaris, disimpan terpisah di setiap panel
- Integrasi shell untuk Bash, Zsh, Fish, Nushell, dan PowerShell yang melacak direktori kerja, kode keluar, dan penanda perintah, serta dapat dipasang ke server jarak jauh langsung dari aplikasi
- Pelipatan perintah yang meringkas keluaran selesai sambil mempertahankan status keluarnya
- Bilah perintah bawah dengan masukan multibaris, riwayat, pelengkapan perintah bawaan maupun kustom, serta Perintah Cepat
- Saran riwayat fuzzy, ditambah riwayat per koneksi opsional yang bertahan setelah restart
- Mode Ketik Bebas (Free Type Mode) untuk menyunting perintah saat ini dengan tetikus
- Sunting tempelan multibaris sebelum dikirim, dengan urungkan dan penghapusan pagar kode
- Pemicu yang memantau keluaran berdasarkan kecocokan teks atau regex, lalu mengirim masukan, menjalankan Perintah Cepat, meluncurkan program, atau mengubah kecocokan menjadi tindakan yang bisa diklik
- Pewarnaan semantik untuk keluaran polos seperti kesalahan, status Git, izin file, alamat, dan tanggal, ditambah sorotan kata kunci dan regex
- URL dan jalur file yang bisa diklik, stempel waktu per baris hingga milidetik, serta penanda keluaran belum dibaca pada tab
- Grafis Sixel dan Kitty, termasuk animasi Kitty
- Mode kontrol `tmux -CC` native dengan tata letak panel dan pembatas yang dapat diseret
- Grup sinkronisasi yang mengirim ketikan Anda ke beberapa terminal sekaligus, serta pengirim perintah teks atau hex dengan jeda, interval, dan pengulangan
- Perintah Cepat dengan grup, penyematan, parameter teks, pilihan, atau rahasia, serta aturan host tempat perintah ditampilkan
- [Log sesi](../../docs/user-guide/en/desktop.md#session-logs) yang diperbarui secara langsung, dengan templat nama file, batas ukuran dan retensi, serta kode ANSI opsional
- Rekaman `.cast` dengan pemutar bawaan
- Salin, potong, dan tempel yang bekerja pada pilihan Vim, Neovim, atau Emacs, baik lokal maupun pada sesi SSH yang didukung
- Pengaturan urutan Backspace/Delete dan penyandian teks per koneksi

### Koneksi

- Masuk SSH dengan kata sandi, kunci privat, sertifikat OpenSSH, kunci terkelola, agen SSH, prompt keyboard-interactive, atau Kerberos
- Penemuan agen SSH atau titik akhir agen kustom (`SSH_AUTH_SOCK` di macOS dan Linux, `\\.\pipe\openssh-ssh-agent` di Windows), serta penerusan agen
- Kunci Ed25519, RSA, dan ECDSA; sandi ChaCha20-Poly1305 dan AES-GCM; urutan algoritma yang dapat diatur; serta opsi kompatibilitas untuk server lawas
- Pembuatan dan pengisian otomatis kode TOTP saat prompt verifikasi yang cocok muncul, baik di server tujuan maupun di jump host mana pun
- Kunci keamanan FIDO (`ed25519-sk`, `ecdsa-sk`) dengan prompt PIN dan sentuhan *(plugin)*
- Rantai jump host dengan autentikasi terpisah untuk setiap hop, proksi hulu HTTP CONNECT dan SOCKS5, serta ProxyCommand
- Penyambungan ulang Grace Period yang memulihkan penerusan port, melanjutkan transfer, dan membuka kembali file editor di koneksi baru
- Satu koneksi bersama per server, atau autentikasi terpisah untuk setiap terminal baru
- Penerusan X11, baik tepercaya maupun tidak tepercaya
- Koneksi sementara tanpa menyimpan, serta tautan `ssh://`, `telnet://`, `mosh://`, `rdp://`, dan `vnc://` yang langsung terbuka di aplikasi
- Mosh dengan prediksi gema lokal adaptif *(plugin)*
- Eternal Terminal (ET) dengan bootstrap SSH, sesi persisten saat jaringan berubah, jump host, dan penerusan port lokal/balik *(plugin)*
- Telnet dengan negosiasi opsi, perutean proksi, dan akhiran baris yang dapat dikonfigurasi
- Port serial dengan baud rate, data bits, parity, stop bits, flow control, masukan/keluaran hex, serta kontrol Break, DTR, dan RTS
- Terminal Bluetooth LE melalui Nordic UART Service atau karakteristik GATT kustom

### File dan Transfer

- Pengelola file lokal dan jarak jauh dua panel dengan favorit, pelengkapan jalur, serta tampilan daftar atau pohon
- Penanda buku berpasangan lokal dan jarak jauh yang disimpan per koneksi
- Antrean transfer dengan transfer paralel, batas kecepatan, ETA, jeda, lanjutkan, dan coba lagi, serta transfer SFTP yang terputus kembali dalam keadaan dijeda setelah restart
- Timpa, lewati, atau ganti nama saat terjadi konflik, untuk satu file atau semuanya
- SFTP dengan fallback SCP otomatis untuk host tanpa subsistem SFTP
- Koneksi SFTP mandiri, serta transfer antarserver yang diteruskan melalui aplikasi
- FTP dan FTPS eksplisit
- Seret dan lepas file ke terminal SSH untuk mengunggahnya ke direktori saat ini
- `trz`/`tsz` (trzsz) dan `rz`/`sz` (ZMODEM) dari shell jarak jauh, serta XMODEM, YMODEM, dan ZMODEM pada koneksi serial
- Pratinjau untuk teks, kode, Markdown, gambar, audio, video, hex, dan fon
- Penampil PDF, SQLite, sertifikat, dan biner *(plugin)*
- Lompat dari terminal ke direktori yang sama di SFTP, dan kirim direktori SFTP kembali ke terminal

### Editor dan IDE

- IDE jarak jauh melalui SFTP, perintah shell biasa, atau agen jarak jauh yang menambahkan pengindeksan simbol, pelengkapan kode, dan pemantauan file
- Ubah terminal yang diam menjadi IDE dengan pengguna, kontainer, dan direktori yang sama
- Tab, pohon proyek dengan pilih banyak, pencarian proyek, serta cari dan ganti dengan regex dan grup tangkapan
- File hingga 100 MiB, dengan penyandian, BOM, dan akhiran baris tetap terjaga
- Penyimpanan aman dengan penanganan konflik, dan simpan otomatis opsional saat berpindah tab
- File terbuka dan suntingan belum disimpan dipulihkan setelah restart
- Tampilan Git untuk cabang, worktree, staging, riwayat, hitungan ahead/behind, dan status merge atau rebase
- Deteksi dan eksekusi tugas proyek
- Penyorotan sintaksis bawaan untuk 15 bahasa, dan lebih dari 20 bahasa tambahan melalui plugin *(plugin)*
- Pratinjau Markdown dengan tabel, rumus matematika, dan catatan kaki

### Penerusan Port dan Jaringan

- Penerusan lokal, jarak jauh, dan dinamis (SOCKS5) dengan aturan tersimpan yang dapat berjalan otomatis bersama koneksi
- Deteksi port yang mendengarkan di server dan penerusan dengan satu klik
- Terowongan SSH mandiri yang berjalan tanpa terminal, secara opsional dimulai saat aplikasi diluncurkan
- Penerusan dipulihkan setelah penyambungan ulang, sedangkan aturan yang Anda hentikan tetap berhenti
- Pengaturan proksi seluruh aplikasi, serta sertifikat tepercaya sistem (termasuk CA perusahaan) untuk permintaan jaringan aplikasi
- Tampilan topologi koneksi dan debugging soket ad-hoc

### Desktop Jarak Jauh

- RDP dan VNC dengan papan ketik, tetikus, papan klip, penskalaan, dan penyambungan ulang *(plugin)*
- RDP lintas beberapa monitor, dengan profil kualitas jaringan *(plugin)*
- VNC melalui VeNCrypt TLS *(plugin)*
- RDP dan VNC melalui jump host SSH *(plugin)*
- Aplikasi WSLg dalam penampil bawaan (Windows)

### Alat Host

- Berjalan di mesin lokal maupun di server SSH mana pun
- CPU, memori, swap, disk, jaringan, beban, dan latensi dengan grafik tren
- Proses (sinyal, hentikan dan lanjutkan, nice), layanan (systemd, launchd, BSD, dan Windows), tugas terjadwal, dan paket, termasuk pembaruan serta penghapusan winget di Windows
- Log dengan prasetel dan mode ikuti, port yang mendengarkan beserta petunjuk eksposur, serta sistem berkas dengan peringatan ruang rendah
- Kontainer Docker: status, port, mulai, hentikan, mulai ulang, dan log
- Pemantauan GPU dan NPU untuk NVIDIA, AMD ROCm, Hygon DCU, Huawei Ascend, Intel XPU, Moore Threads MUSA, dan Cambricon
- Sesi tmux, Zellij, dan Herdr: lampirkan, buat, bagi, dan ganti nama
- Dasbor pool koneksi dan matriks koneksi, serta latensi SSH di bilah alat terminal

### OxideSens AI

- OpenAI (termasuk Responses API), Anthropic, Gemini, DeepSeek, xAI Grok, Xiaomi MiMo, Ollama, atau titik akhir apa pun yang kompatibel dengan OpenAI, lengkap dengan kontrol tingkat penalaran
- Konteks dari terminal, file, dan pengaturan yang Anda pilih, serta alat untuk menjalankan perintah, mengendalikan program interaktif, menyunting file, dan mentransfer data
- Mode baca-saja, bawaan, atau tanpa persetujuan; izin alat per kategori; aturan kebijakan perintah; serta peninjauan ekstra untuk perintah destruktif atau yang berkaitan dengan kredensial
- Lampiran gambar, percabangan percakapan, penyuntingan pesan, dan antrean tindak lanjut
- Subagen yang bekerja secara paralel, tugas latar belakang, dan tugas yang dilanjutkan setelah interupsi
- Codex dan Claude Code melalui ACP, ditambah peluncur untuk OpenCode, Antigravity, Cursor, Grok Build, GitHub Copilot CLI, Qwen Code, dan Kimi CLI *(plugin)*
- Server MCP melalui stdio, Streamable HTTP, atau SSE lawas
- Kontrol MCP Eksternal, yang memungkinkan editor dan alat AI lain memakai koneksi tersimpan Anda melalui OxideTerm, dengan izin per grup alat yang dapat Anda berikan dan cabut
- [Agent Skills](../../docs/agent-skills.md) (`SKILL.md`) dengan pelengkapan `/skill-name`
- Basis pengetahuan catatan Markdown dengan pencarian kata kunci BM25 dan vektor HNSW, tokenisasi CJK, serta diagram Mermaid di pratinjau

### Keamanan

- Kunci Aplikasi dengan Touch ID (macOS) atau Windows Hello (Windows), sementara koneksi tetap berjalan
- Kata sandi `sudo` dan `su` tersimpan yang ditawarkan saat prompt muncul, dibatasi ke mesin lokal, satu koneksi, atau pola host, dengan TOTP opsional untuk prompt dua langkah
- Audit operasi dengan filter, batas retensi, serta ekspor JSON atau CSV
- Rekaman sesi terenkripsi dengan pemutaran, pencarian posisi, dan kontrol kecepatan
- Peninjauan izin sebelum plugin apa pun diaktifkan

### Sinkronisasi dan Cadangan

- Sinkronisasi Cloud melalui WebDAV, penyimpanan kompatibel S3 (termasuk Alibaba Cloud OSS), repositori Git, GitHub Gist, Dropbox, OneDrive, Google Drive, atau HTTP JSON
- Pilih data yang disinkronkan, gabungkan perubahan dari beberapa perangkat, dan selesaikan setiap konflik sendiri
- Cadangan rollback, serta pemulihan dari sinkronisasi yang terputus
- Bundel `.oxide` terenkripsi untuk koneksi, penerusan, pengaturan, Perintah Cepat, dan kunci, dengan opsi lewati, ganti nama, ganti, atau gabungkan saat impor
- Mode portabel yang berjalan dari sebuah folder dengan penyimpanan kunci terenkripsi sendiri
- Pembaruan dalam aplikasi pada kanal Stabil atau Beta

### Personalisasi

- Tampilan terang, gelap, atau mengikuti sistem dengan tema aplikasi dan terminal terpisah, ditambah editor tema
- Gambar latar belakang, animasi, dan video, dengan efek generatif seperti kabut, partikel, meteor, dan kaustik air, serta paket media tambahan *(plugin)*
- Opasitas jendela dan gaya sudut
- Tumpukan fon dengan fon CJK terpisah, ligatur dan ketebalan, serta tipografi editor tersendiri
- Penskalaan antarmuka, gaya kursor, jarak tepi, dan pengaturan gerak
- Pintasan papan ketik kustom, serta pengaturan yang dapat dicari dan diatur ulang
- 16 bahasa antarmuka, masukan IME, dan teks dua arah

### Plugin

| Jenis | Cara berjalan | Akses yang diizinkan |
|---|---|---|
| **Manifest** | Ekstensi deklaratif | Tidak ada; tidak ada kode yang dijalankan |
| **WASM** | Wasmtime/WASI atau proses sidecar | Hanya kapabilitas host yang diberikan |
| **Proses** | Proses lokal biasa | Semua yang dapat diakses program lokal; OS tidak melakukan sandbox |

Pasang plugin proses hanya dari sumber yang Anda percaya. Plugin buatan OxideTerm 1.x mungkin masih muncul di daftar, tetapi 2.x tidak menjalankannya.

### Alat Baris Perintah

Pasang perintah `oxideterm` melalui **Pengaturan → Umum → CLI Companion**. Alat ini berbagi konfigurasi dengan aplikasi, sehingga Anda dapat memeriksa, membuat skrip, dan mencadangkan pengaturan tanpa membuka jendela, atau membuka tab baru dari shell mana pun. Perintah yang mengubah konfigurasi menampilkan rencana dengan `--dry-run`, hanya menerapkan perubahan dengan `--yes`, dan menyimpan cadangan rollback.

```bash
oxideterm terminal --cwd ~/project
oxideterm doctor --strict
oxideterm connections search prod
oxideterm forwards list --format json
oxideterm oxide export ./profile.oxide --connection prod --password-stdin
```

Pelengkapan shell tersedia untuk Bash, Zsh, Fish, PowerShell, dan Elvish. [Panduan CLI](../../docs/user-guide/en/cli.md) mencantumkan setiap perintah.

---

<a id="install"></a>

## Instalasi

Unduh OxideTerm dari [rilis terbaru](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest).

| OS | x64 | ARM64 |
|---|---|---|
| **macOS** | DMG (Intel) | DMG (Apple Silicon) |
| **Windows** | Pemasang (`.exe`) · Portabel (`.zip`) | Pemasang (`.exe`) · Portabel (`.zip`) |
| **Linux** | AppImage · `.deb` · `.rpm` | AppImage · `.deb` · `.rpm` |

Halaman rilis juga menyediakan arsip portabel, tanda tangan digital, dan file `sha256sums.txt` untuk memverifikasi unduhan Anda.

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

Jika Anda menjalankan pemasang `.exe` secara manual dan SmartScreen menampilkan peringatan, pilih **More info → Run anyway**.

### Linux

```bash
# AppImage
chmod +x OxideTerm_*_linux_*.AppImage && ./OxideTerm_*_linux_*.AppImage

# Debian / Ubuntu
sudo apt install ./OxideTerm_*_linux_*.deb

# Fedora / kompatibel RHEL
sudo dnf install ./OxideTerm_*_linux_*.rpm

# Arch Linux (AUR)
yay -S oxideterm-bin

# Nix; pembaruan dikelola oleh Nix
nix run github:AnalyseDeCircuit/oxideterm
```

### Jika jendela tidak tergambar

Atur variabel lingkungan `OXIDETERM_RENDER_PROFILE=compatibility` lalu jalankan ulang OxideTerm.

### Langkah pertama

1. Buka **Pengelola Koneksi** dan tambahkan server, atau impor host dari `~/.ssh/config`.
2. Hubungkan untuk membuka terminal.
3. Dari server yang sama, buka SFTP, penerusan port, atau IDE.
4. Untuk menggunakan OxideSens, tambahkan penyedia AI di **Pengaturan**.

[Dokumentasi](https://oxideterm.app) membahas bagian aplikasi lainnya. Untuk membangun OxideTerm sendiri, lihat [Membangun dari sumber](#build-from-source).

---

## Privasi dan Keamanan

- Kata sandi dan kunci tersimpan disimpan di keychain sistem Anda (macOS Keychain, Windows Credential Manager, atau libsecret di Linux). Kunci penyedia AI tidak pernah dicatat di log aplikasi.
- Rahasia yang berada di memori dinolkan (zeroized) saat dilepaskan.
- Kunci host dipercaya saat penggunaan pertama dan diperiksa terhadap `~/.ssh/known_hosts`. Kunci yang berubah akan ditolak.
- Teks yang dikirim ke penyedia AI melewati penyuntingan/redaksi kredensial terlebih dahulu.
- Perekaman sesi nonaktif secara bawaan. Rekaman dienkripsi di perangkat Anda, dikecualikan dari Sinkronisasi Cloud, dan tidak merekam apa yang Anda ketik.
- Notifikasi & Audit nonaktif secara bawaan. Saat diaktifkan, datanya tetap berada di perangkat Anda dengan detail sensitif terenkripsi, dan hanya mencakup aktivitas di dalam OxideTerm.
- Bundel `.oxide` dienkripsi menggunakan ChaCha20-Poly1305 dengan kunci yang diturunkan melalui Argon2id (memori 256 MB, 4 iterasi).

---

## FAQ

- **Apakah OxideTerm memerlukan akun, telemetri, atau AI?**
  Tidak. Tidak ada sistem akun dan tidak ada telemetri. OxideSens AI nonaktif secara bawaan. Gunakan `--offline` (atau aktifkan mode luring di Pengaturan) untuk menonaktifkan pemeriksaan pembaruan, riwayat rilis, dan permintaan marketplace plugin pada jaringan terisolasi.
- **Bagaimana kata sandi dan kunci privat disimpan?**
  Kredensial disimpan di keychain sistem Anda (macOS Keychain, Windows Credential Manager, atau libsecret Linux), dan rahasia di memori dinolkan saat dilepaskan. File pengaturan biasa hanya menyimpan metadata non-sensitif dan referensi aman.
- **Bisakah saya mengimpor host yang sudah ada?**
  Ya. Impor langsung dari `~/.ssh/config`, SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell, XTerminal, PuTTY, dan bundel `.oxide`, dengan pratinjau sebelum menyimpan.
- **Bagaimana jika jendela tidak terender atau terlihat kosong di GPU saya?**
  Jalankan OxideTerm dengan `OXIDETERM_RENDER_PROFILE=compatibility` dan baca [panduan pemecahan masalah](../../docs/user-guide/en/troubleshooting.md) untuk catatan pengaturan GPU, Wayland/X11, dan IME.
- **Di mana referensi CLI, API plugin, dan MCP?**
  Lihat [referensi CLI](../../docs/user-guide/en/cli.md), [panduan pengembangan & API plugin](../../docs/user-guide/en/plugin-development.md), [panduan AI & MCP](../../docs/user-guide/en/ai-and-mcp.md), serta [panduan pengguna lengkap](../../docs/user-guide/en/README.md).

---

<a id="build-from-source"></a>

## Membangun dari Sumber

Anda memerlukan Rust (`rustup` memasang toolchain yang dipin di `rust-toolchain.toml`) dan lingkungan desktop yang dapat menjalankan GPUI.

```bash
# Jalankan aplikasi
cargo run

# Bangun CLI oxideterm
./scripts/build/build-cli.sh

# Bangun agen jarak jauh Linux opsional
./scripts/build/build-agent.sh
```

Dengan Nix, gunakan `nix build .#oxideterm`, `nix run .#oxideterm`, atau `nix develop`. Hasil bangun CLI ditempatkan di `crates/app/oxideterm-gpui-app/resources/cli-bin/<target-triple>/oxideterm`.

### Cara kerjanya

Di desktop, UI, sesi terminal, dan SSH berjalan dalam satu proses Rust; agen jarak jauh opsional dan helper platform berjalan terpisah. Keluaran PTY atau SSH melewati emulator terminal menuju kanvas GPUI bersama. Host peramban menggunakan kembali emulator, kanvas, dan kerangka ruang kerja yang sama dengan transport-nya sendiri.

`NodeRouter` membagikan koneksi dari `SshConnectionRegistry`, sebuah pool berbasis DashMap, sehingga panel terminal, SFTP, penerusan port, dan editor berbagi satu koneksi SSH per server kecuali terminal diatur menggunakan koneksinya sendiri. Setiap koneksi melewati siklus `connecting → active → idle → link_down → reconnecting`. Saat jump host gagal, server di belakangnya masuk ke `link_down`. Setiap aturan penerusan menjalankan listener-nya sendiri. Setelah penyambungan ulang, sesi SFTP diperoleh kembali di koneksi baru, dan operasi yang dimulai di koneksi lama tidak pernah dipindahkan secara diam-diam.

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

Baca selanjutnya: [panduan pengembangan](../../docs/development/README.md), [peta crate](../../docs/development/crate-map.md), dan [gambaran arsitektur](../../docs/user-guide/en/architecture.md).

---

## Berkontribusi

Kode, dokumentasi, terjemahan, plugin, pengujian, dan reproduksi bug sangat diterima. Untuk perubahan besar, buka issue terlebih dahulu. [CONTRIBUTING.md](../../docs/CONTRIBUTING.md) menjelaskan cara menyiapkan pull request.

Laporan bug paling mudah diperbaiki jika menyertakan bundel diagnostik yang telah diredaksi:

```bash
oxideterm report --bundle ./oxideterm-report.zip
```

Dari repositori sumber, jalankan `cargo run -p oxideterm-cli -- report --bundle ./oxideterm-report.zip`.

### Kontributor

Terima kasih kepada semua orang yang membantu menjadikan OxideTerm lebih baik.

<p align="center">
  <a href="https://github.com/AnalyseDeCircuit/oxideterm/graphs/contributors">
    <img src="https://contrib.rocks/image?repo=AnalyseDeCircuit/oxideterm" alt="Kontributor OxideTerm">
  </a>
</p>

---

## Kredit

OxideTerm dibangun di atas proyek sumber terbuka berikut:

- [russh](https://github.com/warp-tech/russh) dan [aws-lc-rs](https://github.com/aws/aws-lc-rs): protokol SSH dan kriptografi
- [GPUI](https://gpui.rs/): kerangka UI berakselerasi GPU dari editor Zed
- [Alacritty](https://github.com/alacritty/alacritty): sumber layar, PTY native, dan uji referensi yang diadaptasi untuk [mesin terminal OxideTerm](../../crates/terminal/oxideterm-terminal-engine/UPSTREAM.md)
- [portable-pty](https://github.com/wez/wezterm/tree/main/pty): shell lokal, menggunakan ConPTY di Windows
- [Tokio](https://tokio.rs): runtime asinkron
- [Wasmtime](https://wasmtime.dev/): menjalankan plugin WASM
- [tree-sitter](https://tree-sitter.github.io/): penyorotan sintaksis pada editor

---

## Tautan

- [LINUX DO](https://linux.do/)

---

## Lisensi

OxideTerm dilisensikan di bawah [GPL-3.0-only](../../LICENSE), tanpa batasan tambahan. Pemberitahuan dependensi terdapat di [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md) dan [NOTICE](../../NOTICE).

Gunakan OxideTerm hanya pada sistem yang Anda miliki atau yang secara sah Anda berwenang mengaksesnya. [LEGAL.md](../../LEGAL.md) berisi pemberitahuan hukum selengkapnya.

## Star History

<a href="https://www.star-history.com/?repos=AnalyseDeCircuit%2Foxideterm&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
 </picture>
</a>
