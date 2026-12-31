# BH-Restructure（bhistorian）

[English README](README.en.md)

BH-Restructure 是一款分析 Android `bugreport` 的电池与后台行为工具。它用 Rust 重新实现了 Battery Historian 的核心解析和时间轴体验，并针对 Android 12 及以上设备补上了新的耗电分析视角和后台指标。

所有解析和报告生成都在你自己的电脑上完成，不会把日志上传到任何服务器。分析结果是**一个自包含的 HTML 文件**：图表、脚本、样式和数据全部打包在里面，用现代浏览器双击就能打开，发给同事后不需要装任何环境。

- **许可证**：Apache License 2.0（见 [LICENSE](LICENSE) 和第三方声明 [NOTICE](NOTICE)）。
- **隐私提醒**：报告和原始 bugreport 一样，可能包含设备型号、包名、唤醒锁名称等信息。对外转发前请按团队要求确认是否需要脱敏。

## 工具特点

- **面向现代 Android，也保留 BH 经典视图**
  除了 Battery History 泳道、系统与应用统计等经典内容，还能解析 Android 12 及以后新增的聚合唤醒锁（AWL）、CPU 频率驻留（CTF）、前台服务（FGS）、WiFi 组播锁（WMCT）、Job 停止原因诊断（JBC）以及 Job 配对记录。主力适配 Android 12–16（checkin `vers` 35/36，这里的 `vers` 是 checkin 格式版本，不是系统 API 版本号）。

- **自动找出掉电时段，而不是只给一堆累计总数**
  根据库仑计读数把一次观测拆成若干段放电窗口，在一张概览图里按真实时间比例展示。点任意时段即可展开看掉电曲线、亮屏区间，以及这段时间里的持锁、Job、唤醒原因等线索。

- **实测、模型估算和厂商上报分开放**
  系统通过 `power_profile` 算出来的 per-app mAh 属于模型估算，库仑计端点差属于设备读数，厂商私有日志属于厂商自报——界面会明确标注它们的来源，不会混在一起相加，也不会把“自充电以来累计值”硬摊到半小时时段里。某段数据缺失时会直接说明原因，而不是填一个误导性的 `0`。

- **熟悉的 BH 互动时间轴**
  支持 Battery History 泳道、Battery Level 叠加曲线、滚轮/拖拽缩放、`Restrict domain` 时间范围预设、`Show bars` 开关、应用筛选（Choose an application）和 Overlay 变化速率（RoC）视图，时间统一按日志里的报告时区显示。

- **中英双语、离线自包含**
  报告默认中文，右下角有「中文 / EN」按钮可以随时切换。时间轴里的原始交互控件和原始字段名保留英文，方便对照源码和日志。

- **厂商私有电源数据可以单独附加展示**
  附带一个独立的小程序 `bh-vendor-convert`，会自动探测日志里有没有可识别的厂商电源数据（目前内置支持小米 MCA 充电私有归档格式）。识别成功就单独开一个 `Vendor` 页签展示曲线，识别不到或转换出错都不影响主报告；你也可以通过 `vendor-extension/v1` JSON 数据格式接入自己的厂商数据。

## 界面预览（华为 NOH-AN00 真机实测）

以下截图来自一份约 6 小时 48 分观测窗口的报告（Android 12 / BatteryStats v35）。

1. **Summary：设备与电池状态一览**
   设备、系统、电池、内存、存储集中展示；系统健康状态、厂商自报提示和 BatteryStats 学习容量分开标注，估算和实测不混在一起。
   ![设备与电池信息](docs/images/01-summary-device-battery.png)

2. **耗电洞察：多段放电时段一图总览**
   上方色条按时间比例画出各段放电窗口，编号 `#k` 和下方卡片一一对应。卡片标题直接给出时段、掉电 mAh、SOC 变化和亮屏占比，默认折叠，页面保持清爽。
   ![多段耗电概览与时段卡片](docs/images/02-power-overview.png)

3. **展开单段：看曲线、看归因、看上下文**
   展开后可以看到窗口累计掉电曲线（顶部红条为亮屏区间）、窗口内的应用活动排名，以及锁名 Top5、唤醒原因 Top5 等上下文证据。
   ![展开时段卡看归因](docs/images/03-power-card-expanded.png)

4. **Timeline：类 Battery Historian 互动时间轴**
   泳道、电量叠加、缩放拖拽、`Restrict domain` 预设、`Show bars`、应用选择和 Overlay 速率视图都可以离线使用。
   ![互动时间轴](docs/images/04-timeline.png)

5. **唤醒与组播锁等专项面板**
   AWL 持锁 Top 10 用条形图和明细表并排展示，另有任务与 FGS、异常信号、CPU 频率等面板。异常信号是固定阈值下的事实比对，用来提示排查方向，不直接下因果结论。
   ![唤醒与组播锁面板](docs/images/05-awl.png)

6. **一键切换英文界面**
   界面文案、按钮、表头和图表标签都会切到英文，方便国际团队沟通。
   ![英文界面](docs/images/06-power-en.png)

## 下载与运行

预编译版本面向 **Windows 10 / 11 x64**：在 GitHub Releases 页面下载 `v0.1.0-preview` 对应的 `bhistorian-v0.1.0-preview-win-x64.zip`（同目录附 `.sha256` 校验文件）。解压即可运行，不需要安装 Rust、Python、Node 或 VC++ 运行库。

压缩包里主要有：
- `bhistorian.exe`：主程序（包含网页服务、命令行分析和全部导出功能）
- `bh-vendor-convert.exe`：厂商电源数据转换小程序（建议和主程序放在同一目录）
- `bh-web.bat`：双击启动网页版
- `bh-report.bat`：把 bugreport 拖上去就能一键生成报告
- `README.txt`、`BUILD-INFO.json`、`SHA256SUMS.txt` 以及 `LICENSE`、`NOTICE`

macOS 用户可以从源码构建原生桌面 App `BH-V3.app`（见下文「方式四」与「macOS」构建小节）；Linux 用户直接源码编译后复用本机网页服务（`serve`）。

## 使用方式

### 方式一：本机网页版（最省心）

Windows 解压后直接双击 `bh-web.bat`；也可以在任何平台上用命令启动：

```bash
bhistorian serve --port 9999
# Linux 服务器等无桌面环境可加 --no-open，手动复制链接到浏览器
bhistorian serve --port 9999 --no-open
```

- 浏览器会自动打开上传页。如果没弹出来，把终端里打印的完整地址（包含 `?t=...` 参数）复制到浏览器打开。这个 token 用来防止本机其它恶意网页偷偷调用服务，不要外传。
- 把 bugreport 的 `.zip` 或 `.txt` 文件拖进去，点「开始分析」。页面不需要手动填机型或时区，会自动从日志读取。
- 分析开始后会出现进度页，完成后自动跳转到报告；报告同时会保存在磁盘上，关掉服务后依然能打开。
- 想换端口（比如 9999 被占用）可以加 `--port 9998`。停止服务直接关闭终端窗口或按 `Ctrl+C`。
- 网页版专注于“选文件 → 出报告”。外部功耗仪、内核 Trace、多快照叠加请用下面的命令行 `report`。

### 方式二：拖拽一键出报告（Windows）

把 `.zip` 或 `.txt` 直接拖到 `bh-report.bat`（源码仓库里则是 `tools/bh-report.cmd`）图标上，跑完后会自动用默认浏览器打开报告。报告和中间解析结果默认保存在脚本旁的 `bh-reports\<文件名>-<时间戳>\` 下。

### 方式三：命令行（适合脚本、批处理和叠加外部数据）

```bash
# 一步生成增强报告；默认不自动弹浏览器，加 --open 才打开
bhistorian report --input /path/to/bugreport.zip --out /path/to/out --open

# 叠加 Monsoon 外部功耗仪日志（纯文本格式，不支持 zip）
bhistorian report --input bugreport.zip --out out-pm --power-monitor-input power_monitor.txt

# 叠加内核跟踪（trace 文件和设备代号必须一起给）
bhistorian report --input bugreport.zip --out out-kt \
  --kernel-trace-input trace --kernel-device hammerhead

# 多快照差分：主输入算第 1 份，额外再传至少 1 份同设备、同一次开机的快照
bhistorian report --input boot1.zip --out out-multi --power-snapshot boot2.zip

# 查看所有子命令（共 29 个）和某个子命令的详细参数
bhistorian --help
bhistorian help report
```

几个实用说明：
- `--input` 除了 zip 和 txt，在 `report` / `analyze` 里也支持传入已解包的目录。
- 外部功耗仪、内核 Trace 和多快照会做严格的格式、设备与身份检查。如果文件不匹配或解析失败，这次导出会直接报错中止，不会悄悄丢掉叠加数据假装成功。
- 不想保留中间结果、只想换个参数反复导出时，可以用两步法 `analyze` + `export`：先把日志封存成只读 case，再多次导出 HTML 或 NDJSON。加 `--ui-v2` 导出增强界面，不加则导出冻结的经典 BH 风格报告：

  ```bash
  bhistorian analyze --input bugreport.zip --output ./case1
  bhistorian export --case ./case1 --format html --out ./html1 \
    --ui-v2 --history-input bugreport.zip --open
  ```

- 除了出 HTML，CLI 还提供记录查询（`query`）、完整性校验（`validate`）、证据反查（`evidence`）、两个 case 差分（`diff`）、单快照耗电排名（`power-use`）、多快照耗电差分（`power-window`）以及供 AI 工具读取的精简上下文包（`ai-context`）等子命令。
- 注意 `report` / `export` 上的 `--timezone` 只传给厂商数据转换器；`report` 及 v2 `export` 可用 `--display-timezone` 独立指定报告展示时区，缺省仍取日志时区（取不到时区会明确标注按 UTC 显示）。

### 方式四：macOS 原生桌面 App（BH-V3）

macOS 桌面版使用原生 AppKit 窗口、左侧最近分析列表、原生拖放首页与进度页承载分析流程，报告在窗口内嵌的 WKWebView 中渲染；报告内容和自包含离线 HTML 导出与 Windows v2 报告一致。

- 构建产物为 `dist/macos/BH-V3.app`（构建命令见下文「macOS」小节），双击即可运行，不需要终端或完整 Xcode 环境。
- 原生界面聚焦主 bugreport `.zip` / `.txt` 分析。「附带厂商电源数据」开关默认开启并会真实传递 `vendor=true`，探测、降级或失败原因写入任务 notes；「附加 Kernel Trace」当前仍标记为**后续支持**（禁用态）。此前已生成的厂商报告页签不受影响。功耗仪和多快照同样不开放 GUI 入口。
- 左侧「最近分析」与具体报告一一对应：点击行会在窗口中打开该报告（蓝色高亮表示当前查看项），窗口副标题显示对应的任务目录 ID；`＋新建分析` 回到新建页，右键支持在新窗口打开、在 Finder 中显示和删除报告副本。侧栏历史在重启 App 后从磁盘恢复。
- **重复分析提示**：开始新分析前会流式计算主文件 SHA256，若磁盘中仍存在内容相同的已完成报告，会弹出「打开已有报告 / 仍然重新分析 / 取消」确认框；同一文件允许重复分析。被删除（侧栏删除或目录移除）且已无其他同内容副本的报告不会再触发提示。未完成的失败任务不算已有报告。
- **任务目录命名**：`serve` 新建任务目录采用 `job-<毫秒>-<6位序号>-<日志slug>`（如 `job-1798473957123-804205-NOH_AN00_sample`），直接关联原始文件名，方便在 Finder 和终端中分辨；旧的 `job-<毫秒>-<序号>` 目录继续兼容可访问。Windows 网页服务 `serve` 同步使用这一更可读的目录命名，网页交互不变。
- 报告页工具栏支持「导出报告…」（也可直接用页面内下载链接）、「在 Finder 中显示」和「在浏览器中打开」。外壳界面跟随系统语言（中文 / 英文），报告内部保留自带的「中文 / EN」切换。
- 报告保存在 `~/Library/Application Support/BH-V3/reports`，运行日志在 `~/Library/Logs/BH-V3/serve.log`。关闭主窗口时服务保留在 Dock 中，点击 Dock 图标可重新打开；按 `Cmd+Q` 退出 App 会同时停止内置的 `bhistorian serve` 子进程。

### 方式五：Windows 桌面启动器（可选，参考 macOS 外壳）

Windows 除 `bh-web.bat` / `bh-report.bat` 外，还提供可选桌面启动器 `bh-desktop.exe`（源码在 `windows/launcher/`）：它启动同目录的 `bhistorian serve --port 0 --no-open`，再用 Edge 应用窗口（`--app`，无地址栏）打开共享的 `/app` 工作台页面，布局与 macOS 外壳一致：左侧「最近分析」列表（重启后从磁盘恢复）、拖放/选择文件首页（`开始分析`、附带厂商电源数据、Kernel Trace 标为后续支持）、三步进度页，以及内嵌在窗口里的报告；同文件重复分析同样会弹出「打开已有报告 / 仍然重新分析 / 取消」。关闭窗口会停止本地服务，数据在 `%LOCALAPPDATA%\BH-V3`（报告 `reports\`、日志 `logs\serve.log`）。启动器只调用现有接口，`bhistorian` CLI 与浏览器网页版入口保持不变。

**CLI 完全保留**：GUI 不会替换或包装 `bhistorian` 二进制。除 App 内置二进制外，打包脚本还会输出一套可直接在终端使用的完整 CLI：

```bash
CLI=dist/macos/cli/bhistorian
"$CLI" --help

# GUI 首版未开放的外部功耗仪、多快照差分等参数在 CLI 中照常可用
"$CLI" report --input bugreport.zip --out out-pm --power-monitor-input power_monitor.txt
"$CLI" report --input boot1.zip --out out-multi --power-snapshot boot2.zip
```

## 从源码构建（含 macOS）

只需要 **Rust 1.90 或更高版本**（推荐用 [rustup](https://rustup.rs/) 安装）和系统自带编译/链接工具。依赖都是纯 Rust crate，不依赖 OpenSSL、DuckDB 或 C++ 库。

### macOS（Apple Silicon 和 Intel 都可以）

1. 安装命令行编译工具（用来提供系统链接器）：

   ```bash
   xcode-select --install
   ```

2. 安装并初始化 rustup（如果还没装）：

   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   source "$HOME/.cargo/env"
   rustc --version   # 确认 >= 1.90
   ```

3. 克隆仓库并编译：

   ```bash
   git clone https://github.com/DannyAbc/BatteryHistorian-V3.git
   cd BatteryHistorian-V3/bhistorian
   cargo build --release --bin bhistorian --bin bh-vendor-convert
   ```

4. 编译产物在 `bhistorian/target/release/` 下：
   - `bhistorian`：主程序，可以直接运行，本机编译的可执行文件不会被 Gatekeeper 拦截。
   - `bh-vendor-convert`：建议和主程序放在同一目录（cargo 默认就是这样），主程序会自动在同目录找到它。

   试一下：

   ```bash
   ./target/release/bhistorian report --input ~/Downloads/bugreport.zip --out ~/Desktop/bh-out --open
   # 或启动网页版
   ./target/release/bhistorian serve --port 9999
   ```

> 说明：macOS 默认目标不依赖任何特殊链接器配置。如果你从 GitHub 网页点了 "Download ZIP"，解压后同样进入其中的 `bhistorian/` 目录执行上面的 `cargo build` 即可。

#### 构建 BH-V3.app 桌面版（不需要完整 Xcode）

只需要 **Xcode Command Line Tools**（提供 `swiftc`、macOS SDK、`codesign`、`lipo` 等）和 **Rust ≥ 1.90**，不需要下载完整 Xcode。在仓库根目录执行：

```bash
bash tools/build_macos_app.sh
```

默认构建脚本会编译 Rust release 二进制和 Swift 外壳，并输出：

- `dist/macos/BH-V3.app`：Apple Silicon（或当前主机架构）的 macOS 桌面 App，默认做本机 ad-hoc 签名并校验通过。
- `dist/macos/cli/`：与 App 内一致的 `bhistorian` 与 `bh-vendor-convert` 独立 CLI（两者放在同目录，终端直接可用全部子命令）。
- `dist/macos/BH-V3-<版本>-macos-<架构>.zip`（App 压缩包）、`SHA256SUMS.txt` 和 `BUILD-INFO.json`。
- 加 `--dmg` 还会生成带 `Applications` 拖拽快捷方式、中英双语文档 `README-macOS.txt` 以及 `LICENSE`/`NOTICE`/`THIRD-PARTY-LICENSES.txt` 的 DMG 安装镜像。

#### 通过 GitHub Actions 构建与发布 macOS 包

仓库工作流为 `.github/workflows/release-macos.yml`，在 GitHub 托管的 `macos-15`（Apple Silicon arm64）runner 上原生与交叉编译 **universal2（arm64 + x86_64）** 包，只使用 GitHub 自动注入的 `GITHUB_TOKEN`，不需要把个人 Access Token 发给任何人或写入仓库。

- **触发方式**：可手动 `workflow_dispatch`；推送匹配 `v*-preview` 的 tag 也会触发预览发布。普通分支 push 不触发，避免云端 Mac runner 队列积压；两种发布方式都校验 tag commit 已合入 `main`。
- **测试构建（不碰 Releases）**：在 GitHub 网页 `Actions → Release macOS (BH-V3) → Run workflow` 保持 `publish=false`（默认），可用 `source_ref` 指定分支（默认 `develop`）。生成 universal2 DMG/ZIP、校验文件和冒烟测试后只上传到该次运行的 Artifacts，不修改任何 GitHub Release。
- **正式发布（要求 tag 已推送且 commit 已合入 `main`）**：在 Actions 页面手动运行时设 `publish=true` 并填入已存在的 `tag`（例如 `v0.2.0-preview`）。
  - 工作流会校验 tag 对应提交确实在 `origin/main` 历史中、跑 `cargo test -p bh-cli` 和真实合成日志报告冒烟，然后把 universal2 的 `.dmg`、`.zip`、`SHA256SUMS.txt`、`BUILD-INFO.json` 上传/更新到该 tag 对应的 GitHub Release（tag 名含 `-` 时自动标记为 prerelease），并自动生成带下载链接的 Release Notes。
  - 仅 macOS 资产发布不会改变 `v0.1.0-preview` 的旧 Windows 二进制；生成的说明里会给 Windows 用户附上旧预览版链接。
- **签名模式自动切换**：
  - 未配置签名 secrets：输出 ad-hoc 签名的预览二进制，双语文档 `README-macOS.txt`（DMG 内）与双语 Release Notes 都会分别给出 `Open Anyway`（「仍要打开」）和针对整个 `.app` 递归的 `xattr -dr com.apple.quarantine` 放行指引。
  - 已配置完整 5 个 secrets：自动导入临时钥匙串做 Developer ID 签名，并用 App Store Connect API Key 完成公证和 staple（测试与正式模式均生效）。secrets 名称：
    - `MACOS_DEVELOPER_ID_CERT_P12_BASE64`（Developer ID `.p12` 证书的 base64）
    - `MACOS_DEVELOPER_ID_CERT_PASSWORD`（导出 p12 时的密码）
    - `APPSTORE_API_KEY_P8_BASE64`（App Store Connect API 私钥 `.p8` 文件的 base64）
    - `APPSTORE_API_KEY_ID`（Key ID）
    - `APPSTORE_API_ISSUER`（Issuer ID）
    这 5 个 secrets 必须全配或全不配（在 GitHub 网页 Settings → Secrets and variables → Actions 录入），漏配会明确报错，不会悄悄降级成未签名包。
- **云端 Mac runner 容量不足时的本机干净发布备选**：从已合并进 `main` 的 tag commit 用 `git archive` 导出到全新目录，执行 `BHV3_GIT_COMMIT=<sha> BHV3_RELEASE_TAG=<tag> BHV3_ARCHIVE_LABEL=<label> bash tools/build_macos_app.sh --universal --dmg` 并用 `tools/render_macos_release_notes.py` 生成说明。上传时 Token 先用 `security add-generic-password -U -s <服务名> -a <账号> -w`（`-w` 在最后触发隐藏输入）存入 macOS 钥匙串，再调用 `tools/github_release.py --keychain-service <服务名> ...` 上传，严禁把 Token 发到聊天或命令行参数里。

常用参数：

```bash
# 已编译过 Rust，只改 Swift 外壳时加快重打包
bash tools/build_macos_app.sh --skip-rust-build

# Intel Mac 单架构（交叉编译需先 rustup target add x86_64-apple-darwin）
bash tools/build_macos_app.sh --arch x86_64

# arm64 + x86_64 通用包（脚本会检查 Rust target，不会自动下载缺失组件）
rustup target add x86_64-apple-darwin
bash tools/build_macos_app.sh --universal

# 正式 Developer ID 签名 + 公证 + staple（需本机已配置证书与 notarytool keychain profile）
bash tools/build_macos_app.sh \
  --identity "Developer ID Application: Your Name (TEAMID)" \
  --notarize-profile "your-notary-profile"
```

> 本机 ad-hoc 签名的包发给别人下载时，对方的 Gatekeeper 仍可能拦截；对外正式分发请使用 Developer ID 证书与公证参数，或自行为 zip/DMG 签名公证。`notarytool` 与 `stapler` 在命令行工具链中已提供。

#### 跨平台开发约定

平台差异使用平行目录区分（macOS 原生壳在 `macos/`，Windows 可选桌面启动器在 `windows/launcher/`，共享 Rust 核心在 `bhistorian/`，Windows 现有脚本与网页入口保持不变，Linux 复用 `serve`）。Git 只使用 `main`（稳定发版）和 `develop`（日常开发）两个分支，日常开发直接在 `develop` 上进行，未经明确要求不创建 `feat/*`、`fix/*` 或平台分支；发版时从 `develop` 合入 `main` 并在 `main` 上打 tag。完整规则（包括 CLI 契约、许可证与发布安全约束）写在根目录 [`AGENTS.md`](AGENTS.md)，AI 编程助手与贡献者都必须遵守。

### Windows 源码构建

- 推荐 MSVC 工具链：安装 Visual Studio Build Tools 的「使用 C++ 的桌面开发」负载，然后执行同样的 `cargo build --release --bin bhistorian --bin bh-vendor-convert` 命令（默认产物是 `.exe`）。
- 也可以使用 `x86_64-pc-windows-gnu` 目标；仓库的 `.cargo/config.toml` 为该目标配置了 `zigcc.exe` 链接器，使用前请按本机环境调整，或者删除该配置文件改用 MSVC。
- 源码目录下还有 `tools/bh-report.cmd` 和 `tools/bh-report.ps1` 两个便捷脚本。
- 桌面启动器打包：`powershell -ExecutionPolicy Bypass -File tools/build_windows_desktop.ps1`，产物在 `dist/windows/BH-V3/`（`bh-desktop.exe`、`bhistorian.exe`、`bh-vendor-convert.exe`）及同名 zip。

### Linux 源码构建

安装基础 C 编译/链接工具（例如 Debian/Ubuntu 上 `sudo apt install build-essential`）后，进入 `bhistorian/` 执行同样的 `cargo build --release --bin bhistorian --bin bh-vendor-convert` 命令即可。无桌面环境时启动网页版加 `--no-open`。

## 使用时需要知道的边界

- **主力适配区间是 Android 12 及以上（checkin `vers` 35/36）**。部分传统 checkin 投影兼容 `vers` 11–21；`vers` 22–34 和部分现代页签会自动隐藏不支持的模块，并在 Summary 和「能力与序列」页里写明原因。`vers` 37 及以上目前按受限模式降级处理，不会硬猜字段位置。
- **per-app 耗电 mAh 是模型估算值**，不是实测值。没有多快照差分或时段内证据不足时，报告宁可显示「—」也不会编一个数字。
- **网页服务同一时刻只处理一个分析任务**，以保护本机内存和磁盘；正在分析时重复提交会提示已有任务运行中。
- **厂商扩展接口目前是 JSON 数据契约（`vendor-extension/v1`）**：外部转换程序按约定格式产出 JSON 后即可通过 `analyze --vendor-extension` 挂载；`report` 和 `serve` 则负责自动探测内置支持的数据格式。
