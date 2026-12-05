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

UPLOAD_MAX_ATTEMPTS = 4
UPLOAD_BASE_DELAY_S = 3.0
UPLOAD_MAX_DELAY_S = 60.0
RETRY_AFTER_CAP_S = 120.0

MAX_WORKERS = 4
# Abort a stalled TCP stream if average speed drops below 64 KiB/s for 60s
# instead of hanging until --max-time.
OBS_MIN_SPEED_BYTES = 65536
OBS_LOW_SPEED_TIME_S = 60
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
                raise RuntimeError(f"{exc} (exhausted {max_attempts} attempts)") from exc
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
            err_body = exc.read().decode("utf-8", errors="replace")
            retry_after = parse_retry_after(exc.headers.get("Retry-After") if exc.headers else None)
            if exc.code in RETRYABLE_HTTP_STATUSES:
                raise RetryableMirrorError(
                    f"HTTP {exc.code} from {method} {urllib.parse.urlsplit(url).path}: "
                    f"{err_body[:200]}",
                    retry_after_s=retry_after,
                ) from exc
            return exc.code, err_body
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
            stderr = proc.stderr.strip() or f"exit {proc.returncode}"
            raise RetryableMirrorError(f"gh download failed: {stderr}")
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

    def attempt_once(_attempt: int) -> float:
        status, upload_info = atomgit_http(
            token,
            f"{api_base}/releases/{encoded_tag}/upload_url?file_name={encoded_name}",
            method="GET",
            log_fn=log_fn,
        )
        if status != 200 or not isinstance(upload_info, dict) or not upload_info.get("url"):
            raise PermanentMirrorError(
                f"failed to obtain upload URL (HTTP {status}): {upload_info}"
            )

        upload_url = upload_info["url"]
        upload_headers = upload_info.get("headers") or {}

        with tempfile.NamedTemporaryFile(prefix="obs-resp-", delete=False) as resp_file:
            resp_path = resp_file.name

        curl_cmd = [
            "curl",
            "-sS",
            "--connect-timeout",
            str(OBS_CONNECT_TIMEOUT_S),
            "--max-time",
            str(OBS_MAX_TIME_S),
            "--speed-limit",
            str(OBS_MIN_SPEED_BYTES),
            "--speed-time",
            str(OBS_LOW_SPEED_TIME_S),
            "-o",
            resp_path,
            "-w",
            "%{http_code}",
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
        resp_body = ""
        try:
            with open(resp_path, "r", encoding="utf-8", errors="replace") as fh:
                resp_body = fh.read(300).strip()
        finally:
            if os.path.exists(resp_path):
                os.remove(resp_path)

        http_code_raw = proc.stdout.strip()
        http_code = int(http_code_raw) if http_code_raw.isdigit() else 0

        if proc.returncode != 0:
            raise RetryableMirrorError(
                f"OBS transport error (curl exit {proc.returncode}): {proc.stderr.strip()}"
            )
        if 200 <= http_code < 300:
            return elapsed
        if http_code in RETRYABLE_OBS_STATUSES:
            raise RetryableMirrorError(f"OBS HTTP {http_code}: {resp_body}")
        raise PermanentMirrorError(f"OBS HTTP {http_code}: {resp_body}")

    return run_with_retry(
        label=f"upload {name}",
        max_attempts=UPLOAD_MAX_ATTEMPTS,
        base_delay_s=UPLOAD_BASE_DELAY_S,
        max_delay_s=UPLOAD_MAX_DELAY_S,
        fn=attempt_once,
        log_fn=log_fn,
    )


def main() -> None:
    tag = os.environ["RELEASE_TAG"].strip()
    token = os.environ["ATOMGIT_TOKEN"].strip()
    gh_repo = os.environ["GH_REPO"]
    owner = os.environ["ATOMGIT_OWNER"]
    repo = os.environ["ATOMGIT_REPO"]
    api_base = f"https://api.atomgit.com/api/v5/repos/{owner}/{repo}"

    if not tag:
        raise SystemExit("RELEASE_TAG is empty.")

    gh_meta = json.loads(
        subprocess.check_output(
            [
                "gh",
                "release",
                "view",
                tag,
                "-R",
                gh_repo,
                "--json",
                "tagName,name,body,isPrerelease,targetCommitish,assets",
            ],
            text=True,
        )
    )

    status, me = atomgit_http(token, "https://api.atomgit.com/api/v5/user", method="GET")
    if status != 200 or not isinstance(me, dict):
        raise SystemExit(
            f"ATOMGIT_TOKEN was rejected by AtomGit (HTTP {status}): {me}\n"
            "Please verify the GitHub Actions secret ATOMGIT_TOKEN holds a valid AtomGit "
            "Personal Access Token with repo/release write scope."
        )
    print(f"Authenticated on AtomGit as: {me.get('login') or me.get('username') or 'ok'}")

    status, releases = atomgit_http(token, f"{api_base}/releases?per_page=100", method="GET")
    if status != 200 or not isinstance(releases, list):
        raise SystemExit(f"Failed to list AtomGit releases (HTTP {status}): {releases}")

    existing = next(
        (item for item in releases if isinstance(item, dict) and item.get("tag_name") == tag),
        None,
    )
    if existing is None:
        create_payload = {
            "tag_name": tag,
            "target_commitish": gh_meta.get("targetCommitish") or "main",
            "name": gh_meta.get("name") or tag,
            "body": gh_meta.get("body") or tag,
            "release_status": "pre" if gh_meta.get("isPrerelease", False) else "latest",
        }
        status, created = atomgit_http(
            token, f"{api_base}/releases", method="POST", payload=create_payload
        )
        if status not in (200, 201):
            raise SystemExit(f"Failed to create AtomGit release {tag} (HTTP {status}): {created}")
        existing = created if isinstance(created, dict) else {}
        print(f"Created AtomGit release for {tag}.")
    else:
        print(f"AtomGit release {tag} already exists; syncing missing assets.")

    existing_names = set()
    for key in ("assets", "attach_files"):
        for item in existing.get(key) or []:
            if isinstance(item, dict) and item.get("name"):
                existing_names.add(item["name"])

    assets = gh_meta.get("assets") or []
    total_count = len(assets)
    total_bytes = sum(a.get("size", 0) for a in assets)
    encoded_tag = urllib.parse.quote(tag, safe="")

    lock = threading.Lock()
    completed_count = 0
    completed_bytes = 0
    summary_rows: dict[str, tuple[str, str, str, str, str]] = {}
    failures: list[tuple[str, str]] = []

    def safe_log(message: str) -> None:
        with lock:
            print(message)

    print(
        f"GitHub release {tag}: {total_count} assets ({total_bytes / (1024 * 1024):.1f} MiB total, "
        f"{len(existing_names)} already on AtomGit, workers={MAX_WORKERS})."
    )

    def sync_one(asset: dict[str, Any], tmpdir: str) -> None:
        nonlocal completed_count, completed_bytes
        name = asset["name"]
        size_bytes = asset.get("size", 0)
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
                failures.append((name, str(exc)))
        finally:
            if os.path.exists(local_path):
                os.remove(local_path)

    ordered_assets = sorted(assets, key=lambda a: a.get("size", 0))
    with tempfile.TemporaryDirectory(prefix="atomgit-assets-") as tmpdir:
        with concurrent.futures.ThreadPoolExecutor(max_workers=MAX_WORKERS) as pool:
            futures = [pool.submit(sync_one, asset, tmpdir) for asset in ordered_assets]
            for fut in concurrent.futures.as_completed(futures):
                fut.result()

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
        raise SystemExit(f"{len(failures)} asset(s) failed to mirror to AtomGit: {details}")


if __name__ == "__main__":
    main()
