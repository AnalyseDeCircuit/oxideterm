# 国际化与产品文案

[English](../i18n-and-product-copy.md)

把用户可见的字符串加入[语言资源目录](../../../crates/foundation/oxideterm-i18n/locales/)，并通过所属视图的 `I18n` 读取。原生应用随附 16 个语言包：`de`、`en`、`es-ES`、`fr-FR`、`id`、`it`、`ja`、`ko`、`pl`、`pt-BR`、`ru`、`tr`、`uk`、`vi`、`zh-CN` 和 `zh-TW`。缺译时回退到英语可以让应用继续使用，但不能代替翻译。

## 在所属功能中添加文案

1. 在功能现有的命名空间中选择含义稳定的键。只有操作、作用范围和语法位置都相同时，才复用同一个键。破坏性操作涉及不同资源时，应使用各自的文案。
2. 在全部 16 个语言包对应的 JSON 文件中加入同一层级的键。例如，文件树操作应放在 [`ide.json`](../../../crates/foundation/oxideterm-i18n/locales/en/ide.json) 中相邻的键旁，桌面设置标签可以放在 [`settings_view.json`](../../../crates/foundation/oxideterm-i18n/locales/en/settings_view.json) 中。加载器把同一语言包中各文件的嵌套对象展开为点分隔键。不要在另一个 JSON 分文件中重复定义展开后的键。
3. 在展示层本地化标签、操作、空状态和错误状态、状态提示、无障碍名称及通知。领域错误、协议字段、命令名和不透明标识符应与显示字符串分开。只插入适合在当前界面展示的值；显示错误详情前，应用[脱敏规则](secrets-and-sensitive-data.md)。
4. 所有译文使用相同的命名占位符，顺序按各语言需要调整。沿用现有的辅助函数：[工作区的 `i18n_with`](../../../crates/app/oxideterm-gpui-app/src/workspace/root/helpers.rs) 替换 `{{count}}` 这类双大括号占位符；[`I18n::t_with`](../../../crates/foundation/oxideterm-i18n/src/lib.rs) 同时支持单大括号（`{n}`）和双大括号（`{{count}}`）占位符，并在缺少参数时保留原占位符可见。按名称传值，不要拼接语序固定的片段。

标签宜直接写明动作及其对象，例如“重新连接节点”。同一个对象沿用已有叫法：*已保存的连接*是持久化配置，*节点*标识一个实时 SSH 连接，*终端窗格*是会话的消费者。只有布局和控件无法表达某个选择或后果时，才需要额外文案。开发者或用户必须按原样识别或输入的程序名、键标识符和协议拼写，应原样保留。

## CLDR 基数复数

[`oxideterm-i18n`](../../../crates/foundation/oxideterm-i18n/src/lib.rs) 内置零依赖的 CLDR 基数复数引擎（`PluralCategory`、`Locale::plural_category`、`cldr_polish_cardinal` 和 `cldr_east_slavic_cardinal`），v2.7.0 已完成 151 组复数词条的迁移。

- 使用 CLDR 后缀（`_zero`、`_one`、`_two`、`_few`、`_many`、`_other`）在同一个基础键下存放复数变体。
- 使用 `I18n::t_plural` / `I18n::t_plural_ref` 按当前语言解析复数类别（`{base}_{category}` → `{base}_other` → `{base}`，回退到英语时使用英语自身的 CLDR 复数规则），借用读取不产生额外分配。
- 需要替换 `{{count}}`（或 `{count}`）及可选命名参数时，使用 `I18n::t_count` / `I18n::t_count_with`。
- 覆盖每种语言所需的 CLDR 复数类别：`id`、`ja`、`ko`、`zh-CN`、`zh-TW` 需提供 `other`；`de`、`en`、`tr`、`vi` 需提供 `one`/`other`；罗曼语族（`es-ES`、`fr-FR`、`it`、`pt-BR`）需提供 `one`/`many`/`other`；斯拉夫语族（`pl`、`ru`、`uk`）需提供 `one`/`few`/`many`。

## 键变更后运行审计

改完语言键或翻译调用后，在仓库根目录运行一次：

```sh
python3 scripts/quality/audit_i18n.py
```

[审计脚本](../../../scripts/quality/audit_i18n.py)比较全部 16 个语言目录的 JSON 资源文件和展开后的键集合，查找跨分文件重复的展开键，校验各语言必需的 CLDR 复数类别，核对占位符一致性，并在 Rust 源码中扫描可识别的 `t`、`t_ref`、`t_with`、`t_plural`、`t_plural_ref`、`t_count`、`t_count_with` 和 `i18n_with` 字面量调用。扫描器不覆盖动态拼接的键，需要结合调用方核对。用 `--show-english-copies` 查看与英语原文相同的条目，用 `--fail-on-english-copy` 将照搬英文的条目视为错误，用 `--show-all` 查看完整结果。协议名和产品名可以与英文相同，整句照搬则需要翻译。仅修改本指南不需要运行审计。

## 排查缺失或显示错误的字符串

- **界面直接显示点分隔键：**先检查拼写和 JSON 嵌套结构。[`I18n::t`](../../../crates/foundation/oxideterm-i18n/src/lib.rs)先查当前语言，再查英语，最后才显示键本身。[`build.rs`](../../../crates/foundation/oxideterm-i18n/build.rs) 会在构建期将 `PARTS` 中列出的 JSON 文件展平并使用 zlib 压缩为 `keys.bin.zlib` 和 `<locale>.bin.zlib`（通过 `include_bytes!` 嵌入并在首次使用对应语言时惰性解码）；新增 JSON 分文件时，确认已将其注册到 `PARTS` 中，仅把文件放到磁盘上还不够。
- **选中其他语言，局部仍显示英语：**将该语言的键与英语条目对照。回退到英语和译文恰好与英语相同，显示效果一样。保持受影响的界面打开并切换语言，确认已挂载的视图收到了语言更新。
- **显示大括号或语句不通顺：**确认调用了正确的辅助函数，并为每个命名占位符传了值。除了核对键，还要查看实际显示的整句话。
- **文字被裁切：**用中英文检查受影响的字段、操作行或模态对话框页脚；翻译长度可能影响布局时，再选一种译文较长的语言。验证窄窗格、CJK 字体回退和控件周围的键盘焦点。先修布局，再考虑缩短准确的操作文案。
