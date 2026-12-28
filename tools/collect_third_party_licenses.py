#!/usr/bin/env python3
# Copyright 2026 CXL
# SPDX-License-Identifier: Apache-2.0
"""Collect license/copyright texts for non-dev crates linked or built for the target binary."""

from __future__ import annotations

import argparse
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_MANIFEST = ROOT / "bhistorian" / "Cargo.toml"


def run_capture(args: list[str]) -> str:
    proc = subprocess.run(args, capture_output=True, text=True)
    if proc.returncode != 0:
        sys.stderr.write(proc.stderr[-3000:])
        raise SystemExit(f"Command failed ({proc.returncode}): {' '.join(args)}")
    return proc.stdout


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest-path", default=str(DEFAULT_MANIFEST))
    parser.add_argument("--target", action="append", dest="targets", help="Rust target triple (repeatable)")
    parser.add_argument("--output", required=True)
    args = parser.parse_args()

    targets = args.targets or [next(
        line.split(":", 1)[1].strip()
        for line in run_capture(["rustc", "-vV"]).splitlines()
        if line.startswith("host:")
    )]

    import json

    metadata = json.loads(run_capture(["cargo", "metadata", "--format-version", "1", "--locked", "--manifest-path", args.manifest_path]))
    ws_ids = set(metadata["workspace_members"])
    ws_nv = {(p["name"], p["version"]) for p in metadata["packages"] if p["id"] in ws_ids}
    pkg_map: dict[tuple[str, str], dict] = {}
    for pkg in metadata["packages"]:
        pkg_map.setdefault((pkg["name"], pkg["version"]), pkg)

    pairs: set[tuple[str, str]] = set()
    for target in targets:
        tree_out = run_capture([
            "cargo", "tree", "--manifest-path", args.manifest_path,
            "--target", target, "-e", "normal,build", "--locked", "--prefix", "none",
        ])
        for line in tree_out.splitlines():
            parts = line.strip().split()
            if len(parts) < 2:
                continue
            name, ver_token = parts[0], parts[1]
            if not ver_token.startswith("v"):
                continue
            version = ver_token[1:]
            if (name, version) not in ws_nv:
                pairs.add((name, version))

    sections: list[str] = []
    missing: list[str] = []
    used_files_total = 0
    for name, version in sorted(pairs):
        pkg = pkg_map.get((name, version))
        if not pkg:
            missing.append(f"{name} {version} (metadata missing)")
            continue
        manifest_dir = Path(pkg["manifest_path"]).resolve().parent
        license_files: list[Path] = []
        if pkg.get("license_file"):
            lf = (manifest_dir / pkg["license_file"]).resolve()
            if lf.is_file():
                license_files.append(lf)
        for pattern in ("LICENSE*", "LICENCE*", "COPYING*", "NOTICE*"):
            for candidate in sorted(manifest_dir.glob(pattern)):
                if candidate.is_file() and candidate.stat().st_size <= 512 * 1024:
                    if candidate.resolve() not in [p.resolve() for p in license_files]:
                        license_files.append(candidate)

        unique_files: list[Path] = []
        seen = set()
        for p in license_files:
            rp = p.resolve()
            if rp not in seen:
                seen.add(rp)
                unique_files.append(p)

        if not unique_files:
            missing.append(f"{name} {version} (license text files not found)")
            continue

        used_files_total += len(unique_files)
        body = []
        for path in unique_files:
            rel = path.name
            body.append(f"--- File: {rel} ---\n" + path.read_text(encoding="utf-8", errors="replace").strip())
        expr = pkg.get("license") or "See bundled license text"
        header = (
            "=" * 80 + "\n"
            f"Crate: {name} {version}\n"
            f"SPDX / License expression: {expr}\n"
            + "=" * 80
        )
        sections.append(header + "\n\n" + "\n\n".join(body) + "\n")

    if missing:
        raise SystemExit("Missing license texts for packages:\n  " + "\n  ".join(missing))

    out = Path(args.output)
    out.parent.mkdir(parents=True, exist_ok=True)
    header = (
        "Third-Party Licenses for BH-V3 (macOS)\n"
        "======================================\n\n"
        f"Generated for Rust target(s): {', '.join(targets)}\n"
        f"Non-dev external packages: {len(sections)} (license/notice files included: {used_files_total})\n"
        "Workspace crates are distributed under the project's Apache License 2.0 (see LICENSE).\n"
        "Where a crate declares a choice such as MIT OR Apache-2.0, all shipped license texts are\n"
        "included below so recipients have every applicable copyright and permission notice.\n\n"
    )
    out.write_text(header + "\n\n".join(sections) + "\n", encoding="utf-8")
    print(f"Wrote {out} with {len(sections)} external packages ({used_files_total} license/notice files)")


if __name__ == "__main__":
    main()
