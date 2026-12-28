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

macOS 和 Linux 用户可以直接从源码编译，命令见下文。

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
- 注意 `report` / `export` 上的 `--timezone` 只传给厂商数据转换器；报告页面的时间显示始终以日志里的时区设置为准（取不到时区会明确标注按 UTC 显示）。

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

> 说明：仓库的 `.cargo/config.toml` 只针对 `x86_64-pc-windows-gnu` 配置了链接器，对 macOS 默认目标没有影响。如果你从 GitHub 网页点了 "Download ZIP"，解压后同样进入其中的 `bhistorian/` 目录执行上面的 `cargo build` 即可。

### Windows 源码构建

- 推荐 MSVC 工具链：安装 Visual Studio Build Tools 的「使用 C++ 的桌面开发」负载，然后执行同样的 `cargo build --release --bin bhistorian --bin bh-vendor-convert` 命令（默认产物是 `.exe`）。
- 也可以使用 `x86_64-pc-windows-gnu` 目标；仓库的 `.cargo/config.toml` 为该目标配置了 `zigcc.exe` 链接器，使用前请按本机环境调整，或者删除该配置文件改用 MSVC。
- 源码目录下还有 `tools/bh-report.cmd` 和 `tools/bh-report.ps1` 两个便捷脚本。

### Linux 源码构建

安装基础 C 编译/链接工具（例如 Debian/Ubuntu 上 `sudo apt install build-essential`）后，进入 `bhistorian/` 执行同样的 `cargo build --release --bin bhistorian --bin bh-vendor-convert` 命令即可。无桌面环境时启动网页版加 `--no-open`。

## 使用时需要知道的边界

- **主力适配区间是 Android 12 及以上（checkin `vers` 35/36）**。部分传统 checkin 投影兼容 `vers` 11–21；`vers` 22–34 和部分现代页签会自动隐藏不支持的模块，并在 Summary 和「能力与序列」页里写明原因。`vers` 37 及以上目前按受限模式降级处理，不会硬猜字段位置。
- **per-app 耗电 mAh 是模型估算值**，不是实测值。没有多快照差分或时段内证据不足时，报告宁可显示「—」也不会编一个数字。
- **网页服务同一时刻只处理一个分析任务**，以保护本机内存和磁盘；正在分析时重复提交会提示已有任务运行中。
- **厂商扩展接口目前是 JSON 数据契约（`vendor-extension/v1`）**：外部转换程序按约定格式产出 JSON 后即可通过 `analyze --vendor-extension` 挂载；`report` 和 `serve` 则负责自动探测内置支持的数据格式。
