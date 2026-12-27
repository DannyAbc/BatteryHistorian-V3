# BH-Restructure（bhistorian）

Android Battery Historian 兼容电池与后台行为分析工具的 Rust 实现，并在此基础上提供更现代的报告界面与厂商扩展数据接口。

- **输入**：Android `bugreport` 压缩包（`.zip`）、主文本文件（`.txt`）或解包目录；可选叠加外部功耗仪日志、内核跟踪、多快照差分与厂商私有电源数据 sidecar。
- **输出**：离线自包含单文件 HTML 报告（内嵌全部样式、脚本、图表与数据，现代浏览器双击即可离线查看，不访问外部网络）。
- **隐私**：解析、转换、封存与报告生成全部在本机完成，不向任何外部服务器上传日志。生成的报告和原始 bugreport 可能含设备标识、应用包名等信息，对外转发前请自行确认脱敏要求。
- **许可证**：Apache License 2.0（见 [LICENSE](LICENSE) 与第三方声明 [NOTICE](NOTICE)）。

## 预编译版本下载

- 当前发布的预编译二进制**仅提供 Windows 10 / 11 x64 版本**：在 GitHub Releases 下载标签 `v0.1.0-preview` 对应的 `bhistorian-v0.1.0-preview-win-x64.zip`（附 `.sha256` 校验文件）。解压即可运行，无需安装 Rust 或 VC++ 运行库。
- 压缩包内含：`bhistorian.exe`、`bh-vendor-convert.exe`（双击网页版 `bh-web.bat`、拖拽一键报告 `bh-report.bat`）、三份 `docs/` 文档、`LICENSE`、`NOTICE` 与 `SHA256SUMS.txt`。
- macOS / Linux 本次发布不提供预编译二进制，可按下方「从源码构建」自行编译。

## 界面与工具特点（华为 NOH-AN00 真机报告实测截图）

以下截图来自华为 NOH-AN00（Android 12 / BatteryStats v35）一次约 6 小时 48 分观测窗口的 v2 报告，展示本工具的主要特点：

1. **设备与电池状态一览，口径来源写清楚**：设备/ROM/电池/内存/存储分块展示；厂商 SOH 提示、系统健康状态码（`health`）与 BatteryStats 学习容量分开标注，估算值与实测值不混淆，异常偏低的学习容量直接写明原因提示而不当作容量结论。
   ![设备与电池信息](docs/images/01-summary-device-battery.png)
2. **多段放电时段自动拆解与一图总览**：按库仑计端点把一次日志拆成多个非充电放电时段（充电主导段默认折叠可勾选显示）；顶部一图按真实时间比例画出各段色条与编号 `#k`，下方卡片标题直接给出时段、掉电 mAh、SOC 变化、亮屏占比与观测质量徽标，默认折叠保持清爽。
   ![多段耗电概览与时段卡片](docs/images/02-power-overview.png)
3. **点开时段卡看曲线、归因与上下文证据**：展开单卡可见窗口累计掉电曲线（顶部红条标示亮屏区间）、窗口内应用活动排名（持锁时长/覆盖率/Job/唤醒/白名单）与「为什么耗电」上下文（锁名 Top5、唤醒原因 Top5、充电重叠与样本中位数间隔）。不把单快照累计 mAh 硬摊成时段 per-app mAh，口径不足时明确显示「—」。
   ![展开时段卡看归因](docs/images/03-power-card-expanded.png)
4. **类 Battery Historian 的互动时间轴**：提供 Battery History 泳道、Battery Level Overlay 曲线、横轴缩放/拖拽与 `Restrict domain` 预设、`Show bars` 开关、`Choose an application` 应用筛选与 Overlay 速率（RoC）视图；按报告时区固定显示，全时间域数据内嵌可离线查看。
   ![互动时间轴](docs/images/04-timeline.png)
5. **唤醒锁与多维行为面板对齐易读**：AWL 非零持锁时长 Top 10 采用同尺寸左侧条形卡与右侧明细表并排呈现，行高与字号对齐；另提供任务与 FGS、异常信号（启发式事实比较，明确标注非因果断言）、CPU 频率、能力与序列等面板。
   ![唤醒与组播锁面板](docs/images/05-awl.png)
6. **中英双语一键切换与离线自包含**：报告默认中文，右下角固定「中文 / EN」按钮即时切换界面文案（原始审计字段按契约保留原文）。单文件 HTML 内嵌全部脚本、样式与数据，无外部网络请求，拷到任意电脑双击即可离线查看。
   ![英文界面](docs/images/06-power-en.png)

## 仓库结构

- `bhistorian/`：Rust Cargo workspace。
  - `crates/bh-cli`：主程序二进制 `bhistorian`（含 `serve`、`report`、`analyze`、`export` 等子命令）。
  - `crates/bh-vendor-convert`：独立参考转换器二进制 `bh-vendor-convert`（将已知厂商私有电源日志转换为 `vendor-extension/v1` sidecar）。
  - `contracts/`：JSON Schema 接口契约（部分 schema 在编译期内嵌并计算 SHA-256 指纹，属于源码构建必需文件）。
- `docs/`：正式使用与开发文档。
- `tools/`：Windows 一键脚本（`bh-report.cmd` / `bh-report.ps1`）与 Windows 预览 zip 打包脚本（`build_preview.py`）。

> 编译产物目录 `target/` 与测试数据目录不进入本仓库；日常构建请执行 `cargo build --release`。

## 从源码构建

前置要求：**Rust ≥ 1.90**（通过 [rustup](https://rustup.rs/) 安装稳定版工具链即可）。

| 平台 | 构建环境要求 | 构建产物（位于 `bhistorian/target/release/`） |
|---|---|---|
| Windows 10/11 | 默认 MSVC 工具链需安装 Visual Studio Build Tools（C++ 桌面开发负载）；也可使用 `x86_64-pc-windows-gnu` | `bhistorian.exe`、`bh-vendor-convert.exe` |
| macOS | 安装 Xcode Command Line Tools：`xcode-select --install` | `bhistorian`、`bh-vendor-convert` |
| Linux | 安装 C 编译/链接工具链（如 Debian/Ubuntu：`sudo apt install build-essential`） | `bhistorian`、`bh-vendor-convert` |

构建命令（Windows / macOS / Linux 通用）：

```bash
cd bhistorian
cargo build --release --bin bhistorian --bin bh-vendor-convert
```

使用提示：
- 建议把 `bhistorian` 与 `bh-vendor-convert` 两个二进制放在**同一目录**运行：主程序会自动在同目录（及上一级目录）查找厂商转换器；也可通过环境变量 `BH_VENDOR_CONVERT=/path/to/bh-vendor-convert` 指定路径。缺少 `bh-vendor-convert` 不影响主报告，只是跳过厂商扩展数据转换。
- macOS 本机自行编译的二进制可直接运行；若把未签名的预编译二进制下载到 macOS 后被 Gatekeeper 拦截，可在确认来源可信后执行 `xattr -d com.apple.quarantine <二进制路径>`（或打包后执行 `codesign --force --sign - <二进制路径>` 做 ad-hoc 签名）。
- Windows 若使用 `x86_64-pc-windows-gnu` 且本机没有 MinGW gcc，需自行配置 GNU 链接器；普通用户推荐使用默认 MSVC 工具链直接 `cargo build --release`。

## 快速使用（三种入口）

以下示例在 Windows 下二进制名为 `bhistorian.exe`，macOS / Linux 下为 `./target/release/bhistorian`（或加入 PATH 后直接写 `bhistorian`）。

### 1. 本机网页服务 `serve`（类似 Battery Historian）

```bash
# 默认绑定 127.0.0.1:9999 并自动打开浏览器（macOS 用 open，Linux 桌面用 xdg-open）
bhistorian serve --port 9999
# 无桌面环境的 Linux 服务器或手动复制链接时加 --no-open
bhistorian serve --port 9999 --no-open
```

启动后浏览器会打开带 token 的上传页（URL 中的 `?t=...` 参数用于防止本机其它恶意网页调用服务，请勿泄露到公网）。拖入 bugreport `.zip` / `.txt` 点击开始分析即可，报告默认保存在当前目录 `./bh-web-reports`（可用 `--out-dir` 指定），可随时关闭终端窗口停止服务。

### 2. 一步报告 `report`

```bash
# 生成 <out>/case 与 <out>/html/report.html；默认不自动打开浏览器，加 --open 打开
bhistorian report --input <bugreport.zip|txt> --out <输出目录> --open

# 常用可选叠加参数：
#   --power-monitor-input <file>          外部功耗仪文本日志
#   --kernel-trace-input <file> --kernel-device <代号>   内核跟踪（两项须成对）
#   --power-snapshot <file>               多快照差分（可重复，至少再附 1 份同次开机快照）
#   --timezone <IANA时区>                 仅作用于厂商转换器
#   --no-vendor                           关闭厂商转换
```

### 3. 两步 `analyze` + `export`

```bash
# 先封存 case（可加 --vendor-extension <sidecar.json>）
bhistorian analyze --input <bugreport.zip|txt> --output <case目录>

# 导出报告：加 --ui-v2 导出 v2 增强报告；不加则为冻结的 v1 兼容 HTML
bhistorian export --case <case目录> --format html --out <html目录> --ui-v2 \
  --history-input <bugreport.zip|txt> --open
```

`--job-pairs-input <bugreport|checkin.txt|ZIP>`（`export --format html` 与 `ai-context --format json` 可选 read-time 参数）可附加 scheduled job 与完成记录配对摘要，不修改封存 case。`extract-records`、`job-pairs` 等更多子命令可运行 `bhistorian --help` 查看。

### Windows 便捷脚本

- 拖拽 `.zip` / `.txt` 到 `tools/bh-report.cmd` 图标，或在终端运行：`tools\bh-report.cmd <bugreport.zip> [输出目录] [-NoOpen]`。
- PowerShell：`powershell -ExecutionPolicy Bypass -File tools\bh-report.ps1 -InputPath <bugreport.zip> [-OutDir <dir>] [-Open]`（`.ps1` 默认不弹浏览器，`-Open` 才打开）。
- 生成 Windows 绿色预览 zip（含二进制、`bh-web.bat`、`bh-report.bat`、文档与 `LICENSE`/`NOTICE`）：

  ```bash
  python -X utf8 tools/build_preview.py
  ```

## 正式文档

- [使用文档（user-guide.md）](docs/user-guide.md)：三种入口操作步骤、参数表、报告各页说明与 FAQ。
- [支持能力与边界说明（supported-capabilities.md）](docs/supported-capabilities.md)：支持的输入与版本窗口、降级 vs 严格失败边界、各视图数据口径、网页安全模型与「不做什么」清单。
- [厂商扩展接口开发与约束规范（vendor-extension-development.md）](docs/vendor-extension-development.md)：`vendor-extension/v1` 字段/单位/原因码/预算规范、`vendor-input` 约束、参考转换器子进程协议与新增厂商解码器验收清单。

## 当前已知边界

- `records/v1` schema 仍为 draft；各指标族按登记版本窗口投影（现代核心族 `vers 35..=36`），未登记布局按受限安全降级写入 `capabilities`，不伪造 0。
- 支持 ZIP 容器中的主条目与 checkin 抽取（受条目数、解压大小与压缩比预算保护）。
- 外部功耗仪与 Kernel Trace 叠加在命令行采用严格校验：格式/设备/身份校验失败会中止导出（详见 `docs/supported-capabilities.md`）；网页端这三类叠加表单入口暂未开放。
- 厂商扩展数据走独立旁路 `vendor-extension.ndjson`，强制 `vendor_reported` 且 `calibrated=false`，不进入 `records.jsonl`。
- 冻结旧 BH `checkin-parse` 不能解析现代真实样本中的浮点 `gmcd` 字段，因此旧 BH 上游解析器对该字段的真实样本解析受限；本工具自身解析与报告链路正常。
