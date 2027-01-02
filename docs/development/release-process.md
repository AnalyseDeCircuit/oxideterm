# Release Process

[简体中文](zh-Hans/release-process.md)

Publish the native application through [Native Package](../../.github/workflows/native-package.yml). Release plugin packages and catalog metadata—including language grammar plugins, file previewers, remote-desktop helpers, and `db.*` database workbench drivers—through the separate [`oxideterm-plugins` repository](https://github.com/AnalyseDeCircuit/oxideterm-plugins). A new plugin version does not require a desktop tag; ship a host update as well only when the plugin depends on a new host API or runtime capability (for example, the legacy `SQLite Preview` plugin is capped to `<2.7.0` because local and SFTP SQLite previews moved into the built-in read-only workbench in v2.7.0). The application consumes registry entries and resolves compatibility at discovery/install time; see [plugin architecture](gpui-product-ui.md) and [remote desktop](remote-desktop.md) for the host/helper split.

## Choose The Channel

| Application channel | Version and tag | Base notes | Version history |
| --- | --- | --- | --- |
| Stable | `X.Y.Z` → `vX.Y.Z` | [`stable.md`](../../.github/release-notes/stable.md) | [`stable-changelog.md`](../../.github/release-notes/stable-changelog.md) · [`stable-changelog.zh.md`](../../.github/release-notes/stable-changelog.zh.md) |
| Beta | `X.Y.Z-beta.N` → `vX.Y.Z-beta.N` | [`beta.md`](../../.github/release-notes/beta.md) | [`beta-changelog.md`](../../.github/release-notes/beta-changelog.md) |
| GPUI preview | `X.Y.Z-gpui-preview.N` → `gpui-vX.Y.Z-gpui-preview.N` | [`gpui-preview.md`](../../.github/release-notes/gpui-preview.md) | [`gpui-preview-changelog.md`](../../.github/release-notes/gpui-preview-changelog.md) |

Stable and beta use the standard installation identity. Beta is a GitHub prerelease, so it does not replace the Latest release. GPUI preview keeps a separate package identity and is a historical preview line, not the ordinary native beta. Its template records the final preview and the 1.x-to-stable upgrade path.

## Prepare The Tagged Source And Notes

1. Confirm the channel, version and publishing repository. Inspect the intended release diff and fetch tags before choosing the version. Use an up-to-date `main` and stop if the release cannot be separated from unrelated work, the branch diverged or the target tag already exists.
2. Establish the release range with the [release context helper](../../.agents/skills/oxideterm-release/scripts/release_context.py) rather than reading commit subjects alone. From the root, with `channel` and `version` set:

   ```sh
   python3 .agents/skills/oxideterm-release/scripts/release_context.py \
     --repo . --channel "$channel" --version "$version"
   ```

   Use the previous reachable tag in the same channel. The first release on a channel can use the newest preceding release tag as its baseline. Inspect what actually shipped across the range, including PR provenance; a regression introduced and fixed entirely within the release range does not need a standalone fix bullet.
3. Add one `## <version>` section to the matching changelog under [`.github/release-notes/`](../../.github/release-notes/). For stable releases, add the English section to `stable-changelog.md` and the Chinese section to `stable-changelog.zh.md` (without nested `### 中文`/`### English` headings); for beta and preview channels, keep complete `### 中文` and `### English` blocks in that order. Keep outcomes, limitations, upgrade requirements and PR references aligned across both languages. Keep contributor credit with the actual originating PRs; use the [release skill](../../.agents/skills/oxideterm-release/SKILL.md) for the attribution and fork-release rules.
4. Validate and apply the version through [`bump_version.py`](../../scripts/release/bump_version.py). The dry run does not write files or invoke Cargo. The ordinary run updates the workspace version and refreshes `Cargo.lock` offline. README release badges do not need edits.

   ```sh
   python3 scripts/release/bump_version.py "$version" --dry-run
   python3 scripts/release/bump_version.py "$version"
   git diff --check
   ```

5. Render the exact body with [`compose_release_notes.py`](../../.github/scripts/compose_release_notes.py), the same composer the workflow runs against the tagged checkout. With `tag` set to the published form from the table:

   ```sh
   output="$(mktemp "${TMPDIR:-/tmp}/oxideterm-release-notes.XXXXXX")"
   python3 .github/scripts/compose_release_notes.py \
     --version "$version" --tag "$tag" \
     --base ".github/release-notes/$channel.md" \
     --changelog ".github/release-notes/$channel-changelog.md" \
     $([ "$channel" = "stable" ] && printf '%s' "--changelog-zh .github/release-notes/stable-changelog.zh.md") \
     --output "$output"
   ```

   Inspect the output: correct version entry, bilingual jump links and aligned text. Stable omits the duplicate version heading and places the generated tag-specific download table after both language blocks. Preview retains its required warning. For a fork, verify generated downloads, update endpoints and product attribution belong to the intended publisher before tagging.

## Publish From Main Or Run A Packaging Trial

Publishing requires the maintainer's confirmation that they ran the GUI build and approve its release. Push the verified release commit first, then its annotated tag. The tag alone does not publish. Dispatch from `main` with the existing tag; the workflow checks that its commit is on `main` and that the normalized tag version equals the workspace version at that commit. The matrix builds macOS, Linux and Windows for x64 and ARM64 from that source.

Explicitly choose the macOS mode for each dispatch: `notarize_macos=true` for signing and Apple notarization (recommended for a public release), or `false` for sign-only. Choose the value before using this command:

```sh
gh workflow run native-package.yml \
  --repo AnalyseDeCircuit/oxideterm --ref main \
  -f release_tag="$tag" -f upload_release=true \
  -f notarize_macos="$NOTARIZE_MACOS"
```

For an artifacts-only run, select the source ref, omit `release_tag` and use `upload_release=false` with the chosen notarization mode. An optional `version` input still must match that checkout's workspace version; it does not substitute a new compiled version. Use [`package_native.py`](../../scripts/release/package_native.py) and [`verify_native_package.py`](../../scripts/release/verify_native_package.py) to diagnose a platform asset failure. On macOS check both Mach-O and bundle minimum versions; the packager uses a 13.0 deployment target for both architectures.

## Verify The User's Download And Updater

Check the GitHub release's channel, tag, notes, six platform/architecture groups, checksums and the signed platform entries in `latest.json`. Native Package verifies assets and checksum coverage after upload; the signature helper files are removed after manifest generation. Stable must have the Tauri-compatible macOS `.app.tar.gz` assets and corresponding updater keys for supported 1.x upgrades. [Promote Native Stable](../../.github/workflows/promote-native-stable.yml) can validate and mark an already published final tag as Latest; it cannot build or publish a missing package.

When a GitHub release is published (or via manual `workflow_dispatch`), [Sync AtomGit Release](../../.github/workflows/sync-atomgit.yml) runs [`.github/scripts/sync_atomgit_release.py`](../../.github/scripts/sync_atomgit_release.py) to push the target tag to AtomGit (falling back to AtomGit's scheduled tag import if the mirror is read-only), upload all release installers, checksums, and `latest.json`, update AtomGit's `updater-beta/latest.json` alias when applicable, and retry once on a fresh runner if a transient upload error occurs. To prevent re-publishing a revoked build, the mirror script refuses to sync any release marked `[WITHDRAWN]`.

The [current updater client](../../crates/app/oxideterm-update/src/channel.rs) supports dual-source GitHub and AtomGit manifests (`UpdateSource::Auto`, `Github`, or `Atomgit` in [`download.rs`](../../crates/app/oxideterm-update/src/download.rs)). On GitHub it reads stable from Latest and beta from `updater-beta/latest.json`; on AtomGit it resolves the stable manifest URL from AtomGit's `/releases/latest` API (`atomgit_manifest_url_from_latest_release`) and beta from AtomGit's `updater-beta/latest.json`. A stable build can also be the newest Beta update. Legacy GPUI previews use the separate `updater-gpui-preview` alias.

## Emergency stable withdrawal

With GitHub CLI authenticated, run `just withdraw-release v2.6.1 v2.6.0 "Startup failure"` to preview in Actions. After reviewing the summary, append `--apply` to the same command to execute.

1. Pause publication, promotion, asset repair and AtomGit sync. Confirm that both hosts have the known-good release and the mirror's `ATOMGIT_TOKEN` is configured.
2. Run [Emergency Withdraw Release](../../.github/workflows/emergency-withdraw-release.yml) (backed by [`.github/scripts/withdraw_release.py`](../../.github/scripts/withdraw_release.py)) from `main`. Supply the affected `withdraw_tag`, an older `restore_tag` (for example, `v2.6.1` → `v2.6.0`) and a public single-line `reason`. The default `dry_run` only previews the operation.
3. Review the summary and repeat with `dry_run` unchecked to apply. Each run checks that no conflicting release/sync workflow (`native-package.yml`, `sync-atomgit.yml`, etc.) is in flight, verifies the current stable platform roster, validates GitHub package SHA-256 checksums and updater Minisign signatures against the client public key, and confirms AtomGit's attachment inventory, checksum file, and manifest match GitHub verbatim. No signing secret is required.
4. Confirm public updater verification for both hosts in the summary. Affected releases are marked `[WITHDRAWN]` and prerelease; notes, packages, tags and commits remain. Both Latest endpoints return to the recovery build, only Beta aliases serving the withdrawn build switch to the recovery manifest, and anti-replay guards in [`sync_atomgit_release.py`](../../.github/scripts/sync_atomgit_release.py) block manual replays from restoring a withdrawn tag onto AtomGit or `updater-beta`.

The two hosts cannot switch atomically. On failure inspect both Latest and Beta feeds, resolve the error and rerun with the same tags; successful steps are not rolled back. Investigate any third Latest before proceeding. Do not republish or mirror the bad tag. Direct downloads remain possible and installed clients will not downgrade. Publish recovery guidance separately; prefer a corrective release if data was migrated.

## Recover Without Moving Published Tags

| Observed failure | Recovery |
| --- | --- |
| Dispatch was canceled before a release was created and the tag points at the correct commit | Dispatch Native Package again with that tag and the chosen macOS mode. |
| A matrix target never produced an artifact | Retry the failed matrix build or dispatch again for the same source. Asset repair cannot build it. If a source fix is needed, an old-tag replay will still build the old code. |
| The release exists and the correct package files were already built | [Repair Release Assets](../../.github/workflows/repair-release-assets.yml) takes a `v…` tag and the original Native Package `run_id`. Confirm the run and artifacts belong to the release, then repair the uploads and verify checksums, asset coverage and updater delivery again. This workflow re-signs and overwrites recovered files; it does not compose notes or regenerate updater manifests. |
| A tag exists on the wrong commit | Inspect the annotated tag object and peeled commit. If anything was published or may have reached the updater, keep the tag immutable and release the next patch. Use the [explicit same-version recovery procedure](../../.agents/skills/oxideterm-release/SKILL.md) only for an authorized unpublished repair; never delete the remote tag to make room. |
