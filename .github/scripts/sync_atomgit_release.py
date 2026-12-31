#!/usr/bin/env python3
# Copyright (C) 2026 AnalyseDeCircuit
# SPDX-License-Identifier: GPL-3.0-only
"""Mirror a GitHub Release and its installer assets to AtomGit Releases.

Retries transient AtomGit API errors, GitHub asset download glitches, and
Huawei OBS upload stalls using capped exponential backoff with equal jitter,
honoring HTTP Retry-After headers and refreshing pre-signed OBS URLs on each
upload attempt.
"""

from __future__ import annotations

import concurrent.futures
import json
import os
import random
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from typing import Any

RETRYABLE_HTTP_STATUSES = frozenset({408, 425, 429, 500, 502, 503, 504})
# Pre-signed OBS URLs can return 403 if the signature expires mid-retry; fetching
# a fresh upload_url on the next attempt recovers cleanly.
RETRYABLE_OBS_STATUSES = RETRYABLE_HTTP_STATUSES | frozenset({403})

API_MAX_ATTEMPTS = 5
API_BASE_DELAY_S = 2.0
API_MAX_DELAY_S = 60.0

DOWNLOAD_MAX_ATTEMPTS = 4
DOWNLOAD_BASE_DELAY_S = 2.0
DOWNLOAD_MAX_DELAY_S = 30.0

# Reserve the remaining attempts for the second hosted runner.
UPLOAD_MAX_ATTEMPTS = 2
UPLOAD_BASE_DELAY_S = 3.0
UPLOAD_MAX_DELAY_S = 60.0
RETRY_AFTER_CAP_S = 120.0

MAX_WORKERS = 4
# Shared with sync-atomgit.yml; os.EX_TEMPFAIL is unavailable on Windows.
TEMPORARY_FAILURE = 75
METADATA = ("sha256sums.txt", "latest.json")
BETA_UPDATER_TAG = "updater-beta"
WITHDRAWN_PREFIX = "[WITHDRAWN] "
OBS_MIN_SPEED_BYTES = 65536
OBS_LOW_SPEED_TIME_S = 180
OBS_CONNECT_TIMEOUT_S = 30
OBS_MAX_TIME_S = 600


class PermanentMirrorError(RuntimeError):
    """Error that should not be retried (e.g. invalid token, 400/404)."""


class RetryableMirrorError(RuntimeError):
    """Transient error that should be retried with backoff."""

    def __init__(self, message: str, retry_after_s: float | None = None) -> None:
        super().__init__(message)
        self.retry_after_s = retry_after_s


def parse_retry_after(header_value: str | None) -> float | None:
    if not header_value:
        return None
    try:
        seconds = float(header_value.strip())
    except ValueError:
        return None
    if seconds <= 0:
        return None
    return min(seconds, RETRY_AFTER_CAP_S)


def compute_backoff_delay(
    attempt: int,
    base_delay_s: float,
    max_delay_s: float,
    retry_after_s: float | None = None,
) -> float:
    """Capped exponential backoff with equal jitter to avoid worker thundering herds."""
    exp_cap = min(max_delay_s, base_delay_s * (2 ** max(attempt - 1, 0)))
    jittered = (exp_cap * 0.5) + random.uniform(0.0, exp_cap * 0.5)
    if retry_after_s is not None:
        return max(jittered, min(retry_after_s, RETRY_AFTER_CAP_S))
    return jittered


def render_bar(done: int, total: int, width: int = 20) -> str:
    ratio = (done / total) if total else 1.0
    filled = int(round(ratio * width))
    return f"[{'#' * filled}{'-' * (width - filled)}] {done}/{total} ({ratio * 100:5.1f}%)"


def run_with_retry(
    label: str,
    max_attempts: int,
    base_delay_s: float,
    max_delay_s: float,
    fn,
    log_fn,
):
    for attempt in range(1, max_attempts + 1):
        try:
            return fn(attempt), attempt
        except PermanentMirrorError:
            raise
        except RetryableMirrorError as exc:
            if attempt >= max_attempts:
                raise RetryableMirrorError(f"{exc} (exhausted {max_attempts} attempts)") from exc
            delay = compute_backoff_delay(
                attempt, base_delay_s, max_delay_s, retry_after_s=exc.retry_after_s
            )
            log_fn(
                f"  [RETRY {attempt}/{max_attempts - 1}] {label}: {exc}; "
                f"backing off {delay:.1f}s..."
            )
            time.sleep(delay)
    raise AssertionError("unreachable")


def atomgit_http(
    token: str,
    url: str,
    method: str = "GET",
    payload: dict[str, Any] | None = None,
    timeout_s: int = 60,
    log_fn=print,
) -> tuple[int, Any]:
    """Calls an AtomGit OpenAPI v5 endpoint with backoff on transient failures."""
    data = json.dumps(payload).encode("utf-8") if payload is not None else None
    headers = {
        "Authorization": f"Bearer {token}",
        "Accept": "application/json",
    }
    if data is not None:
        headers["Content-Type"] = "application/json"

    def attempt_once(_attempt: int) -> tuple[int, Any]:
        req = urllib.request.Request(url, data=data, headers=headers, method=method)
        try:
            with urllib.request.urlopen(req, timeout=timeout_s) as resp:
                raw = resp.read().decode("utf-8", errors="replace")
                return resp.status, json.loads(raw) if raw.strip() else {}
        except urllib.error.HTTPError as exc:
            retry_after = parse_retry_after(exc.headers.get("Retry-After") if exc.headers else None)
            if exc.code in RETRYABLE_HTTP_STATUSES:
                raise RetryableMirrorError(
                    f"HTTP {exc.code} from {method} {urllib.parse.urlsplit(url).path}",
                    retry_after_s=retry_after,
                ) from exc
            return exc.code, None
        except (urllib.error.URLError, TimeoutError, OSError) as exc:
            raise RetryableMirrorError(
                f"network error on {method} {urllib.parse.urlsplit(url).path}: {exc}"
            ) from exc

    result, _ = run_with_retry(
        label=f"{method} {urllib.parse.urlsplit(url).path}",
        max_attempts=API_MAX_ATTEMPTS,
        base_delay_s=API_BASE_DELAY_S,
        max_delay_s=API_MAX_DELAY_S,
        fn=attempt_once,
        log_fn=log_fn,
    )
    return result


def download_github_asset(gh_repo: str, tag: str, name: str, tmpdir: str, log_fn) -> str:
    local_path = os.path.join(tmpdir, name)

    def attempt_once(_attempt: int) -> str:
        proc = subprocess.run(
            [
                "gh",
                "release",
                "download",
                tag,
                "-R",
                gh_repo,
                "-p",
                name,
                "-D",
                tmpdir,
                "--clobber",
            ],
            capture_output=True,
            text=True,
        )
        if proc.returncode != 0:
            raise RetryableMirrorError(f"gh download failed (exit {proc.returncode})")
        return local_path

    path, _ = run_with_retry(
        label=f"download {name}",
        max_attempts=DOWNLOAD_MAX_ATTEMPTS,
        base_delay_s=DOWNLOAD_BASE_DELAY_S,
        max_delay_s=DOWNLOAD_MAX_DELAY_S,
        fn=attempt_once,
        log_fn=log_fn,
    )
    return path


def upload_asset_to_atomgit(
    token: str,
    api_base: str,
    encoded_tag: str,
    name: str,
    local_path: str,
    log_fn,
) -> tuple[float, int]:
    """Uploads a local file to AtomGit OBS, refreshing the pre-signed URL on every retry."""
    encoded_name = urllib.parse.quote(name, safe="")

    def attempt_once(attempt: int) -> float:
        status, upload_info = atomgit_http(
            token,
            f"{api_base}/releases/{encoded_tag}/upload_url?file_name={encoded_name}",
            method="GET",
            log_fn=log_fn,
        )
        if status != 200 or not isinstance(upload_info, dict) or not upload_info.get("url"):
            raise PermanentMirrorError(
                f"failed to obtain upload URL (HTTP {status})"
            )

        upload_url = upload_info["url"]
        upload_headers = upload_info.get("headers") or {}

        # Only log numeric metrics. OBS error bodies and curl diagnostics can
        # echo the signed URL, so neither belongs in the workflow log.
        curl_cmd = [
            "curl",
            "--silent",
            "--connect-timeout",
            str(OBS_CONNECT_TIMEOUT_S),
            "--max-time",
            str(OBS_MAX_TIME_S),
            "--speed-limit",
            str(OBS_MIN_SPEED_BYTES),
            "--speed-time",
            str(OBS_LOW_SPEED_TIME_S),
            "-o",
            os.devnull,
            "-w",
            "%{http_code} bytes=%{size_upload} speed=%{speed_upload}B/s "
            "dns=%{time_namelookup}s connect=%{time_connect}s tls=%{time_appconnect}s "
            "first_response=%{time_starttransfer}s total=%{time_total}s",
            "-X",
            "PUT",
            "-T",
            local_path,
        ]
        for header_name, header_val in upload_headers.items():
            curl_cmd.extend(["-H", f"{header_name}: {header_val}"])
        curl_cmd.append(upload_url)

        started = time.monotonic()
        # Never print curl_cmd because upload_url holds pre-signed OBS query params.
        proc = subprocess.run(curl_cmd, capture_output=True, text=True)
        elapsed = max(time.monotonic() - started, 0.001)
        http_code_raw, _, metrics = proc.stdout.strip().partition(" ")
        http_code = int(http_code_raw) if http_code_raw.isdigit() else 0
        log_fn(f"  [OBS] {name} attempt={attempt} curl={proc.returncode} HTTP={http_code} {metrics}")

        if proc.returncode != 0:
            raise RetryableMirrorError(f"OBS transport error (curl exit {proc.returncode})")
        if 200 <= http_code < 300:
            return elapsed
        if http_code in RETRYABLE_OBS_STATUSES:
            raise RetryableMirrorError(f"OBS HTTP {http_code}")
        raise PermanentMirrorError(f"OBS HTTP {http_code}")

    return run_with_retry(
        label=f"upload {name}",
        max_attempts=UPLOAD_MAX_ATTEMPTS,
        base_delay_s=UPLOAD_BASE_DELAY_S,
        max_delay_s=UPLOAD_MAX_DELAY_S,
        fn=attempt_once,
        log_fn=log_fn,
    )


def read_release(token: str, api_base: str, tag: str) -> dict[str, Any] | None:
    encoded = urllib.parse.quote(tag, safe="")
    status, release = atomgit_http(token, f"{api_base}/releases/tags/{encoded}")
    if status == 404:
        return None
    if status != 200 or not isinstance(release, dict) or release.get("tag_name") != tag:
        raise PermanentMirrorError(f"Could not read AtomGit release {tag} (HTTP {status})")
    return release


def attachment_names(release: dict[str, Any]) -> set[str]:
    return {
        item["name"]
        for key in ("assets", "attach_files")
        for item in release.get(key) or []
        if isinstance(item, dict) and item.get("name")
    }


def verify_assets(token: str, api_base: str, tag: str, expected: set[str]) -> dict[str, Any]:
    # An OBS success does not guarantee that the attachment is listed yet.
    for delay in (0, 2, 5, 10, 20):
        if delay:
            time.sleep(delay)
        release = read_release(token, api_base, tag)
        missing = expected - attachment_names(release or {})
        if release and not missing:
            print(f"Verified {len(expected)} GitHub assets on AtomGit for {tag}.")
            return release
    raise RetryableMirrorError(f"AtomGit still missing: {', '.join(sorted(missing))}")


def github_release(gh_repo: str, tag: str) -> dict[str, Any]:
    # Native Package publishes the release before generating latest.json
    # and removing temporary signatures. Never treat that snapshot as final.
    for delay in (0, 10, 20, 30, 60):
        if delay:
            time.sleep(delay)
        release = json.loads(
            subprocess.check_output([
                "gh", "release", "view", tag, "-R", gh_repo, "--json",
                "tagName,name,body,isDraft,isPrerelease,targetCommitish,assets",
            ])
        )
        if release["tagName"] != tag or release["isDraft"]:
            raise SystemExit(f"Expected a published GitHub release for {tag}.")
        # A manual replay must not put a withdrawn stable build back on updater-beta.
        if (release.get("name") or "").startswith(WITHDRAWN_PREFIX):
            raise SystemExit(f"Refusing to mirror withdrawn release {tag}.")
        assets = release["assets"]
        names = {asset["name"] for asset in assets}
        if (
            set(METADATA) <= names
            and not any(n.endswith(".sig") for n in names)
            and all(a["state"] == "uploaded" and a["size"] for a in assets)
        ):
            return release
        print(f"Waiting for GitHub to finalize {tag} assets.")
    raise SystemExit(f"GitHub release {tag} is missing finalized packages or update metadata.")


def update_release(token: str, api_base: str, tag: str, patch: dict[str, str]) -> None:
    encoded = urllib.parse.quote(tag, safe="")
    status, _ = atomgit_http(
        token, f"{api_base}/releases/{encoded}", method="PATCH", payload=patch,
    )
    if status not in (200, 201, 204):
        raise PermanentMirrorError(f"Cannot update {tag} on AtomGit (HTTP {status})")
    updated = read_release(token, api_base, tag) or {}
    if not all((updated.get(k) or "").strip() == v.strip() for k, v in patch.items()):
        raise RetryableMirrorError(f"AtomGit has not confirmed the release update for {tag}")
    print(f"Updated AtomGit release {tag} ({updated.get('release_status')}).")


def updater_tag(token: str, api_base: str) -> str | None:
    status, release = atomgit_http(token, f"{api_base}/releases/latest")
    if status == 404:
        return None
    if status != 200 or not isinstance(release, dict) or not release.get("tag_name"):
        raise PermanentMirrorError(f"Cannot read AtomGit updater endpoint (HTTP {status})")
    return release["tag_name"]


def parse_semver(raw: str) -> tuple[tuple[int, int, int], tuple[tuple[int, int | str], ...] | None] | None:
    cleaned = raw.strip().lstrip("vV").split("+", 1)[0]
    core_part, sep, pre_part = cleaned.partition("-")
    parts = core_part.split(".")
    if len(parts) != 3 or not all(p.isdigit() for p in parts):
        return None
    core = (int(parts[0]), int(parts[1]), int(parts[2]))
    if not sep or not pre_part:
        return (core, None)
    pre = tuple((0, int(seg)) if seg.isdigit() else (1, seg) for seg in pre_part.split("."))
    return (core, pre)


def compare_semver(
    left: tuple[tuple[int, int, int], tuple[tuple[int, int | str], ...] | None],
    right: tuple[tuple[int, int, int], tuple[tuple[int, int | str], ...] | None],
) -> int:
    if left[0] != right[0]:
        return -1 if left[0] < right[0] else 1
    lpre, rpre = left[1], right[1]
    if lpre is None and rpre is None:
        return 0
    if lpre is None:
        return 1
    if rpre is None:
        return -1
    if lpre == rpre:
        return 0
    return -1 if lpre < rpre else 1


def find_attachment(release: dict[str, Any], name: str) -> dict[str, Any] | None:
    for key in ("assets", "attach_files"):
        for item in release.get(key) or []:
            if isinstance(item, dict) and item.get("name") == name:
                return item
    return None


def fetch_json_url(url: str, token: str | None = None) -> dict[str, Any] | None:
    headers = {"Accept": "application/json"}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    req = urllib.request.Request(url, headers=headers, method="GET")
    try:
        with urllib.request.urlopen(req, timeout=30) as resp:
            if resp.status != 200:
                return None
            return json.loads(resp.read().decode("utf-8"))
    except (urllib.error.URLError, TimeoutError, OSError, ValueError):
        return None


def delete_atomgit_attachment(
    token: str,
    api_base: str,
    encoded_tag: str,
    name: str,
    asset: dict[str, Any],
) -> None:
    # AtomGit downloads by filename but deletes by attachment ID.
    asset_id = str(asset.get("id") or "")
    if not asset_id.isascii() or not asset_id.isdecimal():
        raise PermanentMirrorError(f"Missing or invalid AtomGit attachment ID for {name}")
    status, _ = atomgit_http(
        token,
        f"{api_base}/releases/{encoded_tag}/attach_files/{asset_id}",
        method="DELETE",
    )
    if status in (200, 204):
        return
    if status == 404:
        # A retried DELETE can arrive after the first request succeeded.
        release = read_release(token, api_base, urllib.parse.unquote(encoded_tag))
        if release is not None and find_attachment(release, name) is None:
            return
    raise PermanentMirrorError(
        f"Cannot delete existing {name} on AtomGit {encoded_tag} (HTTP {status})"
    )


def sync_beta_updater_manifest(
    token: str,
    api_base: str,
    owner: str,
    repo: str,
    gh_repo: str,
    tag: str,
) -> None:
    if not tag.startswith("v"):
        return

    with tempfile.TemporaryDirectory(prefix="atomgit-beta-updater-") as tmpdir:
        local_manifest = download_github_asset(gh_repo, tag, "latest.json", tmpdir, print)
        with open(local_manifest, "r", encoding="utf-8") as fh:
            source_manifest = json.load(fh)
        source_version = str(source_manifest.get("version") or "").strip()
        source_ver = parse_semver(source_version)
        if not source_ver:
            raise PermanentMirrorError(f"Invalid version in {tag} latest.json: {source_version!r}")

        beta_release = read_release(token, api_base, BETA_UPDATER_TAG)
        if beta_release is None:
            create_payload = {
                "tag_name": BETA_UPDATER_TAG,
                "target_commitish": "main",
                "name": "Beta Updater Manifest",
                "body": "This release hosts latest.json for the beta update channel. Do not delete.",
                "release_status": "pre",
            }
            status, created = atomgit_http(
                token, f"{api_base}/releases", method="POST", payload=create_payload
            )
            if status not in (200, 201):
                raise PermanentMirrorError(
                    f"Failed to create AtomGit {BETA_UPDATER_TAG} release (HTTP {status})"
                )
            beta_release = created if isinstance(created, dict) else {}
            print(f"Created AtomGit {BETA_UPDATER_TAG} release.")

        existing_asset = find_attachment(beta_release, "latest.json")
        download_url = (
            (existing_asset.get("browser_download_url") if existing_asset else None)
            or f"https://atomgit.com/{owner}/{repo}/releases/download/{BETA_UPDATER_TAG}/latest.json"
        )
        if existing_asset is not None:
            existing_manifest = fetch_json_url(download_url)
            if isinstance(existing_manifest, dict):
                existing_version = str(existing_manifest.get("version") or "").strip()
                existing_ver = parse_semver(existing_version)
                if existing_ver and compare_semver(source_ver, existing_ver) < 0:
                    print(
                        f"Skipping AtomGit {BETA_UPDATER_TAG} update: "
                        f"{source_version} is older than existing {existing_version}."
                    )
                    return
                if existing_manifest == source_manifest:
                    print(f"Verified AtomGit {BETA_UPDATER_TAG} already points to {source_version}.")
                    return
            delete_atomgit_attachment(
                token,
                api_base,
                urllib.parse.quote(BETA_UPDATER_TAG, safe=""),
                "latest.json",
                existing_asset,
            )

        upload_asset_to_atomgit(
            token,
            api_base,
            urllib.parse.quote(BETA_UPDATER_TAG, safe=""),
            "latest.json",
            local_manifest,
            print,
        )

    verify_assets(token, api_base, BETA_UPDATER_TAG, {"latest.json"})
    verify_url = (
        f"https://atomgit.com/{owner}/{repo}/releases/download/{BETA_UPDATER_TAG}/latest.json"
    )
    for delay in (0, 2, 5, 10, 20):
        if delay:
            time.sleep(delay)
        published = fetch_json_url(verify_url)
        if isinstance(published, dict) and published.get("version") == source_version:
            print(f"Verified AtomGit {BETA_UPDATER_TAG} points to {source_version}.")
            return
    raise RetryableMirrorError(f"AtomGit {BETA_UPDATER_TAG} does not serve {source_version} yet")


def main() -> None:
    tag = os.environ["RELEASE_TAG"].strip()
    token = os.environ["ATOMGIT_TOKEN"].strip()
    gh_repo = os.environ["GH_REPO"]
    owner = os.environ["ATOMGIT_OWNER"]
    repo = os.environ["ATOMGIT_REPO"]
    api_base = f"https://api.atomgit.com/api/v5/repos/{owner}/{repo}"

    if not tag or not token:
        raise SystemExit("RELEASE_TAG and ATOMGIT_TOKEN are required.")
    print(
        f"Runner: {os.getenv('ImageOS', 'local')} {os.getenv('RUNNER_ARCH', '')} "
        f"{os.getenv('ImageVersion', '')}; see Set up job for cloud and region."
    )
    gh_meta = github_release(gh_repo, tag)
    assets = gh_meta["assets"]
    by_name = {a["name"]: a for a in assets}
    payloads = sorted(by_name.keys() - set(METADATA), key=lambda name: by_name[name]["size"])
    if not payloads:
        raise SystemExit("Refusing to mirror update metadata without packages.")

    status, me = atomgit_http(token, "https://api.atomgit.com/api/v5/user", method="GET")
    if status != 200 or not isinstance(me, dict):
        raise SystemExit(
            f"ATOMGIT_TOKEN was rejected by AtomGit (HTTP {status}).\n"
            "Please verify the GitHub Actions secret ATOMGIT_TOKEN holds a valid AtomGit "
            "Personal Access Token with repo/release write scope."
        )
    print(f"Authenticated on AtomGit as: {me.get('login') or me.get('username') or 'ok'}")

    notes = {"name": gh_meta.get("name") or tag, "body": gh_meta.get("body") or tag}
    existing = read_release(token, api_base, tag)
    if existing is None:
        # Keep the previous stable update discoverable until all packages are ready.
        create_payload = {
            "tag_name": tag,
            "target_commitish": gh_meta.get("targetCommitish") or "main",
            **notes,
            "release_status": "pre",
        }
        status, created = atomgit_http(
            token, f"{api_base}/releases", method="POST", payload=create_payload
        )
        if status not in (200, 201):
            raise SystemExit(f"Failed to create AtomGit release {tag} (HTTP {status})")
        existing = created if isinstance(created, dict) else {}
        print(f"Created AtomGit release for {tag}.")
    else:
        print(f"AtomGit release {tag} already exists; syncing missing assets.")

    existing_names = attachment_names(existing) & by_name.keys()
    total_count = len(assets)
    total_bytes = sum(a.get("size", 0) for a in assets)
    encoded_tag = urllib.parse.quote(tag, safe="")

    lock = threading.Lock()
    completed_count = 0
    completed_bytes = 0
    summary_rows: dict[str, tuple[str, str, str, str, str]] = {}
    failures: list[tuple[str, Exception]] = []

    def safe_log(message: str) -> None:
        with lock:
            print(message)

    print(
        f"GitHub release {tag}: {total_count} assets ({total_bytes / (1024 * 1024):.1f} MiB total, "
        f"{len(existing_names)} already on AtomGit, workers={MAX_WORKERS})."
    )

    def sync_one(name: str) -> None:
        nonlocal completed_count, completed_bytes
        size_bytes = by_name[name]["size"]
        size_mb = size_bytes / (1024 * 1024)

        if name in existing_names:
            with lock:
                completed_count += 1
                completed_bytes += size_bytes
                print(f"{render_bar(completed_count, total_count)} SKIP {name} ({size_mb:.1f} MiB)")
                summary_rows[name] = (name, f"{size_mb:.1f} MiB", "skipped", "-", "-")
            return

        local_path = os.path.join(tmpdir, name)
        try:
            safe_log(f"  [GET] {name} ({size_mb:.1f} MiB)...")
            download_github_asset(gh_repo, tag, name, tmpdir, safe_log)
            if os.path.getsize(local_path) != size_bytes:
                raise RetryableMirrorError("GitHub download size mismatch")
            elapsed, attempts = upload_asset_to_atomgit(
                token, api_base, encoded_tag, name, local_path, safe_log
            )
            speed = size_mb / elapsed
            with lock:
                completed_count += 1
                completed_bytes += size_bytes
                print(
                    f"{render_bar(completed_count, total_count)} [OK]  {name} "
                    f"({size_mb:.1f} MiB in {elapsed:.1f}s, {speed:.1f} MiB/s, "
                    f"attempts={attempts} | "
                    f"{completed_bytes / (1024 * 1024):.1f}/{total_bytes / (1024 * 1024):.1f} MiB)"
                )
                summary_rows[name] = (
                    name,
                    f"{size_mb:.1f} MiB",
                    "uploaded",
                    str(attempts),
                    f"{elapsed:.1f}s ({speed:.1f} MiB/s)",
                )
        except Exception as exc:
            with lock:
                completed_count += 1
                print(f"{render_bar(completed_count, total_count)} [ERR] {name}: {exc}")
                summary_rows[name] = (
                    name,
                    f"{size_mb:.1f} MiB",
                    "failed",
                    "-",
                    str(exc)[:80],
                )
                failures.append((name, exc))
        finally:
            if os.path.exists(local_path):
                os.remove(local_path)

    with tempfile.TemporaryDirectory(prefix="atomgit-assets-") as tmpdir:
        for name in sorted(existing_names):
            sync_one(name)
        pending = [name for name in payloads if name not in existing_names]
        # Probe with the smallest missing package, not a tiny metadata file.
        # Bound in-flight work so a broken route cannot exhaust every asset's retries.
        width = 1
        with concurrent.futures.ThreadPoolExecutor(max_workers=MAX_WORKERS) as pool:
            while pending and not failures:
                batch, pending = pending[:width], pending[width:]
                print(f"Uploading {len(batch)} package(s); {len(pending)} queued.")
                futures = [pool.submit(sync_one, name) for name in batch]
                for future in futures:
                    future.result()
                width = min(MAX_WORKERS, width * 2)

        expected = set(payloads)
        for name in METADATA:
            if failures:
                break
            if name not in existing_names:
                verify_assets(token, api_base, tag, expected)
                sync_one(name)
            expected.add(name)

    summary_path = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary_path:
        with open(summary_path, "a", encoding="utf-8") as fh:
            fh.write(f"## AtomGit Release Mirror: `{tag}`\n\n")
            fh.write(f"Target: https://atomgit.com/{owner}/{repo}/releases\n\n")
            fh.write("| Asset | Size | Status | Attempts | Transfer |\n")
            fh.write("|---|---:|---|---:|---|\n")
            for asset in assets:
                row = summary_rows.get(asset["name"])
                if row:
                    fh.write(f"| `{row[0]}` | {row[1]} | {row[2]} | {row[3]} | {row[4]} |\n")

    if failures:
        details = "; ".join(f"{name}: {err}" for name, err in failures)
        if all(isinstance(err, RetryableMirrorError) for _, err in failures):
            raise RetryableMirrorError(details)
        raise SystemExit(f"Failed to mirror assets to AtomGit: {details}")

    verified = verify_assets(token, api_base, tag, set(by_name))
    sync_beta_updater_manifest(token, api_base, owner, repo, gh_repo, tag)
    notes_changed = any((verified.get(k) or "").strip() != v.strip() for k, v in notes.items())
    if gh_meta["isPrerelease"]:
        if notes_changed:
            update_release(token, api_base, tag, notes)
        return

    # A PATCH to a historical release can move /latest even though the
    # individual tags still say "none" and "latest". Check the updater's URL.
    latest = subprocess.check_output(
        ["gh", "release", "view", "-R", gh_repo, "--json", "tagName", "--jq", ".tagName"],
        text=True,
    ).strip()
    if latest != tag:
        if notes_changed:
            update_release(token, api_base, tag, notes)
        if updater_tag(token, api_base) != tag:
            return
        # Restore only a fully mirrored release already marked as latest.
        current = read_release(token, api_base, latest)
        if not current or current.get("release_status") != "latest":
            print(f"{latest} is not published on AtomGit yet; leaving the existing channel intact.")
            return
        source = github_release(gh_repo, latest)
        verify_assets(token, api_base, latest, {a["name"] for a in source["assets"]})
        notes = {"name": current["name"], "body": current["body"]}
    elif (
        not notes_changed
        and verified.get("release_status") == "latest"
        and updater_tag(token, api_base) == tag
    ):
        print(f"Verified AtomGit updater points to {tag}.")
        return

    update_release(token, api_base, latest, {**notes, "release_status": "latest"})
    for delay in (0, 2, 5, 10, 20):
        if delay:
            time.sleep(delay)
        if updater_tag(token, api_base) == latest:
            print(f"Verified AtomGit updater points to {latest}.")
            return
    raise RetryableMirrorError(f"AtomGit updater does not point to {latest}")


if __name__ == "__main__":
    try:
        main()
    except RetryableMirrorError as exc:
        print(f"Transient mirror failure: {exc}", file=sys.stderr)
        sys.exit(TEMPORARY_FAILURE)
