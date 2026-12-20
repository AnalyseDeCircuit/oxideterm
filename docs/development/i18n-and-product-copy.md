# Internationalization and Product Copy

[简体中文](zh-Hans/i18n-and-product-copy.md)

Add user-visible strings to the [locale catalogs](../../crates/foundation/oxideterm-i18n/locales/) and use the owning view's `I18n`. The native app ships 11 locales: `de`, `en`, `es-ES`, `fr-FR`, `it`, `ja`, `ko`, `pt-BR`, `vi`, `zh-CN`, and `zh-TW`. English fallback keeps a build usable; it does not replace a translation.

## Add Copy Where the Action Is Owned

1. Pick a stable semantic key in the existing feature namespace. Reuse a key only when its action, scope, and grammatical context match. A destructive action needs its own wording when it affects a different resource.
2. Add the same nested key to the corresponding JSON file in all 11 locales. For example, a tree action belongs with the neighboring keys in [`ide.json`](../../crates/foundation/oxideterm-i18n/locales/en/ide.json), and desktop settings labels may belong in [`settings_view.json`](../../crates/foundation/oxideterm-i18n/locales/en/settings_view.json). The loader flattens nested objects to dotted keys across all files in a locale. Do not duplicate a flattened key in another JSON part.
3. Localize labels, actions, empty and error states, status, accessibility names, and notifications at the presentation boundary. Keep domain errors, protocol fields, command names and opaque identifiers separate from display strings. Interpolate only values safe for this user-facing surface; use [the redaction rules](secrets-and-sensitive-data.md) before exposing any error details.
4. Use the same named placeholders in every translation; reorder them as the language requires. Match the helper already in use. [Workspace `i18n_with`](../../crates/app/oxideterm-gpui-app/src/workspace/root/helpers.rs) replaces double-braced placeholders such as `{{count}}`; [`I18n::t_with`](../../crates/foundation/oxideterm-i18n/src/lib.rs) replaces single-braced placeholders such as `{n}`. The two forms are not interchangeable. Pass values by name rather than assembling grammatically rigid fragments.

Prefer a label that names the action and its target, such as “Reconnect node,” and use the existing term for each object: a *saved connection* is persisted configuration, a *node* is a live SSH identity, and a *terminal pane* consumes a session. Keep surrounding text for choices or consequences the layout and control cannot convey. Preserve program names, key identifiers, and protocol spelling when developers or users must recognize or enter them verbatim.

## Run the Audit After Key Changes

After finishing a change to locale keys or translation calls, run this once from the repository root:

```sh
python3 scripts/quality/audit_i18n.py
```

[The audit](../../scripts/quality/audit_i18n.py) compares JSON catalog files and flattened key sets across locale directories, detects duplicate flattened keys across parts, checks double-braced placeholder parity, and scans Rust for recognizable literal `t` and `i18n_with` calls. Review single-braced arguments and computed keys against their callers; the scanner does not cover them. Use `--show-english-copies` for the copied-English list or `--show-all` for untruncated findings. Protocol names and product names can legitimately match English; copied sentences need a translation. A docs-only edit to this guide does not require running the audit.

## Diagnose a Missing or Broken String

- **Raw dotted key:** check the spelling and nested JSON structure first. [`I18n::t`](../../crates/foundation/oxideterm-i18n/src/lib.rs) tries the active locale, then English, then displays the key itself. Locale parts are compiled with `include_str!`; if a new JSON part was introduced, confirm that it is registered in the loader rather than merely present on disk.
- **English inside the selected language:** compare that locale's key with English. The fallback and an identical translation render alike. Change the language while the affected surface is open and check that the mounted view receives the updated locale.
- **Visible braces or malformed grammar:** confirm that the call uses the right helper and passes every named value. Check the actual sentence and not just key parity.
- **Clipped text:** inspect the affected field, action row or modal footer in English and Chinese and in a language with a longer translation when it can change the layout. Verify narrow panes, CJK font fallback, and keyboard focus around controls. Fix the layout before shortening accurate action language.
