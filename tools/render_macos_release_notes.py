#!/usr/bin/env python3
# Copyright 2026 CXL
# SPDX-License-Identifier: Apache-2.0
"""Render bilingual (English + Chinese) GitHub Release notes for BH-V3 macOS."""

from __future__ import annotations

import argparse
import hashlib
from pathlib import Path


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--repo", default="DannyAbc/BatteryHistorian-V3")
    parser.add_argument("--arch", choices=["arm64", "universal"], required=True)
    parser.add_argument("--asset-label", default="")
    parser.add_argument("--signing-mode", choices=["adhoc", "developer-id"], required=True)
    parser.add_argument("--notarized", choices=["true", "false"], required=True)
    parser.add_argument("--commit", default="")
    parser.add_argument("--dist-dir", required=True)
    parser.add_argument("--windows-release-url", default="https://github.com/DannyAbc/BatteryHistorian-V3/releases/tag/v0.1.0-preview")
    parser.add_argument("--out", required=True)
    args = parser.parse_args()

    dist = Path(args.dist_dir)
    notarized = args.notarized == "true"
    is_test = args.tag == "test-build"
    asset_label = args.asset_label or args.version
    arch_en = "Universal 2 (Apple Silicon arm64 + Intel x86_64)" if args.arch == "universal" else "Apple Silicon (arm64)"
    arch_zh = "Universal 2 通用二进制（Apple Silicon arm64 + Intel x86_64）" if args.arch == "universal" else "Apple Silicon (arm64)"

    assets = []
    for ext in ("dmg", "zip"):
        p = dist / f"BH-V3-{asset_label}-macos-{args.arch}.{ext}"
        if p.is_file():
            digest = hashlib.sha256(p.read_bytes()).hexdigest()
            assets.append((p.name, p.stat().st_size / (1024 * 1024), digest, ext))

    if not assets:
        raise SystemExit(f"No release archives found in {dist}")

    base_url = f"https://github.com/{args.repo}/releases/download/{args.tag}"
    rows = []
    for name, mb, digest, ext in assets:
        kind = "DMG installer / DMG 安装镜像" if ext == "dmg" else "ZIP archive / ZIP 压缩包"
        label = f"`{name}` (test artifact)" if is_test else f"[{name}]({base_url}/{name})"
        rows.append(f"| {label} | {kind} | {mb:.2f} MB |")
    asset_table = "| File / 文件 | Package / 类型 | Size / 大小 |\n|---|---|---|\n" + "\n".join(rows)
    checksums_url = f"{base_url}/SHA256SUMS.txt"
    win_label = args.asset_label or args.version
    win_zip = f"BH-V3-{win_label}-windows-x64.zip"
    win_zip_link = f"`{win_zip}` (test artifact)" if is_test else f"[{win_zip}]({base_url}/{win_zip})"
    win_sidecar_link = f"`{win_zip}.sha256`" if is_test else f"[{win_zip}.sha256]({base_url}/{win_zip}.sha256)"
    win_info_link = f"`BUILD-INFO-windows.json`" if is_test else f"[BUILD-INFO-windows.json]({base_url}/BUILD-INFO-windows.json)"
    win_sums_link = f"`SHA256SUMS-windows.txt`" if is_test else f"[SHA256SUMS-windows.txt]({base_url}/SHA256SUMS-windows.txt)"
    windows_assets = (
        "| File / 文件 | Package / 类型 |\n|---|---|\n"
        f"| {win_zip_link} | Windows 10/11 x64 desktop package / Windows 桌面版压缩包 |\n"
        f"| {win_sums_link} | Windows checksums / Windows 校验文件 |\n"
        f"| {win_info_link} | Build metadata / 构建信息 |\n"
        f"| {win_sidecar_link} | ZIP SHA256 sidecar / ZIP 校验文件 |\n"
    )

    if notarized:
        gatekeeper_en = (
            "**Code signing**: Signed with an Apple **Developer ID** certificate, **notarized by Apple**, and stapled. "
            "After moving the app to `Applications`, open it normally by double-clicking."
        )
        gatekeeper_zh = (
            "**签名状态**：本应用已使用 Apple **Developer ID** 证书签名，并通过 **Apple 公证**（已完成 staple）。"
            "移入 `Applications` 后正常双击即可打开。"
        )
    else:
        gatekeeper_en = (
            "**Code signing**: This is an **ad-hoc signed preview build** and has **not** been notarized by Apple. "
            "macOS Gatekeeper blocks first launch for apps downloaded from the internet. This is a macOS security policy, not a damaged binary.\n\n"
            "After moving `BH-V3.app` into `/Applications`, choose **one** method:\n\n"
            "1. **Terminal (recommended for this app, because it embeds CLI helper binaries)**: run the command below to remove the quarantine attribute recursively from the main app and all embedded executables, then open the app:\n\n"
            "   ```bash\n"
            "   xattr -dr com.apple.quarantine /Applications/BH-V3.app\n"
            "   ```\n\n"
            "2. **System Settings**: attempt to open the app once, then open **System Settings > Privacy & Security**, scroll to the Security section, and click **Open Anyway**."
        )
        gatekeeper_zh = (
            "**签名状态**：本预览版使用 **ad-hoc 签名**，**未经 Apple 公证**。通过浏览器下载后，macOS Gatekeeper 会在首次启动时拦截，这是系统针对未公证应用的默认安全策略，并非文件损坏。\n\n"
            "将 `BH-V3.app` 移入 `/Applications` 后，任选以下一种方式放行：\n\n"
            "1. **终端命令（推荐，因包内包含命令行子程序）**：下面命令会递归清除主程序及内嵌可执行文件的隔离属性，避免主程序放行后子程序再次被拦截。执行后即可正常打开：\n\n"
            "   ```bash\n"
            "   xattr -dr com.apple.quarantine /Applications/BH-V3.app\n"
            "   ```\n\n"
            "2. **系统设置**：先尝试打开一次应用，然后进入 **系统设置 → 隐私与安全性**，在「安全性」区域点击 **「仍要打开」**。"
        )

    notes = f"""# BH-V3 {args.tag} (macOS & Windows)

BH-V3 is a desktop build of the Android bugreport power and background-activity analyzer (native macOS app with AppKit shell + embedded WKWebView reports; Windows desktop launcher with Edge app window; bundled Rust CLI on both platforms). All analysis runs locally on your computer. Source archives are also available from GitHub's automatic `Source code (zip / tar.gz)` assets.

BH-V3 是面向 Android bugreport 功耗与后台行为分析工具的 macOS 原生桌面版本（AppKit 原生外壳 + 内嵌 WKWebView 报告视图 + 内置 Rust CLI）。全部分析均在本机离线完成。习惯阅读源码或自行编译的用户也可使用 GitHub 自动生成的 `Source code (zip / tar.gz)`。

- **Version / 版本**: `{args.version}` (tag `{args.tag}`)
- **Architecture / 架构**: {arch_en} / {arch_zh}
- **Minimum macOS / 最低系统版本**: macOS 12.0
- **Source commit**: `{args.commit or "see BUILD-INFO.json"}`

## Downloads / 下载二进制

### macOS (Universal 2)

{asset_table}

Checksums / 校验文件：[SHA256SUMS.txt]({checksums_url}) (or `shasum -a 256 -c SHA256SUMS.txt`)

### Windows (x64)

{windows_assets}

Windows package contains the `bh-desktop.exe` desktop launcher, `bhistorian.exe`, and `bh-vendor-convert.exe`. Unzip and run `bh-desktop.exe`; data is stored under `%LOCALAPPDATA%\\BH-V3`.
Windows 压缩包包含 `bh-desktop.exe` 桌面启动器、`bhistorian.exe` 与 `bh-vendor-convert.exe`。解压后双击 `bh-desktop.exe`；数据保存在 `%LOCALAPPDATA%\\BH-V3`。

---

## English

### Installation and first launch

1. **DMG (recommended)**: Open the `.dmg` and drag `BH-V3.app` onto the `Applications` shortcut.
2. **ZIP**: Extract the archive and move `BH-V3.app` into your `Applications` folder.

{gatekeeper_en}

### Features and scope of this desktop release

- Native desktop workflow: drag-and-drop bugreport `.zip` or `.txt`, stage-based progress, recent reports in the sidebar linked to the open report, duplicate-analysis prompt (open existing or analyze again), native HTML export, reveal in Finder, and open in browser.
- Reports include Power Insights, the Battery Historian-style Timeline (pan/zoom, overlays, `Restrict domain`, `Show bars`), AWL/FGS/Job/CPU panels, and the report's own `中文 / EN` language switch.
- Modern v36 checkin projection now feeds wakelock, foreground, CPU, wakeup-reason, and power-component records into structured analysis. Power estimates include component mappings, coverage audits, outlier warnings, corrected v2 hourly rates, and explicit observation-window semantics.
- History findings use chronological battery-level samples with charge-state and physical-rate guards, independent per-lock Ewl overlap attribution, coverage-gated vendor-current cross-checks, and case-persisted Job summaries for AI. Unknown vendor formats are reported as unsupported without fabricated decoding.
- Large declared bugreport ZIP entries use streaming checkin extraction while preserving source identity. Related commands expose a unified `--max-uncompressed-mb` budget; reports also support `--display-timezone`, and HTML exports include `bh-tables.json` for structured consumers.
- **Include vendor power data** is enabled by default in the GUI and passes `vendor=true`; probing, fallback, and conversion failures are recorded in job notes. **Attach Kernel Trace** remains **Coming soon** (disabled). Previously generated reports that contain a `Vendor` tab still open normally.
- **Full CLI preserved**: All **29 `bhistorian` subcommands** and existing invocation defaults remain supported. New optional flags cover rule thresholds, ZIP budgets, report display timezone, and bounded Job selection. The CLI `report` command auto-detects supported vendor power logs by default and supports Power Monitor, kernel trace, and multi-snapshot overlays:

  ```bash
  BH="/Applications/BH-V3.app/Contents/MacOS/bhistorian"
  "$BH" --help
  "$BH" report --input ~/Downloads/bugreport.zip --out ~/Desktop/bh-out --open
  "$BH" report --input bugreport.zip --out out-pm --power-monitor-input power_monitor.txt
  ```

### Data locations and lifecycle

- Reports: `~/Library/Application Support/BH-V3/reports` (new job folder names include a source slug; legacy folder names remain supported).
- Service log: `~/Library/Logs/BH-V3/serve.log`.
- Closing the main window leaves the local service available in the Dock (click the Dock icon to reopen). Pressing `Cmd+Q` quits the app and terminates its embedded `bhistorian serve` process.

### Other platforms, licenses, and privacy

- This release includes both **macOS** (Universal 2 app/DMG/ZIP) and **Windows 10/11 x64** (desktop launcher package) preview binaries built from the same source commit and version `{args.version}`.
- Licensed under **Apache License 2.0**. `LICENSE`, `NOTICE`, and collected `THIRD-PARTY-LICENSES.txt` are bundled inside the app (and alongside it in the DMG).
- Reports and raw bugreports may contain device models, package names, and wakelock names. All processing stays on your machine; review reports for sensitive data before sharing them.

---

## 中文

### 安装与首次运行

1. **DMG（推荐）**：双击挂载 `.dmg`，将 `BH-V3.app` 拖到旁边的 `Applications` 快捷方式中。
2. **ZIP**：解压后将 `BH-V3.app` 移入「应用程序」文件夹。

{gatekeeper_zh}

### 桌面版功能与首版边界

- 原生桌面流程：拖入或选择 bugreport `.zip` / `.txt`、分阶段进度显示、左侧最近分析与当前报告关联切换、同内容报告重复提示（可打开已有或仍然重算）、原生导出 HTML、在 Finder 中显示、在浏览器中打开。
- 报告包含耗电洞察、Battery Historian 风格 Timeline（缩放、Overlay、`Restrict domain`、`Show bars`）、AWL/FGS/Job/CPU 等面板，并保留报告自带的「中文 / EN」切换。
- 现代 v36 checkin 投影已把 wakelock、前台状态、CPU、唤醒原因和功耗组件接入结构化分析；功耗估算提供组件映射、覆盖率审计、异常值警告、修正后的 v2 小时率及明确的观测窗口语义。
- History 异常分析改用真实电平时序并增加充放电状态与物理速率门控，Ewl 按锁独立计算 Doze 重叠；厂商电流经覆盖率校验后交叉核对，Job 摘要默认桥接给 AI。未知厂商格式明确标记不支持，不做猜解。
- 带 main_entry 声明的大型 bugreport ZIP 使用流式 checkin 抽取并保持来源身份，相关命令统一提供 `--max-uncompressed-mb`；报告支持 `--display-timezone`，HTML 导出同时生成供结构化消费者使用的 `bh-tables.json`。
- 界面中的「附带厂商电源数据」默认开启并传递 `vendor=true`，探测、降级和转换失败原因写入任务 notes；「附加 Kernel Trace」仍标记为 **后续支持**（禁用态）。此前已生成且包含 `Vendor` 页签的报告仍可正常打开。
- **CLI 能力完整保留**：全部 **29 个 `bhistorian` 子命令**及既有调用方式继续受支持，并新增规则阈值、ZIP 预算、报告展示时区和 Job 数量限制等可选参数。CLI `report` 默认探测支持的厂商电源数据，外部功耗仪、内核 Trace、多快照差分等参数照常可用：

  ```bash
  BH="/Applications/BH-V3.app/Contents/MacOS/bhistorian"
  "$BH" --help
  "$BH" report --input ~/Downloads/bugreport.zip --out ~/Desktop/bh-out --open
  "$BH" report --input bugreport.zip --out out-pm --power-monitor-input power_monitor.txt
  ```

### 数据位置与进程生命周期

- 报告目录：`~/Library/Application Support/BH-V3/reports`（新任务目录名包含日志主体 slug，同时兼容旧格式目录）。
- 服务日志：`~/Library/Logs/BH-V3/serve.log`。
- 关闭主窗口会让本地服务继续留在 Dock，点击 Dock 图标可重新打开窗口；按 `Cmd+Q` 退出应用会同时终止内置 `bhistorian serve` 子进程。

### 其他平台、许可证与隐私

- 本 Release 同时提供 **macOS**（Universal 2 应用/DMG/ZIP）与 **Windows 10/11 x64**（桌面启动器压缩包）预览二进制，两者来自同一源码提交、版本号均为 `{args.version}`。
- 项目采用 **Apache License 2.0**。App 内部（及 DMG 外层）附带 `LICENSE`、`NOTICE` 和收集好的 `THIRD-PARTY-LICENSES.txt`。
- 报告和原始 bugreport 可能包含设备型号、包名、唤醒锁名称等信息。所有处理均在你的电脑上离线完成，对外分享报告前请自行确认是否需要脱敏。
"""
    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(notes, encoding="utf-8")
    print(f"Wrote bilingual release notes: {out}")


if __name__ == "__main__":
    main()
