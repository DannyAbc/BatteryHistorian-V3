#!/usr/bin/env python3
# Copyright 2026 CXL
# SPDX-License-Identifier: Apache-2.0
"""Create or update a GitHub Release and upload assets via REST API only (no local git repo needed)."""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import time
import urllib.error
import urllib.parse
import urllib.request

API_ROOT = "https://api.github.com"
UPLOAD_ROOT = "https://uploads.github.com"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", default=os.environ.get("GITHUB_REPOSITORY", ""))
    parser.add_argument("--tag", required=True)
    parser.add_argument("--title", default="")
    parser.add_argument("--notes-file", default="")
    parser.add_argument("--prerelease", choices=["true", "false"], required=True)
    parser.add_argument("--commit-sha", default="")
    parser.add_argument("--asset", action="append", required=True, dest="assets")
    parser.add_argument("--attach-only", action="store_true", help="Wait for an existing release and upload assets without changing its metadata")
    parser.add_argument("--wait-seconds", type=int, default=0, help="With --attach-only, wait up to this many seconds for the release to appear")
    parser.add_argument("--keychain-service", default="", help="Read GitHub token from macOS Keychain service item")
    parser.add_argument("--keychain-account", default="", help="Optional account name of the Keychain item")
    args = parser.parse_args()

    token = os.environ.get("GITHUB_TOKEN", "")
    if not token and args.keychain_service:
        cmd = ["security", "find-generic-password", "-s", args.keychain_service]
        if args.keychain_account:
            cmd += ["-a", args.keychain_account]
        cmd += ["-w"]
        try:
            token = subprocess.check_output(cmd, stderr=subprocess.DEVNULL, text=True).strip()
        except subprocess.CalledProcessError:
            raise SystemExit("Unable to read GitHub token from macOS Keychain; check item name and keychain permission")
    if not token:
        raise SystemExit("Provide GITHUB_TOKEN environment variable or --keychain-service")
    if not args.repo or "/" not in args.repo:
        raise SystemExit("A valid owner/repo must be supplied via --repo or GITHUB_REPOSITORY")

    if not args.attach_only:
        if not args.title or not args.notes_file or not args.commit_sha:
            raise SystemExit("--title, --notes-file and --commit-sha are required unless --attach-only is used")

    prerelease = args.prerelease == "true"
    notes = open(args.notes_file, encoding="utf-8").read() if args.notes_file else ""
    repo_path = f"/repos/{args.repo}"

    def call(method: str, url: str, body: bytes | None = None, extra_headers: dict | None = None, allow_404: bool = False):
        headers = {
            "Accept": "application/vnd.github+json",
            "Authorization": f"Bearer {token}",
            "User-Agent": "BH-V3-release-publisher",
            "X-GitHub-Api-Version": "2022-11-28",
        }
        if body is not None and extra_headers is None:
            headers["Content-Type"] = "application/json"
        if extra_headers:
            headers.update(extra_headers)

        timeout = 300 if url.startswith(UPLOAD_ROOT) else 60
        for attempt in range(4):
            try:
                req = urllib.request.Request(url, data=body, headers=headers, method=method)
                with urllib.request.urlopen(req, timeout=timeout) as resp:
                    raw = resp.read()
                    data = json.loads(raw.decode("utf-8")) if raw else None
                    return resp.status, data
            except urllib.error.HTTPError as exc:
                if exc.code == 404 and allow_404:
                    return 404, None
                raw = exc.read().decode("utf-8", errors="replace")
                if exc.code in (500, 502, 503, 504) and attempt < 3:
                    time.sleep(3 * (attempt + 1))
                    continue
                raise SystemExit(f"GitHub API {method} failed with HTTP {exc.code}: {raw[:600]}")
            except (urllib.error.URLError, TimeoutError) as exc:
                if attempt < 3:
                    time.sleep(3 * (attempt + 1))
                    continue
                raise SystemExit(f"GitHub API {method} network error after retries: {type(exc).__name__}")
        raise SystemExit("Unreachable retry loop state")

    tag_enc = urllib.parse.quote(args.tag, safe="")
    deadline = time.time() + max(0, args.wait_seconds)
    while True:
        status, release = call("GET", f"{API_ROOT}{repo_path}/releases/tags/{tag_enc}", allow_404=True)
        if status != 404 and release is not None:
            break
        if not args.attach_only or time.time() >= deadline:
            break
        print(f"Waiting for release {args.tag} to be created...")
        time.sleep(15)
    if args.attach_only:
        if status == 404 or release is None:
            raise SystemExit(f"Release {args.tag} does not exist after waiting {args.wait_seconds}s; cannot attach assets")
        print(f"Attaching assets to existing release id={release['id']} url={release['html_url']}")
    elif status == 404 or release is None:
        payload = {
            "tag_name": args.tag,
            "target_commitish": args.commit_sha,
            "name": args.title,
            "body": notes,
            "draft": False,
            "prerelease": prerelease,
            "make_latest": "false" if prerelease else "true",
        }
        _, release = call("POST", f"{API_ROOT}{repo_path}/releases", json.dumps(payload).encode("utf-8"))
        print(f"Created release id={release['id']} url={release['html_url']}")
    else:
        patch = {
            "name": args.title,
            "body": notes,
            "draft": False,
            "prerelease": prerelease,
            "make_latest": "false" if prerelease else "true",
        }
        _, release = call("PATCH", f"{API_ROOT}{repo_path}/releases/{release['id']}", json.dumps(patch).encode("utf-8"))
        print(f"Updated release id={release['id']} url={release['html_url']}")

    release_id = release["id"]
    _, existing = call("GET", f"{API_ROOT}{repo_path}/releases/{release_id}/assets?per_page=100")
    existing = existing or []

    for asset_arg in args.assets:
        asset_path = os.path.abspath(asset_arg)
        if not os.path.isfile(asset_path):
            raise SystemExit(f"Asset file does not exist: {asset_path}")
        name = os.path.basename(asset_path)
        for old in existing:
            if old.get("name") == name:
                call("DELETE", f"{API_ROOT}{repo_path}/releases/assets/{old['id']}")
                print(f"Deleted previous asset {name} (id={old['id']})")

        binary = open(asset_path, "rb").read()
        upload_url = (
            f"{UPLOAD_ROOT}{repo_path}/releases/{release_id}/assets?"
            + urllib.parse.urlencode({"name": name})
        )
        _, uploaded = call("POST", upload_url, binary, {"Content-Type": "application/octet-stream"})
        if uploaded.get("state") != "uploaded" or uploaded.get("size") != len(binary):
            raise SystemExit(f"Asset verification failed after upload: {uploaded}")
        print(f"Uploaded {name}: {len(binary)} bytes -> {uploaded['browser_download_url']}")


if __name__ == "__main__":
    main()
