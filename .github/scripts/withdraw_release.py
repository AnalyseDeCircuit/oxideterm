#!/usr/bin/env python3
# Copyright (C) 2026 AnalyseDeCircuit
# SPDX-License-Identifier: GPL-3.0-only
"""Withdraw a stable release without moving tags, rebuilding or re-signing."""

from __future__ import annotations

import base64
import hashlib
import json
import os
import re
import subprocess
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import sync_atomgit_release as mirror

REPO = "AnalyseDeCircuit/oxideterm"
ATOM_API = f"https://api.atomgit.com/api/v5/repos/{REPO}"
GITHUB = f"https://github.com/{REPO}/releases"
ATOM = f"https://atomgit.com/{REPO}/releases"
BETA = mirror.BETA_UPDATER_TAG
KEY_SOURCE = Path(__file__).resolve().parents[2] / "crates/app/oxideterm-update/src/integrity.rs"
MARK = mirror.WITHDRAWN_PREFIX


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def report(message):
    print(message, flush=True)
    if path := os.getenv("GITHUB_STEP_SUMMARY"):
        with open(path, "a", encoding="utf-8") as summary:
            print(f"- {message}", file=summary)


def stable_version(tag):
    require(re.fullmatch(r"v(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", tag),
            "Both tags must be stable vX.Y.Z versions.")
    return tuple(map(int, tag[1:].split(".")))


def github(path, patch=None):
    args = ["gh", "api", f"repos/{REPO}/{path}"]
    if patch is not None:
        args.extend(["-X", "PATCH", "--input", "-"])
    raw = subprocess.check_output(args, input=json.dumps(patch).encode() if patch is not None else None)
    return json.loads(raw)


def public(url, destination=None):
    # Fetch the same unauthenticated assets as the client. Never forward API tokens to CDNs.
    args = ["curl", "-fsSL", "--proto", "=https", "--connect-timeout", "15",
            "--max-time", "300", "--retry", "2"]
    if destination is not None:
        args.extend(["-o", str(destination)])
    else:
        args.extend(["--max-filesize", "4194304"])
    result = subprocess.run([*args, url], capture_output=True)
    require(result.returncode == 0, f"Public download failed: {url} (curl {result.returncode})")
    return result.stdout


def manifest_packages(tag, manifest):
    """Bind updater aliases to the actual stable assets, including the Tauri 1.x keys."""
    version = tag[1:]
    require(manifest.get("version") == version, f"{tag}: wrong manifest version")
    platforms = manifest["platforms"]
    core = {}
    for arch, cpu in (("aarch64", "arm64"), ("x86_64", "x64")):
        core.update({
            f"darwin-{arch}": f"macos_{cpu}.app.tar.gz",
            f"darwin-{arch}-app": f"macos_{cpu}.app.tar.gz",
            f"macos-{arch}": f"macos_{cpu}.app.tar.gz",
            f"{arch}-apple-darwin": f"macos_{cpu}.app.tar.gz",
            f"darwin-{arch}-portable": f"macos_{cpu}_portable.tar.gz",
            f"macos-{arch}-portable": f"macos_{cpu}_portable.tar.gz",
            f"{arch}-apple-darwin-portable": f"macos_{cpu}_portable.tar.gz",
            f"linux-{arch}-appimage": f"linux_{cpu}.AppImage",
            f"linux-{arch}": f"linux_{cpu}.AppImage",
            f"{arch}-unknown-linux-gnu": f"linux_{cpu}.AppImage",
            f"linux-{arch}-deb": f"linux_{cpu}.deb",
            f"linux-{arch}-rpm": f"linux_{cpu}.rpm",
            f"linux-{arch}-portable": f"linux_{cpu}_portable.tar.gz",
            f"windows-{arch}": f"windows_{cpu}-setup.exe",
            f"windows-{arch}-nsis": f"windows_{cpu}-setup.exe",
            f"{arch}-pc-windows-msvc": f"windows_{cpu}-setup.exe",
            f"{arch}-pc-windows-msvc-nsis": f"windows_{cpu}-setup.exe",
            f"windows-{arch}-portable": f"windows_{cpu}_portable.zip",
        })
    optional = {}
    for arch, cpu in (("loongarch64", "loong64"), ("riscv64", "riscv64")):
        for ext in ("deb", "rpm"):
            optional[f"linux-{arch}-{ext}"] = f"linux_{cpu}.{ext}"
        optional[f"linux-{arch}-portable"] = f"linux_{cpu}_portable.tar.gz"
    for arch, triple in (("loongarch64", "loongarch64"), ("riscv64", "riscv64gc")):
        for kind in ("deb", "rpm", "portable"):
            optional[f"{triple}-unknown-linux-gnu-{kind}"] = optional[f"linux-{arch}-{kind}"]

    allowed = {**core, **optional}
    prefix = f"{GITHUB}/download/{tag}/OxideTerm_{version}_"
    require(core.keys() <= platforms.keys() <= allowed.keys(),
            f"{tag}: unsupported or incomplete platform roster")
    packages = {}
    for key in platforms:
        suffix = allowed[key]
        require(platforms.get(key, {}).get("url") == prefix + suffix,
                f"{tag}: missing or incorrect updater target {key}")
        name = f"OxideTerm_{version}_{suffix}"
        sig = base64.b64decode(platforms[key]["signature"], validate=True)
        lines = sig.decode().splitlines()
        require(len(lines) == 4 and lines[2] == f"trusted comment: OxideTerm {version} {name}",
                f"{name}: signature does not identify this version and file")
        require(packages.setdefault(name, sig) == sig, f"{name}: conflicting signatures")
    return packages


def verify_recovery(tag, gh, atom):
    path = f"/download/{tag}/"
    raw = public(GITHUB + path + "latest.json")
    manifest = json.loads(raw)
    packages = manifest_packages(tag, manifest)
    sums = public(GITHUB + path + "sha256sums.txt")
    require(json.loads(public(ATOM + path + "latest.json")) == manifest
            and public(ATOM + path + "sha256sums.txt") == sums,
            f"{tag}: AtomGit and GitHub recovery metadata differ")

    checksums = {}
    for line in sums.decode().splitlines():
        match = re.fullmatch(r"([0-9a-f]{64})  (OxideTerm_[\w.-]+)", line, re.ASCII)
        require(match and match[2] not in checksums, f"{tag}: malformed or duplicate checksum")
        checksums[match[2]] = match[1]
    assets = {a["name"]: a for a in gh["assets"]}
    companion = {
        f"OxideTerm_{tag[1:]}_macos_{cpu}.{ext}"
        for cpu in ("arm64", "x64") for ext in ("app.zip", "dmg")
    }
    require(set(packages) <= checksums.keys() <= (set(packages) | companion),
            f"{tag}: unexpected or incomplete package checksums")
    files = set(checksums) | set(mirror.METADATA)
    require(files <= mirror.attachment_names(atom), f"{tag}: incomplete AtomGit mirror")
    for name in files:
        asset = assets.get(name)
        require(asset and asset["state"] == "uploaded" and asset["size"] > 0,
                f"{tag}: missing or incomplete GitHub asset {name}")
        mirrored = mirror.find_attachment(atom, name)
        if isinstance(mirrored.get("size"), int) and mirrored["size"] > 0:
            require(mirrored["size"] == asset["size"], f"{name}: AtomGit size mismatch")
        if name in checksums and asset.get("digest"):
            require(asset["digest"] == "sha256:" + checksums[name], f"{name}: GitHub digest mismatch")

    # Verify each distinct artifact once, not once per platform alias. Only the public key is used.
    encoded = re.search(r'OXIDETERM_UPDATER_PUBKEY: &str = "([^"]+)"', KEY_SOURCE.read_text())
    require(encoded, "Cannot locate the updater public key")
    with tempfile.TemporaryDirectory() as directory:
        key = Path(directory) / "updater.pub"
        key.write_bytes(base64.b64decode(encoded[1], validate=True))

        def verify(name):
            with tempfile.TemporaryDirectory(dir=directory) as work:
                file = Path(work) / name
                public(GITHUB + path + name, file)
                with file.open("rb") as data:
                    digest = hashlib.file_digest(data, "sha256").hexdigest()
                require(digest == checksums[name], f"{name}: SHA-256 mismatch")
                if name in packages:
                    signature = Path(work) / "package.minisig"
                    signature.write_bytes(packages[name] + b"\n")
                    result = subprocess.run(["minisign", "-Vm", file, "-p", key, "-x", signature],
                                            capture_output=True)
                    require(result.returncode == 0, f"{name}: Minisign verification failed")

        with ThreadPoolExecutor(max_workers=4) as pool:
            list(pool.map(verify, checksums))
    report(f"{tag}: GitHub packages checked against SHA-256, {len(packages)} updater signatures "
           "verified; AtomGit attachment inventory, manifest and checksums matched.")
    return raw


def release_snapshot(release):
    # Reading the packages changes download counters, not the identity of the release.
    if not release:
        return None
    fields = ("id", "name", "tag_name", "body", "draft", "prerelease", "release_status")
    metadata = {key: release.get(key) for key in fields}
    metadata["assets"] = {
        asset["name"]: (asset.get("id"), asset.get("size"), asset.get("digest"))
        for key in ("assets", "attach_files") for asset in release.get(key) or []
    }
    return metadata


def inspect_state(token, bad, good):
    gh_bad, gh_good = (github(f"releases/tags/{tag}") for tag in (bad, good))
    atom_bad, atom_good = (mirror.read_release(token, ATOM_API, tag) for tag in (bad, good))
    for release, tag in ((gh_bad, bad), (gh_good, good)):
        require(release["tag_name"] == tag and not release["draft"], f"{tag}: not a published release")
    require(not gh_good["prerelease"] and not (gh_good["name"] or "").startswith(MARK),
            f"{good}: cannot restore a withdrawn or prerelease build")
    require(atom_good and atom_good.get("release_status") != "pre"
            and not (atom_good["name"] or "").startswith(MARK), f"{good}: no stable AtomGit mirror")
    require(not gh_bad["prerelease"] or (gh_bad["name"] or "").startswith(MARK),
            f"{bad}: not a stable release or a previous withdrawal")
    gh_latest = github("releases/latest")["tag_name"]
    atom_latest = mirror.updater_tag(token, ATOM_API)
    require(gh_latest in (bad, good) and atom_latest in (bad, good),
            "Unexpected Latest on GitHub or AtomGit; check for a newer release before retrying.")
    require(atom_bad or atom_latest == good, "Missing AtomGit release for the affected Latest")
    return gh_bad, gh_good, atom_bad, atom_good, gh_latest, atom_latest


def withdrawal_notes(release, good, reason):
    name = release.get("name") or release["tag_name"]
    body = release.get("body") or ""
    header = f"**Withdrawn / 已撤回 → {good}**"
    if name.startswith(MARK):
        require(body.startswith(header), "A previous withdrawal points to a different recovery tag.")
        return {"name": name, "body": body}
    return {"name": MARK + name, "body": f"{header}\n\n{reason}\n\n---\n\n{body}".strip()}


def points_to_bad(manifest, bad):
    version = manifest.get("version")
    require(version and mirror.parse_semver(version) and manifest.get("platforms"),
            "Malformed Beta updater manifest.")
    return mirror.parse_semver(version) == mirror.parse_semver(bad) or any(
        f"/download/{bad}/" in entry["url"] for entry in manifest["platforms"].values()
    )


def beta_plan(base, token, bad):
    release = (github(f"releases/tags/{BETA}") if base == GITHUB
               else mirror.read_release(token, ATOM_API, BETA))
    require(release and release["tag_name"] == BETA, f"Cannot read {base} Beta release")
    asset = mirror.find_attachment(release, "latest.json")
    # Upload may have failed after removing the affected alias on a previous attempt.
    if not asset:
        return None, True
    raw = public(f"{base}/download/{BETA}/latest.json")
    if base == GITHUB and asset.get("digest"):
        require(asset["digest"] == "sha256:" + hashlib.sha256(raw).hexdigest(),
                f"{base}: cached Beta manifest differs from the live asset")
    return {"id": asset.get("id"), "manifest": raw}, points_to_bad(json.loads(raw), bad)


def restore_beta(base, token, bad, raw, plan):
    if not plan[1]:
        return
    require(beta_plan(base, token, bad) == plan, f"{base}: Beta changed during withdrawal")
    asset = plan[0]
    with tempfile.TemporaryDirectory() as work:
        path = Path(work) / "latest.json"
        path.write_bytes(raw)
        if base == GITHUB:
            if asset:
                require(isinstance(asset["id"], int), "Invalid GitHub Beta asset ID")
                subprocess.run(["gh", "api", "-X", "DELETE",
                                f"repos/{REPO}/releases/assets/{asset['id']}"], check=True)
            subprocess.run(["gh", "release", "upload", BETA, path, "-R", REPO], check=True)
        else:
            if asset:
                mirror.delete_atomgit_attachment(token, ATOM_API, BETA, path.name, asset)
            mirror.upload_asset_to_atomgit(token, ATOM_API, BETA, path.name, str(path), print)


def verify_live(base, bad, good, manifest, changed_beta):
    # Use public updater URLs, not just authenticated release metadata: caches may lag.
    if base == GITHUB:
        latest = github("releases/latest")
        url = f"{base}/latest/download/latest.json"
    else:
        latest = json.loads(public(f"{ATOM_API}/releases/latest"))
        url = f"{base}/download/{good}/latest.json"
        for asset in latest.get("assets") or []:
            link = asset.get("browser_download_url") or ""
            if asset["name"] == "latest.json" and link.startswith(f"{base}/download/"):
                url = link
                break
    require(latest["tag_name"] == good and json.loads(public(url)) == manifest,
            f"{base}: public stable updater has not recovered")
    beta = json.loads(public(f"{base}/download/{BETA}/latest.json"))
    require(not points_to_bad(beta, bad)
            and (not changed_beta or beta == manifest), f"{base}: public Beta manifest still unsafe")


def withdraw(bad, good, reason, token, dry_run):
    require(stable_version(good) < stable_version(bad), "Recovery must be strictly older.")
    require(token and 0 < len(reason) <= 240 and len(reason.splitlines()) == 1,
            "Set ATOMGIT_TOKEN and a single-line public reason (1–240 characters).")
    report(f"{'Preview only' if dry_run else 'Withdrawal'}: {bad} → {good}")
    before = inspect_state(token, bad, good)
    raw = verify_recovery(good, before[1], before[3])
    plans = {base: beta_plan(base, token, bad) for base in (GITHUB, ATOM)}
    for base, latest, affected in zip(plans, before[-2:], (before[0], before[2])):
        require(plans[base][0] or (affected and (affected.get("name") or "").startswith(MARK)),
                f"{base}: Beta asset missing before withdrawal; check the channel manually.")
        action = "restore" if plans[base][1] else "leave unchanged"
        report(f"{base}: Latest {latest} → {good}; Beta: {action}.")

    gh_bad, gh_good, atom_bad, atom_good, gh_latest, atom_latest = before
    gh_notes = withdrawal_notes(gh_bad, good, reason)
    atom_notes = withdrawal_notes(atom_bad, good, reason) if atom_bad else None
    if dry_run:
        report("No writes. Disable dry_run with the same inputs to execute.")
        return

    competing = []
    for status in ("in_progress", "queued"):
        competing.extend(github(f"actions/runs?status={status}&per_page=100")["workflow_runs"])
    for run in competing:
        require(Path(run["path"]).name not in {"native-package.yml", "sync-atomgit.yml",
                "promote-native-stable.yml", "repair-release-assets.yml"},
                "Publication or mirror in progress. Stop the competing writer before retrying.")
    after = inspect_state(token, bad, good)
    require(before[-2:] == after[-2:] and
            all(release_snapshot(a) == release_snapshot(b) for a, b in zip(before[:4], after[:4])),
            "Release state changed during verification; start a new preview.")
    if gh_latest != good:
        github(f"releases/{gh_good['id']}", {"make_latest": "true"})
    if not gh_bad["prerelease"]:
        github(f"releases/{gh_bad['id']}", {**gh_notes, "prerelease": True, "make_latest": "false"})
    marked = github(f"releases/tags/{bad}")
    require(marked["prerelease"] and marked["name"] == gh_notes["name"]
            and marked["body"].strip() == gh_notes["body"].strip(), "GitHub withdrawal not confirmed")
    report(f"GitHub marked {bad} withdrawn; Git tags and installers retained.")

    failures = []
    # A metadata edit alone may move AtomGit /latest. Promote the recovery release last.
    try:
        if atom_bad and (atom_bad["release_status"] != "pre" or atom_bad["name"] != atom_notes["name"]):
            mirror.update_release(token, ATOM_API, bad, {**atom_notes, "release_status": "pre"})
        if (atom_latest != good or atom_good["release_status"] != "latest"
                or mirror.updater_tag(token, ATOM_API) != good):
            mirror.update_release(token, ATOM_API, good, {
                "name": atom_good["name"], "body": atom_good["body"], "release_status": "latest",
            })
        report(f"AtomGit stable recovery requested: {good}.")
    except Exception as exc:
        # Still close the GitHub Beta route if the mirror failed after GitHub was changed.
        failures.append(f"AtomGit stable recovery failed: {exc}")
        del plans[ATOM]
    for base, plan in plans.items():
        try:
            restore_beta(base, token, bad, raw, plan)
        except Exception as exc:
            failures.append(f"{base} Beta update failed: {exc}")
    for base, plan in plans.items():
        for delay in (0, 3, 8, 15, 30):
            time.sleep(delay)
            try:
                verify_live(base, bad, good, json.loads(raw), plan[1])
                break
            except (RuntimeError, ValueError, KeyError, subprocess.CalledProcessError):
                continue
        else:
            failures.append(f"{base}: public stable or Beta endpoint not confirmed")
            continue
        report(f"{base}: verified public stable and Beta updater endpoints.")
    for failure in failures:
        report(failure)
    require(not failures, "Some channels still need recovery.")
    report("Already installed? Publish migration or recovery instructions; clients won't auto-downgrade.")


if __name__ == "__main__":
    try:
        withdraw(os.environ["WITHDRAW_TAG"], os.environ["RESTORE_TAG"],
                 os.environ["WITHDRAW_REASON"].strip(), os.getenv("ATOMGIT_TOKEN", "").strip(),
                 os.getenv("DRY_RUN") != "false")
    except Exception as exc:
        report("FAILED: check both Latest and updater-beta endpoints. Fix the cause and rerun "
               "with the same tags. Completed recovery steps are not reverted.")
        raise SystemExit(str(exc)) from None
