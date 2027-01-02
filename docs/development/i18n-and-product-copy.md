# Internationalization and Product Copy

[简体中文](zh-Hans/i18n-and-product-copy.md)

Add user-visible strings to the [locale catalogs](../../crates/foundation/oxideterm-i18n/locales/) and use the owning view's `I18n`. The native app ships 16 locales: `de`, `en`, `es-ES`, `fr-FR`, `id`, `it`, `ja`, `ko`, `pl`, `pt-BR`, `ru`, `tr`, `uk`, `vi`, `zh-CN`, and `zh-TW`. English fallback keeps a build usable; it does not replace a translation.

## Add Copy Where the Action Is Owned

1. Pick a stable semantic key in the existing feature namespace. Reuse a key only when its action, scope, and grammatical context match. A destructive action needs its own wording when it affects a different resource.
2. Add the same nested key to the corresponding JSON file in all 16 locales. For example, a tree action belongs with the neighboring keys in [`ide.json`](../../crates/foundation/oxideterm-i18n/locales/en/ide.json), and desktop settings labels may belong in [`settings_view.json`](../../crates/foundation/oxideterm-i18n/locales/en/settings_view.json). The loader flattens nested objects to dotted keys across all files in a locale. Do not duplicate a flattened key in another JSON part.
3. Localize labels, actions, empty and error states, status, accessibility names, and notifications at the presentation boundary. Keep domain errors, protocol fields, command names and opaque identifiers separate from display strings. Interpolate only values safe for this user-facing surface; use [the redaction rules](secrets-and-sensitive-data.md) before exposing any error details.
4. Use the same named placeholders in every translation; reorder them as the language requires. Match the helper already in use. [Workspace `i18n_with`](../../crates/app/oxideterm-gpui-app/src/workspace/root/helpers.rs) replaces double-braced placeholders such as `{{count}}`; [`I18n::t_with`](../../crates/foundation/oxideterm-i18n/src/lib.rs) substitutes both single-braced (`{n}`) and double-braced (`{{count}}`) placeholders while leaving missing arguments visible. Pass values by name rather than assembling grammatically rigid fragments.

Prefer a label that names the action and its target, such as “Reconnect node,” and use the existing term for each object: a *saved connection* is persisted configuration, a *node* is a live SSH identity, and a *terminal pane* consumes a session. Keep surrounding text for choices or consequences the layout and control cannot convey. Preserve program names, key identifiers, and protocol spelling when developers or users must recognize or enter them verbatim.

## CLDR Cardinal Plurals

[`oxideterm-i18n`](../../crates/foundation/oxideterm-i18n/src/lib.rs) includes a zero-dependency CLDR cardinal plural engine (`PluralCategory`, `Locale::plural_category`, `cldr_polish_cardinal`, and `cldr_east_slavic_cardinal`), with 151 plural families migrated in v2.7.0.

- Store plural variants on a shared base key using CLDR suffixes (`_zero`, `_one`, `_two`, `_few`, `_many`, `_other`).
- Use `I18n::t_plural` / `I18n::t_plural_ref` to resolve the active locale's category (`{base}_{category}` → `{base}_other` → `{base}`, falling back to English using English's own CLDR plural rule) without extra allocations on borrowed reads.
- Use `I18n::t_count` / `I18n::t_count_with` when substituting `{{count}}` (or `{count}`) alongside optional named arguments.
- Cover each locale's required CLDR categories: `other` for `id`, `ja`, `ko`, `zh-CN`, and `zh-TW`; `one`/`other` for `de`, `en`, `tr`, and `vi`; `one`/`many`/`other` for Romance locales (`es-ES`, `fr-FR`, `it`, `pt-BR`); and `one`/`few`/`many` for Slavic locales (`pl`, `ru`, `uk`).

## Run the Audit After Key Changes

After finishing a change to locale keys or translation calls, run this once from the repository root:

```sh
python3 scripts/quality/audit_i18n.py
```

[The audit](../../scripts/quality/audit_i18n.py) compares JSON catalog files and flattened key sets across all 16 locale directories, detects duplicate flattened keys across parts, verifies required CLDR plural categories per locale, checks placeholder parity, and scans Rust for recognizable literal `t`, `t_ref`, `t_with`, `t_plural`, `t_plural_ref`, `t_count`, `t_count_with`, and `i18n_with` calls. Review computed keys against their callers; the scanner does not cover dynamic key construction. Use `--show-english-copies` for the copied-English list, `--fail-on-english-copy` to treat copied values as errors, or `--show-all` for untruncated findings. Protocol names and product names can legitimately match English; copied sentences need a translation. A docs-only edit to this guide does not require running the audit.

## Diagnose a Missing or Broken String

- **Raw dotted key:** check the spelling and nested JSON structure first. [`I18n::t`](../../crates/foundation/oxideterm-i18n/src/lib.rs) tries the active locale, then English, then displays the key itself. [`build.rs`](../../crates/foundation/oxideterm-i18n/build.rs) flattens and zlib-compresses the JSON files listed in `PARTS` at build time into `keys.bin.zlib` and `<locale>.bin.zlib` (embedded via `include_bytes!` and decoded lazily per locale on first use); if a new JSON part was introduced, confirm that it is registered in `PARTS` rather than merely present on disk.
- **English inside the selected language:** compare that locale's key with English. The fallback and an identical translation render alike. Change the language while the affected surface is open and check that the mounted view receives the updated locale.
- **Visible braces or malformed grammar:** confirm that the call uses the right helper and passes every named value. Check the actual sentence and not just key parity.
- **Clipped text:** inspect the affected field, action row or modal footer in English and Chinese and in a language with a longer translation when it can change the layout. Verify narrow panes, CJK font fallback, and keyboard focus around controls. Fix the layout before shortening accurate action language.
