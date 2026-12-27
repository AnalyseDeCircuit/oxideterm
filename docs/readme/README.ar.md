<div align="center">

<img src="../../docs/media/readme-header/en.png" alt="OxideTerm — محاكي طرفية عالي الأداء وعميل SSH أصلي." width="920">

---

[![أحدث إصدار](https://img.shields.io/github/v/release/AnalyseDeCircuit/oxideterm?label=release)](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest)
[![المنصات](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue)](#install)
[![الترخيص](https://img.shields.io/badge/license-GPL--3.0-blue)](../../LICENSE)
[![مجتمع LINUX DO](https://img.shields.io/badge/LINUX-DO-FFB003.svg)](https://linux.do/)
[![WeChat](https://img.shields.io/badge/WeChat-Join-07C160?logo=wechat&logoColor=white)](https://github.com/AnalyseDeCircuit/oxideterm/issues/752)
[![OxideTerm Mobile](https://img.shields.io/badge/OxideTerm%20Mobile-iOS%20%26%20Android-E26722?logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZmlsbD0iI2ZmZmZmZiIgZD0iTTguNSAyaDdsMS44IDEuOC00LjEgNC4xSDkuOEw2LjIgNC4zIDguNSAyem0xMC4yIDMuMkwyMC41IDd2OC41bC00LjItMi40VjguNWwyLjQtMy4zek0zLjUgOC41bDQuMiAyLjR2NC42bC0yLjQgMy4zTDMuNSAxN1Y4LjV6bTE0LjMgMTEuMkwxNS41IDIyaC03bC0xLjgtMS44IDQuMS00LjFoMy40bDMuNiAzLjZ6Ii8%2BPC9zdmc%2B)](https://github.com/AnalyseDeCircuit/OxideTerm-mobile)
[![النجوم](https://img.shields.io/github/stars/AnalyseDeCircuit/oxideterm?style=social)](https://github.com/AnalyseDeCircuit/oxideterm/stargazers)

[**تنزيل**](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest) ·
[**التوثيق**](https://oxideterm.app) ·
[**سجل التغييرات**](../../.github/release-notes/stable-changelog.md) ·
[**الأسئلة الشائعة**](#faq) ·
[**الإبلاغ عن مشكلة (issue)**](https://github.com/AnalyseDeCircuit/oxideterm/issues)

[English](../../README.md) | [简体中文](README.zh-Hans.md) | [繁體中文](README.zh-Hant.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | [Français](README.fr.md) | [Deutsch](README.de.md) | [Español](README.es.md) | [Italiano](README.it.md) | [Português](README.pt-BR.md) | [Tiếng Việt](README.vi.md) | [Bahasa Indonesia](README.id.md) | [Türkçe](README.tr.md) | [Polski](README.pl.md) | [Русский](README.ru.md) | [Українська](README.uk.md) | [العربية](README.ar.md)

<img src="../../docs/screenshots/dashboard.png" alt="لوحة معلومات مباشرة لطوبولوجيا الاتصالات تعرض إحصاءات المجمّع المحلي (pool) وعُقد SSH و Mosh و RDP النشطة" width="920">

</div>

---

## ما هو OxideTerm

يُعدّ OxideTerm عميل SSH أصليًا ومجانيًا ومفتوح المصدر لأنظمة macOS و Windows و Linux. يعني العمل على خادم عادةً التنقل بين عدة تطبيقات: PuTTY أو Xshell للطرفية (terminal)، و WinSCP للملفات، و VS Code لتعديل الإعدادات، وأداة أخرى لمراقبة الحِمل. وهذا كثير من التنقل وكثير من الذاكرة. يجمع OxideTerm كل ذلك في نافذة واحدة. اتصل بخادم تجد فيها طرفياته وملفاته وتمرير المنافذ (port forwarding) ومحرر الكود ومراقبة المضيف، ومعها مساعد ذكاء اصطناعي متى أردت. يُرسم بشكل أصلي على وحدة معالجة الرسومات (GPU)، ويبقى استهلاكه للذاكرة أقل من &lrm;100 MB في وضع الخمول، ويتميز بسرعة الفتح والتبديل والتمرير.

## لماذا OxideTerm

- **اصطحب مضيفيك (hosts) معك.** استورد من &lrm;`~/.ssh/config` أو من SecureCRT و Xshell و Termius و MobaXterm و WindTerm و Electerm و FinalShell و XTerminal. تعاين كل شيء قبل حفظه.
- **يعمل في كل مكان ويتصل بكل شيء.** macOS و Windows و Linux (x64 و ARM64 و RISC-V و LoongArch64)، إضافةً إلى [iOS و Android](https://github.com/AnalyseDeCircuit/OxideTerm-mobile). SSH و SFTP و RDP/VNC/SPICE و Mosh و Eternal Terminal و Docker والمنفذ التسلسلي (Serial) و Telnet و BLE، من خوادم OpenSSH القديمة إلى SM2/SM3/SM4 (GMSSL) وتبادل المفاتيح (KEX) المقاوم للحوسبة الكمّية (post-quantum).
- **صيانة نشطة وتحديثات منتظمة.**
- **خفيف على الذاكرة.** يُرسم على وحدة GPU باستخدام [GPUI](https://gpui.rs/)، الإطار الذي يقوم عليه Zed. لا Electron ولا WebView ولا مُجمِّع مهملات (GC). نحو &lrm;81 MB في وضع الخمول على macOS و &lrm;24 MB على Windows، مع سجل تمرير (scrollback) مضغوط.
- **خصّصه على ذوقك.** سمات منفصلة للتطبيق والطرفية، ومحرر سمات مدمج، وزجاج مصنفر (frosted glass)، وخلفيات من الصور والفيديو، وحتى 16 جزءًا (pane) مقسّمًا في علامة تبويب واحدة.
- **جاهز للعمل دون اتصال، والذكاء الاصطناعي اختياري.** يعطّل مفتاح واحد، أو الخيار &lrm;`--offline`، فحوص التحديثات وسجل الإصدارات وطلبات سوق الإضافات، بينما تواصل الاتصالات المحلية واتصالات الشبكة الداخلية (intranet) عملها، فيناسب الشبكات المعزولة (air-gapped). يبقى الذكاء الاصطناعي معطّلًا حتى تشغّله. ولا حساب ولا قياس عن بُعد (telemetry) في الحالتين.
- **مبني لوكلاء البرمجة.** يتصل Claude Code و Codex عبر ACP، وتُشغَّل أدوات سطر الأوامر (CLI) الخاصة بوكلاء آخرين بنقرة واحدة، ويتيح MCP للوكلاء قراءة طرفياتك المفتوحة والاتصال بالمضيفين، بصلاحيات يمكنك سحبها. وتأتي معه مهارات `SKILL.md` وبيئة تطوير متكاملة (IDE) بعيدة مدمجة.

<details>
<summary dir="rtl"><b>مقارنة الذاكرة مع OxideTerm 1.x</b></summary>

استهلاك الذاكرة في وضع الخمول قبل الانتقال من Tauri (1.x) إلى GPUI الأصلي (2.0) وبعده. وتشمل أرقام 1.x عمليات WebView التابعة له.

| المنصة | الإصدار 1.x (Tauri) | الإصدار 2.0 (أصلي) | نسبة التخفيض |
|---|---:|---:|---:|
| macOS | 318.7 MB | 81.3 MB | 74% |
| Windows | 182.4 MB | 23.5 MB | 87% |

![استهلاك الذاكرة في وضع الخمول لـ OxideTerm 1.x و 2.0 في أدوات مراقبة عمليات النظام](../../docs/screenshots/oxideterm-memory-comparison.png)

</details>

<details>
<summary dir="rtl"><b>مقارنة تخزين سجل التمرير مع xterm.js (تقدير)</b></summary>

في 20 طرفيةً مع مليون سطر لكل منها، ستشغل صفوف سجل التمرير **&lrm;3.28 GiB** في OxideTerm مقابل **&lrm;26.82 GiB** في xterm.js، أي أقل بنسبة **&lrm;87.8%**.

![تقدير التخزين لـ 20 مليون سطر: 26.82 GiB لـ xterm.js و 3.28 GiB لـ OxideTerm، بتخفيض نسبته 87.8%.](../../docs/screenshots/oxideterm-scrollback-comparison.png)

- مكتبة **xterm.js 6.0.0** · [ثلاثة أعداد صحيحة بطول 32 بت لكل خلية](https://github.com/xtermjs/xterm.js/blob/6.0.0/src/common/buffer/BufferLine.ts#L18-L61) · &lrm;`120 × 3 × 4 = 1,440 B`
- تطبيق **OxideTerm 2.5.3** · [رأس صف بحجم 56 بايت](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/grid/row.rs#L14-L34) + [120 بايت من النص](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/term/cell/history.rs#L321-L335) · &lrm;`56 + 120 = 176 B`

يفترض هذا التقدير نظامًا بعرض 64 بت و 120 عمودًا ممتلئة بنص ASCII بنمط افتراضي، دون أحرف مكررة في نهاية كل سطر. ولا يشمل الكلفة الإضافية لكائنات JavaScript، ولا السعة الاحتياطية، ولا الكلفة الإضافية لمخصّص الذاكرة (allocator)، ولا موارد العرض. وقد يؤدي استخدام Unicode والتنسيق إلى تغيير النتيجة.

</details>

---

## لقطات الشاشة

تستخدم لقطات الشاشة اتصالات ومنافذ مستمعة وملفات ومحتويات محرر تجريبية.

### الترحيب

استأنف اتصالًا محفوظًا أو افتح طرفية محلية أو استورد اتصالات من شاشة الترحيب.

![شاشة ترحيب OxideTerm مع اتصالات محفوظة وإجراءات سريعة](../../docs/screenshots/welcome.png)

### مساحة عمل مختلطة

طرفية SSH وطرفية محلية وملاحظات Markdown و SFTP معًا في علامة تبويب واحدة. اجمع صفحات من خوادم مختلفة ومن جهازك ضمن ما يصل إلى 16 جزءًا.

![مساحة عمل رباعية الأجزاء تجمع SSH وطرفية محلية وملاحظات و SFTP](../../docs/screenshots/mixed-workspace.png)

### مدير الاتصالات (Connection Manager)

نظّم الاتصالات المحفوظة في مجموعات واستوردها من إعدادات SSH أو من عملاء آخرين.

![مدير الاتصالات مع اتصالات تجريبية مجمّعة](../../docs/screenshots/session-manager.png)

### الطرفية

جلسة SSH. يسرد الشريط الجانبي ما يمكنك فتحه على هذا الخادم: المزيد من الطرفيات، و SFTP، وبيئة التطوير المتكاملة، وتمرير المنافذ.

![طرفية SSH بمخرجات ملوّنة وإجراءات الاتصال في الشريط الجانبي](../../docs/screenshots/terminal/SSHTERMINAL.png)

### الملفات

مجلدات محلية وبعيدة جنبًا إلى جنب، وتحتها قائمة انتظار النقل.

![مدير ملفات SFTP ثنائي الأجزاء مع قائمة انتظار نقل](../../docs/screenshots/sftp/sftp.png)

### بيئة التطوير المتكاملة

افتح مشروعًا بعيدًا وعدّل ملفاته في علامات تبويب.

![مشروع بعيد مفتوح في بيئة التطوير المتكاملة المدمجة](../../docs/screenshots/miniIDE/miniide.png)

### تمرير المنافذ

يسرد OxideTerm المنافذ التي يستمع عليها الخادم. مرّر أيًّا منها بنقرة واحدة، أو استخدم تمريرًا سريعًا لأدوات مثل Jupyter.

![صفحة تمرير المنافذ مع إعدادات مسبقة سريعة وقائمة بالمنافذ البعيدة المستمعة](../../docs/screenshots/PORTFORWARD/PORTFORWARD.png)

### سطح المكتب البعيد

افتح سطح مكتب RDP في علامة تبويب مساحة العمل، مع عناصر التحكم في حجم العرض وإعادة الاتصال أسفله.

![سطح مكتب RDP داخل مساحة عمل OxideTerm](../../docs/screenshots/rdp-desktop.png)

### مدير الإضافات

أدر الإضافات المثبّتة وتصفّح سوق الإضافات.

![مدير الإضافات يعرض الإضافات المثبّتة ومرشّحات الفئات](../../docs/screenshots/plugin-manager.png)

### المزامنة السحابية (Cloud Sync)

تحقق من حالة المزامنة المشفّرة ذاتية الاستضافة وسجلها.

![نظرة عامة على Oxide Cloud Sync مع تفاصيل إصدار لغرض العرض التوضيحي وآخر نشاط](../../docs/screenshots/cloud-sync.png)

<details>
<summary dir="rtl"><b>شاهد كيفية تعديل ملف داخل حاوية Docker</b></summary>

![تعديل ملف داخل حاوية Docker وحفظه في OxideTerm](../../docs/media/container-file-edit.gif)

</details>

---

## الميزات

العناصر الموسومة بعلامة *(إضافة)* تُثبَّت من سوق الإضافات (Plugin Marketplace) داخل التطبيق.

### مساحة العمل

- مدير الاتصالات (Connection Manager) للبحث في الاتصالات المحفوظة وفرزها وتجميعها واستيرادها وتصديرها، مع مجموعات متداخلة ووسوم وألوان وأيقونات وملاحظات
- استيراد من &lrm;`~/.ssh/config`، بما في ذلك كتل `Match` وسلاسل `ProxyJump` و `RemoteCommand`، مع إبقاء المضيفين المستوردين محدَّثين
- استيراد من SecureCRT و Xshell و Termius و MobaXterm و WindTerm و Electerm و FinalShell و XTerminal (SSH)، مع معاينة قبل الحفظ
- نطاقات علامات التبويب التي تعرض كل علامات التبويب أو الصفحات العامة أو الطرفيات المحلية أو خادمًا واحدًا، بينما تواصل الجلسات المخفية عملها
- حتى 16 جزءًا في علامة تبويب واحدة، تجمع الطرفيات و SFTP وبيئة التطوير المتكاملة وعمليات تمرير المنافذ والملاحظات والإعدادات وأسطح المكتب البعيدة
- نوافذ منفصلة: انقل علامة تبويب إلى نافذتها الخاصة وأعدها دون إسقاط جلساتها
- رصّ من 2 إلى 16 طرفيةً مفتوحة في شبكة واحدة دون إعادة الاتصال بها
- لوحة أوامر للإجراءات والاتصالات المحفوظة، ووضع Zen للتركيز على صفحة واحدة
- ملفات إعداد محفوظة للطرفيات المحلية، لكل منها صدفتها (shell) ومجلد البدء وأيقونتها
- استعادة مساحة العمل وحجم النافذة وحالة ملء الشاشة وموضع النافذة على الشاشات عند التشغيل

### الطرفية

- اكتشاف تلقائي للصدفات المحلية: صدفات Unix و Command Prompt و Windows PowerShell و PowerShell Core و Git Bash و Nushell
- أجزاء مقسّمة بفواصل قابلة للسحب، حيث يفتح التقسيم المحلي الجديد في مجلد العمل نفسه
- بحث بالتعبيرات النمطية (regular expressions) ومطابقة حالة الأحرف والاستعلامات متعددة الأسطر، يُحفظ منفصلًا في كل جزء
- تكامل الصدفة مع Bash و Zsh و Fish و Nushell و PowerShell يتتبع مجلدات العمل ورموز الخروج وعلامات الأوامر، ويُثبَّت على الخوادم البعيدة من التطبيق
- طيّ الأوامر الذي يخفي المخرجات المنتهية ويحتفظ بحالة الخروج
- شريط أوامر سفلي بإدخال متعدد الأسطر وسجل الأوامر وإكمال للأوامر المدمجة والمخصصة، والأوامر السريعة (Quick Commands)
- اقتراحات تقريبية (fuzzy) من سجل الأوامر، إضافةً إلى سجل اختياري لكل اتصال يبقى بعد إعادة التشغيل
- وضع الكتابة الحرة (Free Type Mode) لتعديل الأمر الحالي بالفأرة
- تعديل النصوص الملصقة متعددة الأسطر قبل إرسالها، مع التراجع وإزالة أسوار الكود (code fences)
- مشغّلات (triggers) تراقب المخرجات بحثًا عن نص أو تطابق تعبير نمطي، ثم ترسل مدخلات أو تشغّل أمرًا سريعًا أو تطلق برنامجًا أو تحوّل التطابق إلى إجراء قابل للنقر
- تلوين دلالي للمخرجات غير المنسّقة مثل الأخطاء وحالات Git والصلاحيات والعناوين والتواريخ، إضافةً إلى تمييز بالكلمات المفتاحية والتعبيرات النمطية
- عناوين URL ومسارات ملفات قابلة للنقر، وطوابع زمنية لكل سطر بدقة المللي ثانية، وعلامات المخرجات غير المقروءة على علامات التبويب
- دعم رسومات Sixel و Kitty، بما فيها الرسوم المتحركة في Kitty
- وضع التحكم الأصلي `tmux -CC` مع تخطيطات الأجزاء والفواصل القابلة للسحب
- مجموعات مزامنة ترسل ما تكتبه إلى عدة طرفيات، ومرسِل أوامر للنص أو النظام السداسي عشر (hex) مع التحكم في الوتيرة والفواصل الزمنية والتكرار
- أوامر سريعة مع مجموعات وتثبيت ومعاملات من نوع نص أو قائمة خيارات أو قيمة سرية، وقواعد تحدد المضيفين التي تظهر عليها
- [سجلات الجلسات](../user-guide/en/desktop.md#session-logs) التي تُحدَّث أثناء عملك، مع قوالب لأسماء الملفات وحدود للحجم والاحتفاظ، ورموز ANSI اختيارية
- تسجيلات &lrm;`.cast` مع مشغّل مدمج
- النسخ والقص واللصق التي تعمل على تحديدات Vim أو Neovim أو Emacs، محليًا وفي جلسات SSH المدعومة
- تسلسلات Backspace و Delete وترميزات النصوص لكل اتصال

### الاتصالات

- تسجيل الدخول عبر SSH بكلمات المرور أو المفاتيح الخاصة أو شهادات OpenSSH أو المفاتيح المُدارة أو وكيل SSH أو مطالبات keyboard-interactive أو Kerberos
- اكتشاف وكيل SSH أو نقطة نهاية وكيل مخصصة (`SSH_AUTH_SOCK` على macOS و Linux، و &lrm;`\\.\pipe\openssh-ssh-agent` على Windows)، وتمرير الوكيل
- مفاتيح Ed25519 و RSA و ECDSA، وخوارزميات التشفير ChaCha20-Poly1305 و AES-GCM، وترتيب قابل للتعديل للخوارزميات، وخيار توافق للخوادم القديمة
- رموز TOTP تُولَّد وتُملأ تلقائيًا عند ظهور مطالبة تحقق مطابقة، على الخادم أو على أي مضيف وسيط (jump host)
- مفاتيح الأمان FIDO (`ed25519-sk` و `ecdsa-sk`) مع مطالبات رقم PIN واللمس *(إضافة)*
- سلاسل المضيفين الوسطاء مع تسجيل دخول منفصل لكل قفزة، وبروكسيات المنبع (upstream) من نوع HTTP CONNECT و SOCKS5، و ProxyCommand
- إعادة الاتصال خلال فترة السماح (Grace Period)، التي تستعيد عمليات تمرير المنافذ وتستأنف عمليات النقل وتعيد فتح ملفات المحرر على الاتصال الجديد
- اتصال مشترك واحد لكل خادم، أو مصادقة منفصلة لكل طرفية جديدة
- تمرير X11، موثوق أو غير موثوق
- اتصالات مؤقتة دون حفظ، وروابط `ssh://`&lrm; و `telnet://`&lrm; و `mosh://`&lrm; و `rdp://`&lrm; و `vnc://`&lrm; التي تُفتح في التطبيق
- دعم Mosh مع توقّع تكيّفي للصدى المحلي (local echo) *(إضافة)*
- دعم Eternal Terminal (ET) مع بدء التشغيل عبر SSH (bootstrap) وجلسات مستمرة عبر تغيّرات الشبكة ومضيفين وسطاء وتمرير منافذ محلي وعكسي *(إضافة)*
- دعم Telnet مع التفاوض على الخيارات والتوجيه عبر البروكسي ونهايات أسطر قابلة للضبط
- المنافذ التسلسلية (Serial) مع معدل الباود وبتات البيانات والتماثل (parity) وبتات الإيقاف والتحكم في التدفق، وإدخال وإخراج بالنظام السداسي عشر، وعناصر تحكم Break و DTR و RTS
- طرفيات Bluetooth LE عبر Nordic UART Service أو خصائص GATT مخصصة

### الملفات وعمليات النقل

- مدير ملفات محلي وبعيد ثنائي الأجزاء مع المفضلة وإكمال المسارات وعرضَي القائمة والشجرة
- إشارات مرجعية مقترنة محلية وبعيدة، تُحفظ لكل اتصال
- قائمة انتظار نقل مع عمليات نقل متوازية وحدود للسرعة والوقت المتبقي المقدّر (ETA) والإيقاف المؤقت والاستئناف وإعادة المحاولة، وعمليات نقل SFTP المقطوعة التي تعود متوقفة مؤقتًا بعد إعادة التشغيل
- الاستبدال أو التخطي أو إعادة التسمية عند التعارض، لملف واحد أو لجميع الملفات
- اتصال SFTP مع رجوع تلقائي إلى SCP للمضيفين الذين لا يوفّرون نظام SFTP الفرعي (subsystem)
- اتصالات SFTP مستقلة، ونقل بين الخوادم يُمرَّر عبر التطبيق
- دعم FTP و FTPS الصريح
- إفلات الملفات على طرفية SSH لرفعها إلى مجلدها الحالي
- الأوامر `trz`/`tsz` (trzsz) و `rz`/`sz` (ZMODEM) من الصدفة البعيدة، وبروتوكولات XMODEM و YMODEM و ZMODEM على اتصالات المنفذ التسلسلي
- معاينات للنصوص والكود و Markdown والصور والصوت والفيديو والنظام السداسي عشر والخطوط
- عارضات PDF و SQLite والشهادات والملفات الثنائية *(إضافة)*
- الانتقال من طرفية إلى المجلد نفسه في SFTP، وإرسال مجلد SFTP إلى الطرفية

### المحرر وبيئة التطوير المتكاملة

- بيئة تطوير متكاملة بعيدة عبر SFTP أو أوامر صدفة عادية أو وكيل بعيد يضيف فهرسة الرموز والإكمال ومراقبة الملفات
- تحويل طرفية خاملة إلى بيئة تطوير متكاملة بالمستخدم نفسه والحاوية نفسها والمجلد نفسه
- علامات تبويب وشجرة مشروع بتحديد متعدد وبحث في المشروع وبحث واستبدال بالتعبيرات النمطية ومجموعات الالتقاط (capture groups)
- ملفات بحجم يصل إلى &lrm;100 MiB، مع الحفاظ على الترميز و BOM ونهايات الأسطر
- حفظ آمن مع معالجة التعارضات، وحفظ تلقائي اختياري عند تبديل علامات التبويب
- استعادة الملفات المفتوحة والتعديلات غير المحفوظة بعد إعادة التشغيل
- عروض Git للفروع وأشجار العمل (worktrees) والتجهيز (staging) والسجل وأعداد التقدّم والتأخر (ahead/behind) وحالات الدمج أو إعادة الأساس (rebase)
- اكتشاف مهام المشروع وتنفيذها
- تلوين الصياغة (syntax highlighting) في 15 لغةً مدمجة، وفي أكثر من 20 لغةً أخرى عبر إضافات *(إضافة)*
- معاينة Markdown مع الجداول والمعادلات والحواشي السفلية

### تمرير المنافذ والشبكات

- تمرير محلي وبعيد وديناميكي (SOCKS5) مع قواعد محفوظة يمكن أن تبدأ مع الاتصال
- اكتشاف المنافذ التي يستمع عليها الخادم وتمريرها بنقرة واحدة
- أنفاق SSH مستقلة تعمل دون طرفية، ويمكن تشغيلها اختياريًا عند بدء التطبيق
- استعادة عمليات تمرير المنافذ بعد إعادة الاتصال، مع بقاء القواعد التي أوقفتها متوقفة
- إعدادات بروكسي على مستوى التطبيق، وشهادات النظام الموثوقة (بما فيها شهادات جهات الإصدار CA المؤسسية) لطلبات التطبيق الشبكية
- عرض طوبولوجيا الاتصالات وتصحيح أخطاء المقابس (sockets) عند الحاجة

### سطح المكتب البعيد

- سطح مكتب بعيد عبر RDP و VNC مع لوحة المفاتيح والفأرة والحافظة والتحجيم وإعادة الاتصال *(إضافة)*
- اتصال RDP عبر عدة شاشات، مع ملفات إعداد لجودة الشبكة *(إضافة)*
- اتصال VNC عبر VeNCrypt TLS *(إضافة)*
- اتصال RDP و VNC عبر مضيفين وسطاء SSH *(إضافة)*
- تطبيقات WSLg في عارض مدمج (Windows)

### أدوات المضيف (Host Tools)

- تعمل على الجهاز المحلي وعلى أي خادم SSH
- وحدة المعالجة المركزية (CPU) والذاكرة وذاكرة التبديل (swap) والأقراص والشبكة والحِمل وزمن الاستجابة، مع مخططات الاتجاه
- العمليات (الإشارات، الإيقاف والمتابعة، nice)، والخدمات (systemd و launchd و BSD و Windows)، والمهام المجدولة والحزم، بما فيها ترقية الحزم وإلغاء تثبيتها عبر winget على Windows
- السجلات مع إعدادات مسبقة ووضع المتابعة، والمنافذ المستمعة مع تلميحات حول التعرّض، وأنظمة الملفات مع تحذيرات انخفاض المساحة
- حاويات Docker: الحالة والمنافذ والبدء والإيقاف وإعادة التشغيل والسجلات
- مراقبة GPU و NPU من NVIDIA و AMD ROCm و Hygon DCU و Huawei Ascend و Intel XPU و Moore Threads MUSA و Cambricon
- جلسات tmux و Zellij و Herdr: الارتباط بها وإنشاؤها وتقسيمها وإعادة تسميتها
- لوحات معلومات مجمّع الاتصالات ومصفوفة الاتصالات، وزمن استجابة SSH في شريط أدوات الطرفية

### OxideSens AI

- دعم OpenAI (بما فيه Responses API) و Anthropic و Gemini و DeepSeek و xAI Grok و Xiaomi MiMo و Ollama أو أي نقطة نهاية متوافقة مع OpenAI، مع عناصر تحكم في جهد التفكير
- سياق من الطرفيات والملفات والإعدادات التي تحددها، وأدوات تنفّذ الأوامر وتدير البرامج التفاعلية وتعدّل الملفات وتنقل البيانات
- وضع القراءة فقط أو الوضع الافتراضي أو وضع العمل دون موافقة، وصلاحيات الأدوات لكل فئة، وقواعد سياسة الأوامر، ومراجعة إضافية للأوامر المدمّرة أو المتعلقة ببيانات الاعتماد
- مرفقات الصور وفروع المحادثة وتعديل الرسائل والرسائل اللاحقة المصطفّة في قائمة انتظار
- وكلاء فرعيون (subagents) يعملون بالتوازي، ومهام في الخلفية، ومهام تستأنف بعد الانقطاع
- دعم Codex و Claude Code عبر ACP، إضافةً إلى أدوات تشغيل OpenCode و Antigravity و Cursor و Grok Build و GitHub Copilot CLI و Qwen Code و Kimi CLI *(إضافة)*
- خوادم MCP عبر stdio أو Streamable HTTP أو SSE القديم
- التحكم الخارجي عبر MCP (External MCP Control)، الذي يتيح للمحررات وأدوات الذكاء الاصطناعي الأخرى استخدام اتصالاتك المحفوظة عبر OxideTerm، بصلاحيات تمنحها لكل مجموعة أدوات ويمكنك سحبها
- [مهارات الوكلاء (Agent Skills)](../agent-skills.md) (`SKILL.md`) مع إكمال لـ &lrm;`/skill-name`
- قاعدة معرفة من ملاحظات Markdown مع بحث بالكلمات المفتاحية BM25 وبحث متجهي HNSW وتقطيع النصوص (tokenization) للغات CJK ومخططات Mermaid في المعاينات

### الأمان

- قفل التطبيق (App Lock) ببصمة Touch ID (macOS) أو Windows Hello (Windows)، مع استمرار الاتصالات في العمل
- كلمات مرور sudo و su المحفوظة التي يُقترح ملؤها عند ظهور المطالبة، ضمن نطاق الجهاز المحلي أو اتصال واحد أو نمط مضيف، مع TOTP اختياري للمطالبات ذات الخطوتين
- تدقيق العمليات مع المرشّحات وحدود الاحتفاظ والتصدير بصيغة JSON أو CSV
- تسجيلات جلسات مشفّرة مع التشغيل والتنقل داخل التسجيل والتحكم في السرعة
- مراجعة الصلاحيات قبل تنشيط أي إضافة

### المزامنة والنسخ الاحتياطي

- المزامنة السحابية عبر WebDAV أو تخزين متوافق مع S3 (بما فيه Alibaba Cloud OSS) أو مستودع Git أو GitHub Gist أو Dropbox أو OneDrive أو Google Drive أو HTTP JSON
- اختيار ما يُزامَن، ودمج التغييرات التي أُجريت على عدة أجهزة، وحل كل تعارض بنفسك
- نسخ احتياطية للتراجع، واسترداد بعد مزامنة منقطعة
- حزم &lrm;`.oxide` مشفّرة للاتصالات وعمليات تمرير المنافذ والإعدادات والأوامر السريعة والمفاتيح، مع التخطي أو إعادة التسمية أو الاستبدال أو الدمج عند الاستيراد
- الوضع المحمول الذي يعمل من مجلد بمخزن مفاتيح مشفّر خاص به
- تحديثات داخل التطبيق على قناة Stable أو Beta

### التخصيص

- مظهر فاتح أو داكن أو حسب النظام مع سمات منفصلة للتطبيق والطرفية، ومحرر للسمات
- صور ورسوم متحركة وفيديوهات للخلفية، مع مؤثرات مولَّدة مثل الضباب والجسيمات والشهب وانكسارات الماء الضوئية (water caustics)، إضافةً إلى حزم وسائط إضافية *(إضافة)*
- عتامة النافذة وأنماط الزوايا
- مجموعات الخطوط (font stacks) مع خطوط CJK منفصلة والحروف المترابطة (ligatures) وأوزان الخط، وإعدادات خطوط منفصلة للمحرر
- تحجيم الواجهة ونمط المؤشر والحشو (padding) وإعدادات الحركة
- اختصارات لوحة مفاتيح مخصصة، وإعدادات قابلة للبحث يمكنك إعادة ترتيبها
- 16 لغةً للواجهة، والإدخال عبر محرر طريقة الإدخال (IME)، والنص ثنائي الاتجاه (bidirectional)

### الإضافات

| النوع | طريقة التشغيل | ما يمكنه الوصول إليه |
|---|---|---|
| **Manifest** | إضافة تصريحية | لا شيء؛ لا يُنفَّذ أي كود |
| **WASM** | Wasmtime/WASI أو عملية جانبية (sidecar) | قدرات المضيف الممنوحة له فقط |
| **Process** | عملية محلية عادية | كل ما يمكن لبرنامج محلي الوصول إليه؛ ولا يعزلها نظام التشغيل في صندوق حماية (sandbox) |

ثبّت إضافات Process من مصادر تثق بها فقط. قد تظل الإضافات المصنوعة لـ OxideTerm 1.x تظهر في القائمة، لكن الإصدار 2.x لا يشغّلها.

### أداة سطر الأوامر

ثبّت الأمر `oxideterm` من **Settings → General → CLI Companion**. يشارك الأمر إعدادات التطبيق، فيمكنك فحص إعداداتك وكتابة نصوص برمجية (scripts) لها ونسخها احتياطيًا دون فتح النافذة، أو فتح علامة تبويب جديدة من أي صدفة. تعرض الأوامر التي تغيّر شيئًا خطة باستخدام &lrm;`--dry-run`، ولا تطبّق إلا باستخدام &lrm;`--yes`، وتحتفظ بنسخة احتياطية للتراجع.

```bash
oxideterm terminal --cwd ~/project
oxideterm doctor --strict
oxideterm connections search prod
oxideterm forwards list --format json
oxideterm oxide export ./profile.oxide --connection prod --password-stdin
```

تتوفر في Bash و Zsh و Fish و PowerShell و Elvish إكمالات تلقائية للصدفة. يسرد [دليل CLI](../user-guide/en/cli.md) كل أمر.

---

<a id="install"></a>

## التثبيت

نزّل OxideTerm من [أحدث إصدار](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest).

| نظام التشغيل | x64 | ARM64 |
|---|---|---|
| **macOS** | DMG (Intel) | DMG (Apple Silicon) |
| **Windows** | ملف التثبيت (&lrm;`.exe`) · نسخة محمولة (&lrm;`.zip`) | ملف التثبيت (&lrm;`.exe`) · نسخة محمولة (&lrm;`.zip`) |
| **Linux** | AppImage · &lrm;`.deb` · &lrm;`.rpm` | AppImage · &lrm;`.deb` · &lrm;`.rpm` |

تحتوي صفحة الإصدار أيضًا على أرشيفات محمولة وتواقيع وملف `sha256sums.txt` للتحقق من التنزيل.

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

اختر **More info → Run anyway** إذا شغّلت ملف التثبيت &lrm;`.exe` يدويًا وعرضت SmartScreen تحذيرًا.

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

### إذا لم تُرسم النافذة

اضبط `OXIDETERM_RENDER_PROFILE=compatibility` في البيئة، ثم ابدأ تشغيل OxideTerm من جديد.

### الخطوات الأولى

1. افتح مدير الاتصالات (**Connection Manager**) وأضف خادمًا، أو استورد المضيفين من &lrm;`~/.ssh/config`.
2. اتصل لفتح طرفية.
3. من الخادم نفسه، افتح SFTP أو تمرير المنافذ أو بيئة التطوير المتكاملة.
4. لاستخدام OxideSens، أضف مزوّد ذكاء اصطناعي في الإعدادات (**Settings**).

يغطي [التوثيق](https://oxideterm.app) بقية أجزاء التطبيق. لبناء OxideTerm بنفسك، راجع [البناء من المصدر](#build-from-source).

---

## الخصوصية والأمان

- تُخزَّن كلمات المرور والمفاتيح المحفوظة في مخزن المفاتيح (keychain) في نظامك (macOS Keychain أو Windows Credential Manager أو libsecret على Linux). وتبقى مفاتيح مزوّدي الذكاء الاصطناعي خارج سجلات التطبيق.
- تُمسح الأسرار المحفوظة في الذاكرة بالأصفار (zeroized) عند التخلص منها.
- يُوثَق بمفاتيح المضيفين عند أول استخدام (trust on first use) وتُطابَق مع &lrm;`~/.ssh/known_hosts`. ويُرفض المفتاح الذي تغيّر.
- يمر النص المرسل إلى مزوّد الذكاء الاصطناعي عبر حجب بيانات الاعتماد (credential redaction) أولًا.
- تسجيل الجلسات معطّل افتراضيًا. التسجيلات مشفّرة على جهازك، ومستبعدة من المزامنة السحابية، ولا تلتقط ما تكتبه.
- ميزة الإشعارات والتدقيق (Notifications & Audit) معطّلة افتراضيًا. عند تشغيلها تبقى بياناتها على جهازك مع تشفير التفاصيل الحساسة، ولا تغطي إلا ما يحدث داخل OxideTerm.
- حزم &lrm;`.oxide` مشفّرة باستخدام ChaCha20-Poly1305، بمفتاح مشتق عبر Argon2id (&lrm;256 MB من الذاكرة و 4 تكرارات).

---

<a id="faq"></a>

## الأسئلة الشائعة

- **هل يتطلب OxideTerm حسابًا أو قياسًا عن بُعد أو ذكاءً اصطناعيًا؟**
  لا. لا يوجد نظام حسابات ولا قياس عن بُعد. ميزة OxideSens AI معطّلة افتراضيًا. مرّر &lrm;`--offline` (أو فعّل وضع عدم الاتصال في الإعدادات) لتعطيل فحوص التحديثات وطلبات سجل الإصدارات وطلبات سوق الإضافات على الشبكات المعزولة.
- **كيف تُخزَّن كلمات المرور والمفاتيح الخاصة؟**
  تُحفظ بيانات الاعتماد في مخزن المفاتيح في نظامك (macOS Keychain أو Windows Credential Manager أو libsecret على Linux)، وتُمسح الأسرار المحفوظة في الذاكرة بالأصفار عند التخلص منها. تخزّن ملفات الإعدادات العادية بيانات وصفية غير حساسة ومراجع آمنة فقط.
- **هل يمكنني استيراد مضيفيّ الحاليين؟**
  نعم. استورد مباشرةً من &lrm;`~/.ssh/config` و SecureCRT و Xshell و Termius و MobaXterm و WindTerm و Electerm و FinalShell و XTerminal و PuTTY وحزم &lrm;`.oxide`، مع معاينة قبل الحفظ.
- **ماذا لو لم تُعرض النافذة أو بدت فارغة على وحدة GPU الخاصة بي؟**
  شغّل OxideTerm باستخدام `OXIDETERM_RENDER_PROFILE=compatibility`، وراجع [دليل استكشاف الأخطاء وإصلاحها](../user-guide/en/troubleshooting.md) للاطلاع على ملاحظات إعداد GPU و Wayland/X11 و IME.
- **أين توجد مراجع CLI وواجهة برمجة الإضافات (plugin API) و MCP؟**
  راجع [مرجع CLI](../user-guide/en/cli.md) و[دليل تطوير الإضافات وواجهة برمجتها](../user-guide/en/plugin-development.md) و[دليل الذكاء الاصطناعي و MCP](../user-guide/en/ai-and-mcp.md) و[دليل المستخدم الكامل](../user-guide/en/README.md).

---

<a id="build-from-source"></a>

## البناء من المصدر

تحتاج إلى Rust (يثبّت rustup سلسلة الأدوات (toolchain) المحددة في `rust-toolchain.toml`) وبيئة سطح مكتب قادرة على تشغيل GPUI.

```bash
# Run the app
cargo run

# Build the oxideterm CLI
./scripts/build/build-cli.sh

# Build the optional Linux remote agent
./scripts/build/build-agent.sh
```

مع Nix، استخدم `nix build .#oxideterm` أو `nix run .#oxideterm` أو `nix develop`. يُجهَّز ناتج بناء CLI في `crates/app/oxideterm-gpui-app/resources/cli-bin/<target-triple>/oxideterm`.

### كيف تترابط الأجزاء

تعمل الواجهة وجلسات الطرفية و SSH على سطح المكتب داخل عملية Rust واحدة؛ ويعمل الوكيل البعيد الاختياري والبرامج المساعدة الخاصة بالمنصة بشكل منفصل. تمر مخرجات PTY أو SSH عبر محاكي الطرفية إلى سطح الرسم (canvas) المشترك في GPUI. ويعيد مضيف المتصفح استخدام المحاكي وسطح الرسم وهيكل مساحة العمل مع طبقات نقل (transports) خاصة به.

يوزّع `NodeRouter` الاتصالات من `SshConnectionRegistry`، وهو مجمّع اتصالات (pool) قائم على DashMap، فتتشارك أجزاء الطرفية و SFTP وعمليات تمرير المنافذ والمحرر اتصال SSH واحدًا لكل خادم، ما لم تُضبط طرفية لتستخدم اتصالها الخاص. ينتقل كل اتصال عبر `connecting → active → idle → link_down → reconnecting`. عند فشل مضيف وسيط، تنتقل الخوادم التي خلفه إلى `link_down`. تشغّل كل قاعدة تمرير مستمعها الخاص (listener). بعد إعادة الاتصال، تُعاد حيازة جلسات SFTP على الاتصال الجديد، ولا تُنقل عملية بدأت على الاتصال القديم إلى الجديد بصمت أبدًا.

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

اقرأ بعد ذلك: [دليل التطوير](../development/README.md) و[خريطة وحدات Rust (crate map)](../development/crate-map.md) و[نظرة عامة على البنية](../user-guide/en/architecture.md).

---

## المساهمة

كل من الكود والتوثيق والترجمات والإضافات والاختبار وإعادة إنتاج الأخطاء موضع ترحيب. للتغييرات الأكبر، افتح مشكلة (issue) أولًا. يشرح [CONTRIBUTING.md](../CONTRIBUTING.md) كيفية إعداد طلب سحب (pull request).

يسهل إصلاح تقارير الأخطاء أكثر مع حزمة تشخيص تُحجب منها البيانات الحساسة:

```bash
oxideterm report --bundle ./oxideterm-report.zip
```

شغّل `cargo run -p oxideterm-cli -- report --bundle ./oxideterm-report.zip` بدلًا من ذلك إذا كنت تعمل من نسخة المصدر (source checkout).

### المساهمون

شكرًا لكل من يساهم في جعل OxideTerm أفضل.

<p align="center">
  <a href="https://github.com/AnalyseDeCircuit/oxideterm/graphs/contributors">
    <img src="https://contrib.rocks/image?repo=AnalyseDeCircuit/oxideterm" alt="مساهمو OxideTerm">
  </a>
</p>

---

## شكر وتقدير

بُني OxideTerm على هذه المشاريع مفتوحة المصدر:

- بروتوكول SSH والتشفير: [russh](https://github.com/warp-tech/russh) و [aws-lc-rs](https://github.com/aws/aws-lc-rs)
- إطار واجهة مستخدم مسرَّع بوحدة GPU من محرر Zed: [GPUI](https://gpui.rs/)
- مصدر الشاشة و PTY الأصلي والاختبارات المرجعية المكيَّفة لصالح [محرك طرفية OxideTerm](../../crates/terminal/oxideterm-terminal-engine/UPSTREAM.md): [Alacritty](https://github.com/alacritty/alacritty)
- الصدفات المحلية، باستخدام ConPTY على Windows: [portable-pty](https://github.com/wez/wezterm/tree/main/pty)
- بيئة التشغيل غير المتزامنة: [Tokio](https://tokio.rs)
- تشغيل إضافات WASM: [Wasmtime](https://wasmtime.dev/)
- تلوين الصياغة في المحرر: [tree-sitter](https://tree-sitter.github.io/)

---

## روابط

- [LINUX DO](https://linux.do/)

---

## الترخيص

ترخيص OxideTerm هو [GPL-3.0-only](../../LICENSE)، دون أي قيود إضافية. إشعارات الاعتماديات في [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md) و [NOTICE](../../NOTICE).

استخدم OxideTerm فقط على الأنظمة التي تملكها أو المصرّح لك بالوصول إليها. يتضمن [LEGAL.md](../../LEGAL.md) الإشعار القانوني الكامل.

## تاريخ النجوم (Star History)

<a href="https://www.star-history.com/?repos=AnalyseDeCircuit%2Foxideterm&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
   <img alt="مخطط تاريخ النجوم" src="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
 </picture>
</a>
