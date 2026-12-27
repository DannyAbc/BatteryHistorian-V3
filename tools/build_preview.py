#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""BH-Restructure Windows 预览包打包脚本（纯标准库，无需第三方依赖）。

用途：把已编译好的 release `bhistorian.exe` 与 `bh-vendor-convert.exe` 组装成可直接发给试用同事的目录与 zip，
内含双击网页版脚本（`bh-web.bat`）、拖拽一键报告脚本（`bh-report.bat`）、中文说明（`README.txt`，UTF-8 BOM）、
`BUILD-INFO.json`（git HEAD／工作区脏状态／构建时间／二进制 SHA256）与 `SHA256SUMS.txt`。

用法：
    python -X utf8 tools/build_preview.py                # 先执行 cargo build --release 再打 zip
    python -X utf8 tools/build_preview.py --skip-build   # 复用已构建好的 release 二进制打 zip
    python -X utf8 tools/build_preview.py --tag preview-2026-12-27

依赖说明：目标二进制为 x86_64-pc-windows-gnu，PE 导入表只含 Windows 10/11 系统自带 DLL（KERNEL32/ntdll/ucrt/bcrypt 等），
无需随包捆绑 MinGW 运行库。压缩包内全部文件名使用 ASCII，避免任意解压工具中文文件名乱码。
"""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import zipfile

ROOT = Path(__file__).resolve().parent.parent
BH_DIR = ROOT / "bhistorian"

WEB_BAT = r"""@echo off
setlocal EnableExtensions
cd /d "%~dp0"
title BH-Restructure Web Server (close window or Ctrl+C to stop)
echo ============================================================
echo  BH-Restructure local web server (preview)
echo  A browser page should open automatically.
echo  If it does not, copy the full http://127.0.0.1:.../?t=... URL
echo  printed below into your browser.
echo.
echo  Port: 9999 by default. To use another port, run in cmd:
echo     bh-web.bat --port 9998
echo.
echo  Reports are saved under: %~dp0reports
echo  Keep this window OPEN while analyzing.
echo  Close this window (or press Ctrl+C) to stop the server.
echo ============================================================
echo.
"%~dp0bhistorian.exe" serve --port 9999 --out-dir "%~dp0reports" %*
set "RC=%ERRORLEVEL%"
echo.
echo Server stopped (exit code %RC%).
echo If it says port 9999 is already in use, run: bh-web.bat --port 9998
echo Press any key to close this window...
pause >nul
exit /b %RC%
"""

REPORT_BAT = r"""@echo off
setlocal EnableExtensions
cd /d "%~dp0"
title BH-Restructure One-click Report (CLI report)

if "%~1"=="" (
  echo Drag a bugreport file zip or txt onto bh-report.bat,
  echo or run in cmd:  bh-report.bat D:\path\bugreport-xxx.zip
  echo.
  set /p "INPUT=Bugreport path: "
) else (
  set "INPUT=%~1"
  shift
)

set "REST="
:collect_rest
if "%~1"=="" goto run_report
set "REST=%REST% "%~1""
shift
goto collect_rest

:run_report
set "INPUT=%INPUT:"=%"
if not exist "%INPUT%" (
  echo.
  echo ERROR: Input file or folder not found: %INPUT%
  echo Press any key to close this window...
  pause >nul
  exit /b 2
)

echo Running report pipeline for: %INPUT%
echo Output root: %~dp0bh-reports
echo.
"%~dp0bhistorian.exe" report --input "%INPUT%" --open %REST%
set "RC=%ERRORLEVEL%"
echo.
if "%RC%"=="0" (
  echo Report generated and opened in your default browser.
  echo Saved under: %~dp0bh-reports
) else (
  echo Report failed with exit code %RC%. See messages above.
)
echo Press any key to close this window...
pause >nul
exit /b %RC%
"""

README_TEMPLATE = r"""BH-Restructure 耗电分析预览版（Windows 10/11 x64）
====================================================

这是一份可以直接发给同事试用的预览版，无需安装 Rust、Python、Node 或 Visual C++ 运行库。
所有解析、转换与报告生成全部在你自己的电脑上完成，不会向任何外部服务器上传数据。
生成的 report.html 是自包含单文件（内嵌全部图表脚本与数据），拷给别人双击即可离线打开。

随包文档（本目录 docs/ 下，UTF-8 Markdown，可用浏览器/Typora/VSCode 打开）：
- docs/user-guide.md                   使用文档（三种入口操作步骤、参数、报告各页说明、常见问题）
- docs/supported-capabilities.md       支持能力与边界说明（支持什么、不支持什么、严格失败与降级边界）
- docs/vendor-extension-development.md 厂商扩展接口开发规范（给后续做厂商适配/扩展的开发同事）
- LICENSE / NOTICE                    Apache-2.0 许可证全文与第三方声明

一、三种用法（任选，默认都不需要填写文字参数）

【方式 1：网页版（推荐，类似 Battery Historian 的使用方式）】
1. 双击 bh-web.bat。
2. 会自动弹出浏览器上传页；若没弹出，复制黑窗口里打印的完整地址
   （形如 http://127.0.0.1:9999/?t=xxxxxxxx ，必须带 ?t= 令牌）粘贴到浏览器打开。
3. 把 bugreport .zip 或 .txt 文件拖进虚线框（或点「选择文件」），点击「开始分析」即可。
   - 上传页只需选文件；「自动识别并附加扩展电源数据」默认开启，取消勾选可关闭。
   - 外部功耗仪、内核跟踪、多快照差分与手动时区覆盖在网页端后续提供支持（上传页「更多数据叠加能力说明」里已如实标注）；
     当前这些能力可用下面的命令行 report 参数使用。
4. 分析开始后自动打开进度标签页，完成后自动显示报告。若浏览器拦截新标签页或内嵌浏览器同页跳转，
   分析都不会丢：原上传页任务列表和页面上的链接随时能打开报告。
5. 同一时刻只运行 1 个分析任务（并发提交会提示已有任务在运行，等它完成即可）。
6. 停止服务：关闭 bh-web.bat 控制台窗口（或按 Ctrl+C）。
7. 端口被占用时换端口：bh-web.bat --port 9998
   网页端中英文：页面右上角「中文 / EN」切换（默认中文）。

【方式 2：拖拽一键出报告（不常驻服务）】
- 把 bugreport 的 .zip 或 .txt 文件拖到 bh-report.bat 图标上。
- 跑完自动用默认浏览器打开报告，保存在本目录 bh-reports\<文件名>-<时间戳>\html\report.html。
- 不想自动弹出浏览器时，用命令行运行 bhistorian.exe report（不加 --open 默认不打开）。

【方式 3：命令行 CLI（供脚本与进阶叠加场景）】
在本目录打开 PowerShell 或 cmd：

  # 一步出报告（默认中文界面、默认不打开浏览器；--open 才打开）
  .\bhistorian.exe report --input D:\path\bugreport.zip --out D:\out\case1
  .\bhistorian.exe report --input D:\path\bugreport.zip --out D:\out\case1 --open

  # 外部功耗仪（纯文本日志，不支持 zip）/ 内核跟踪（两项须成对）
  .\bhistorian.exe report --input D:\path\bugreport.zip --out D:\out\pm1 --power-monitor-input D:\path\pm.txt
  .\bhistorian.exe report --input D:\path\bugreport.zip --out D:\out\kt1 --kernel-trace-input D:\path\trace --kernel-device <设备代号>

  # 多快照差分（可重复 --power-snapshot；自动把主输入作为第 1 份快照，总数须 >=2 且同次开机过身份门）
  .\bhistorian.exe report --input D:\path\boot1.zip --out D:\out\ms1 --power-snapshot D:\path\boot2.zip

  # 注意：命令行叠加外部功耗仪 / 内核跟踪时，文件格式或内容未通过校验会中止导出并返回错误（严格失败）；
  # 而扩展电源数据转换（下方说明）失败会自动降级出主报告，两者策略不同。

  # 两步原子流程（analyze 封存 case 后再 export；默认不加 --ui-v2 为冻结 v1 报告，加 --ui-v2 为增强 v2 报告）
  .\bhistorian.exe analyze --input D:\path\bugreport.zip --output D:\out\c1\case
  .\bhistorian.exe export --case D:\out\c1\case --format html --out D:\out\c1\html --ui-v2 --history-input D:\path\bugreport.zip

  # 查看帮助（共 29 个子命令）
  .\bhistorian.exe --help
  .\bhistorian.exe help report
  .\bhistorian.exe help serve

二、扩展电源数据（厂商私有电源日志）说明
- bh-vendor-convert.exe 与 bhistorian.exe 放在同一目录时，默认自动只读探测输入内容（按内容签名而非机型识别），
  命中已知格式才转换为契约 sidecar 并由工具按不可信数据严格校验后挂载扩展页签；未命中会自动跳过。
- 转换所需时区优先取 --timezone，其次取包内 getprop 的 persist.sys.timezone，不做静默默认时区猜测。
  --timezone 只用于厂商转换器；报告页面展示时区取日志时区设置。
- 若同一输入含多个同族数据文件而只解码了首个（例如多段同类日志），转换器会把未解码文件名写入转换警告，
  网页任务卡片「查看提示与说明」与 CLI report JSON 的 vendor_warnings 字段都会显示这些警告。
- 转换子进程有超时保护（probe 60 秒、convert 300 秒）与输出上限；超时或失败自动降级生成主报告。

三、报告界面速览（本轮预览更新）
- 顶部为整齐的标题与设备/系统/Build/报告时区/BatteryStats 格式网格（已去掉抓取时间、容器等杂项）。
- 默认中文，右下角固定「中文 / EN」可切换英文（Timeline 原始交互区与底部原始字段折叠区保留原文以守冻结契约）。
- 「耗电洞察」先给多段耗电概览图，下面每段卡片默认折叠，标题行显示顺序编号（与概览图 #k 对应）、时段与耗电概览；
  点击标题行展开曲线与归因，也可点「全部展开 / 全部收起」。其它模块的明细表/次级视图同样默认折叠，保留摘要可见。
- 「CPU 频率」里：应用频率驻留（CTF）是各应用在档位的累计运行时长（含统计时间段）；下方的 GCF 是 CPU 支持的频率档位清单
  （静态对照表，不是运行频率曲线，已简化为紧凑频率标签与可展开对照表）。
- 「唤醒与组播锁」里 AWL 左侧条形视图与右侧明细视图使用相同行高、字号与卡片尺寸逐行对齐（WMCT 两视图也已统一卡片与标题字号）。
- Summary 底部的原始区改名为「原始统计与计数明细」（即原始 metric 计数表、微秒时间窗口与契约版本号，不是「技术」评分）。

四、安全、隐私与边界提醒
- 网页服务默认只绑定 127.0.0.1（本机回环）；完整 URL 的 ?t= token 只在本机使用，不要贴到公网群。
- bugreport 与生成的 report.html 可能含设备标识、应用列表、粗略位置等敏感信息：转发报告前请按团队要求脱敏。
- 本工具给的是观测值、模型估算值与启发式规则事实比较，不直接做故障因果定性。详见 docs/supported-capabilities.md。

五、遇到问题请这样反馈
1. 命令行报错：复制窗口 stderr 的 ErrorObject JSON（含 code、message）与 exit code。
2. 网页任务失败：复制任务卡片上「失败」旁边的错误原因文字。
3. 数据疑问：记录报告顶部「设备 / Build / 报告时区」以及任务卡片（鼠标悬停该行可看到 SHA256 与 parse 状态）或 CLI 输出 JSON。
4. 版本与构建信息见 BUILD-INFO.json；包内文件哈希见 SHA256SUMS.txt；zip 完整性校验见同目录 .sha256 文件。

构建标签：{tag}
构建时间：{built_at}
主仓 git HEAD：{git_head}（工作区状态：{dirty_note}）
"""


def sha256_file(p: Path) -> str:
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def run_capture(args: list[str], cwd: Path | None = None) -> str:
    try:
        out = subprocess.run(args, cwd=str(cwd) if cwd else None, capture_output=True, text=True, encoding="utf-8", timeout=60)
        return out.stdout.strip() if out.returncode == 0 else ""
    except Exception:
        return ""


def main() -> int:
    ap = argparse.ArgumentParser(description="Build BH-Restructure Windows preview zip package.")
    ap.add_argument("--skip-build", action="store_true", help="skip cargo build --release and use existing binaries")
    ap.add_argument("--out-dir", default=str(ROOT / "target" / "preview-release"), help="output directory (default target/preview-release)")
    ap.add_argument("--tag", default="", help="package tag used in zip filename (default preview-<yyyymmdd>)")
    args = ap.parse_args()

    if sys.platform != "win32":
        print("ERROR: build_preview.py 目前面向 Windows 预览包（在 Windows 上构建 x86_64-pc-windows-gnu 二进制）。", file=sys.stderr)
        return 2

    tag = args.tag.strip() or ("preview-" + dt.datetime.now().strftime("%Y%m%d"))
    if not re.fullmatch(r"[A-Za-z0-9._-]+", tag):
        print(f"ERROR: --tag 只能包含字母数字和 ._-：{tag!r}", file=sys.stderr)
        return 64

    rel_dir = BH_DIR / "target" / "release"
    if not args.skip_build:
        print("[build] cargo build --release --bin bhistorian --bin bh-vendor-convert")
        subprocess.run(
            ["cargo", "build", "--release", "--bin", "bhistorian", "--bin", "bh-vendor-convert"],
            cwd=str(BH_DIR),
            check=True,
        )

    exe_cli = rel_dir / "bhistorian.exe"
    exe_vc = rel_dir / "bh-vendor-convert.exe"
    for p in (exe_cli, exe_vc):
        if not p.is_file():
            print(f"ERROR: release 二进制不存在：{p}（先去掉 --skip-build 让它构建）", file=sys.stderr)
            return 2

    out_root = Path(args.out_dir).resolve()
    pkg_root = out_root / f"bhistorian-{tag}"
    if pkg_root.exists():
        shutil.rmtree(pkg_root)
    pkg_root.mkdir(parents=True, exist_ok=True)

    shutil.copy2(exe_cli, pkg_root / "bhistorian.exe")
    shutil.copy2(exe_vc, pkg_root / "bh-vendor-convert.exe")
    for license_name in ("LICENSE", "NOTICE"):
        src_license = ROOT / license_name
        if src_license.is_file():
            shutil.copy2(src_license, pkg_root / license_name)
    (pkg_root / "bh-web.bat").write_bytes(WEB_BAT.replace("\n", "\r\n").encode("ascii"))
    (pkg_root / "bh-report.bat").write_bytes(REPORT_BAT.replace("\n", "\r\n").encode("ascii"))

    docs_out = pkg_root / "docs"
    docs_out.mkdir(parents=True, exist_ok=True)
    for doc_name in (
        "user-guide.md",
        "supported-capabilities.md",
        "vendor-extension-development.md",
    ):
        src_doc = ROOT / "docs" / doc_name
        if not src_doc.is_file():
            print(f"ERROR: 缺少预览包文档：{src_doc}", file=sys.stderr)
            sys.exit(2)
        shutil.copy2(src_doc, docs_out / doc_name)

    git_head = run_capture(["git", "rev-parse", "HEAD"], cwd=ROOT) or "unknown"
    git_status = run_capture(["git", "status", "--porcelain"], cwd=ROOT)
    dirty_note = "含未提交的工作区修改（预览构建）" if git_status else "干净"
    built_at = dt.datetime.now().strftime("%Y-%m-%d %H:%M:%S")
    rustc_ver = run_capture(["rustc", "--version"], cwd=BH_DIR) or "unknown"
    ver_out = run_capture([str(pkg_root / "bhistorian.exe"), "--version"]) or "bhistorian unknown"

    readme = README_TEMPLATE.format(tag=tag, built_at=built_at, git_head=git_head, dirty_note=dirty_note)
    (pkg_root / "README.txt").write_bytes(b"\xef\xbb\xbf" + readme.encode("utf-8"))

    build_info = {
        "package_tag": tag,
        "product_version_output": ver_out,
        "built_at_local": built_at,
        "platform": "Windows x86_64 (10/11)",
        "target_triple": "x86_64-pc-windows-gnu",
        "profile": "release",
        "rustc": rustc_ver,
        "git_head": git_head,
        "git_worktree_dirty": bool(git_status),
        "features": [
            "bhistorian serve clean step-grouped upload UI (zero text inputs, vendor-neutral copy, advanced overlays explicitly labeled coming-soon, zh/EN default zh)",
            "Power Insights drain cards collapsed by default (sequence #pill + time range + drain summary chips), expand/collapse all, overview click auto-expands target card; secondary module tables folded by default",
            "CPU Frequency: GCF simplified to supported-frequency-level chip list + collapsed index table (no slot/segment jargon, no big SVG); CTF plain-language statistics period",
            "AWL two views aligned with equal-height HTML tables (same font-size, 30px thead / 44px rows) + WMCT aligned cards",
            "Bilingual report (zh default, EN toggle via right-bottom dock; deterministic embedded dictionary + template rules; frozen Timeline & raw audit zones kept verbatim)",
            "Clean v2 top header (capture time & container removed), Summary raw section renamed to 原始统计与计数明细",
            "Vendor converter warnings read from convert-report.json (+ stdout compat) and shown in vendor_warnings; child timeout (60s/300s) and output caps",
            "Bundled docs/user-guide.md, docs/supported-capabilities.md, docs/vendor-extension-development.md",
            "Also includes: bhistorian report/serve, export --open opt-in, multi-segment overview chart, JSONL case store, standalone vendor-convert subprocess, multi-CSV warning",
        ],
        "binary_sha256": {
            "bhistorian.exe": sha256_file(pkg_root / "bhistorian.exe"),
            "bh-vendor-convert.exe": sha256_file(pkg_root / "bh-vendor-convert.exe"),
        },
    }
    (pkg_root / "BUILD-INFO.json").write_bytes(json.dumps(build_info, ensure_ascii=False, indent=2).encode("utf-8") + b"\n")

    all_files = sorted([f for f in pkg_root.rglob("*") if f.is_file()], key=lambda f: f.relative_to(pkg_root).as_posix())
    sum_lines = []
    for f in all_files:
        rel_posix = f.relative_to(pkg_root).as_posix()
        if rel_posix == "SHA256SUMS.txt":
            continue
        sum_lines.append(f"{sha256_file(f)}  {rel_posix}")
    (pkg_root / "SHA256SUMS.txt").write_bytes(("\n".join(sum_lines) + "\n").encode("ascii"))

    zip_path = out_root / f"bhistorian-{tag}-win-x64.zip"
    if zip_path.exists():
        zip_path.unlink()
    all_files = sorted([f for f in pkg_root.rglob("*") if f.is_file()], key=lambda f: f.relative_to(pkg_root).as_posix())
    with zipfile.ZipFile(zip_path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        for f in all_files:
            rel_posix = f.relative_to(pkg_root).as_posix()
            zf.write(f, arcname=f"bhistorian-preview/{rel_posix}")

    with zipfile.ZipFile(zip_path, "r") as zf:
        bad = zf.testzip()
        if bad is not None:
            raise RuntimeError(f"zip CRC test failed on {bad}")
        for name in zf.namelist():
            arc_sha = hashlib.sha256(zf.read(name)).hexdigest()
            local_rel = name.split("/", 1)[1]
            local_sha = sha256_file(pkg_root / local_rel)
            if arc_sha != local_sha:
                raise RuntimeError(f"zip member sha mismatch: {name}")

    zip_sha = sha256_file(zip_path)
    sha_sidecar = Path(str(zip_path) + ".sha256")
    sha_sidecar.write_text(f"{zip_sha}  {zip_path.name}\n", encoding="ascii")

    summary = {
        "ok": True,
        "package_dir": str(pkg_root),
        "zip_path": str(zip_path),
        "zip_bytes": zip_path.stat().st_size,
        "zip_sha256": zip_sha,
        "git_head": git_head,
        "git_worktree_dirty": bool(git_status),
        "files": sorted(f.relative_to(pkg_root).as_posix() for f in pkg_root.rglob("*") if f.is_file()),
        "product_version_output": ver_out,
    }
    print(json.dumps(summary, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
