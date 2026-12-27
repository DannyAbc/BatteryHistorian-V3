# BH-Restructure 使用文档（v1 预览版）

适用对象：使用本工具分析 Android `bugreport` 电池与后台行为的同学（测试、研发、系统/功耗分析人员）。
本文对应预览包形态（Windows 10/11 x64）；也适用于从源码构建后使用 `bhistorian` CLI 的场景。macOS / Linux 用户从源码构建后使用 `./target/release/bhistorian`（无 `.exe` 后缀），命令参数完全一致；`tools/` 下的 `.bat` / `.cmd` / `.ps1` 脚本面向 Windows，macOS / Linux 直接调用二进制即可。

## 1. 这个工具能做什么、怎么交付

- **输入**：Android `bugreport` 压缩包（`.zip`）、主文本文件（`.txt`）或已解包目录；可选叠加扩展电源数据、外部功耗仪日志、内核跟踪或多份同次开机快照（后三类按入口不同有边界，详见 [支持能力与边界说明](supported-capabilities.md)）。
- **输出**：一份**离线自包含单文件 HTML 报告**（`report.html`，默认使用 v2 增强界面）。内嵌全部图表、样式和交互脚本，拷给同事双击即可用 Chrome / Edge 等现代浏览器离线查看，无需启动服务、无需联网。
- **隐私**：所有解析、转换和报告生成全部在本机完成，不向任何外部服务器上传日志。
- **默认语言**：报告界面与网页上传页默认**中文**，页面内提供「中文 / EN」一键切换（见 §5.1）。

### 预览压缩包内容清单

解压后顶层目录为 `bhistorian-preview/`，包含：

| 文件 / 目录 | 用途 |
|---|---|
| `bhistorian.exe` | 主程序（CLI 全部子命令 + 本机网页服务 `serve` + 一步报告 `report`）。免安装 Visual C++ 运行库，Windows 10/11 直接运行。 |
| `bh-vendor-convert.exe` | 契约外参考转换器（独立子进程）。把输入中可识别的私有电源数据转换为 `vendor-extension/v1` sidecar。删掉它不影响主报告，只是不再附加扩展电源数据。 |
| `bh-web.bat` | 双击启动本机网页服务（默认 `127.0.0.1:9999`）并自动打开浏览器上传页。 |
| `bh-report.bat` | 拖拽 `.zip` / `.txt` 文件到图标上一键生成报告，并自动在默认浏览器打开。 |
| `README.txt` | 快速上手说明（UTF-8 编码，Windows 记事本可直接打开）。 |
| `BUILD-INFO.json` | 构建标签、构建时间、git HEAD、二进制 SHA-256、包含的功能清单。 |
| `SHA256SUMS.txt` | 包内各文件的 SHA-256 校验值（含 `docs/` 下文档）。 |
| `docs/user-guide.md` | 本文（使用文档）。 |
| `docs/supported-capabilities.md` | 支持能力与边界说明（支持什么、不支持什么、什么情况下降级或严格失败）。 |
| `docs/vendor-extension-development.md` | 厂商扩展接口开发规范（给需要做厂商数据适配或二次开发的工程师）。 |
| `LICENSE`、`NOTICE` | Apache-2.0 许可证全文与第三方版权声明。 |

> 压缩包本身的 SHA-256 在同目录的 `*.zip.sha256` 文件中，可用于确认下载完整。

---

## 2. 方式一：本机网页版（推荐日常试用，类似 Battery Historian）

适合不想敲命令、希望像 BH 网页端一样选文件点按钮的使用方式。

### 2.1 启动与上传步骤

1. 双击 `bh-web.bat`。
   - 会出现一个黑色控制台窗口，显示服务地址和日志提示。**分析期间请保持该窗口打开**。
   - 浏览器会自动打开上传页。若没有自动弹出，复制控制台里形如
     `http://127.0.0.1:9999/?t=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx` 的完整地址到浏览器打开。
   - **注意 `?t=` 后面的令牌参数**：这是防止你电脑上其它恶意网页偷偷调用本服务或读取报告的保护。首次用带 `?t=` 的地址打开后，服务会种下本机 Cookie（`HttpOnly; SameSite=Strict`），之后在本页面内跳转和刷新不用再手动带 `?t=`。
2. **第 1 步「选择日志文件」**：
   - 把 bugreport `.zip` 或 `.txt` 文件拖进虚线框，或点击「选择文件」按钮选择本地文件。
   - 页面会显示已选文件名和大小（单文件上限默认 512 MiB）。不需要输入任何文字。
3. **第 2 步「确认选项并分析」**：
   - 默认只有一项勾选：「自动识别并附加扩展电源数据」（默认开启）。一般保持默认即可；若不希望尝试扩展转换可取消勾选。
   - 设备型号、系统版本、报告时区全部自动从日志读取，**用户不需要填写任何东西**。
   - 点击蓝色「开始分析」按钮。
4. **查看进度与报告**：
   - 任务在服务端创建成功后，会自动打开 `/watch/<任务号>` 进度页。
   - 在普通桌面 Chrome / Edge 中，进度页会开在**新的浏览器标签页**，分析完成后自动跳转到报告页；原上传页保留在后台。
   - 如果所用浏览器/内嵌浏览器拦截弹窗，或把新窗口转成当前标签页跳转：**任务已经在服务端运行，绝不会丢失**。上传页会显示绿色提示框和直达链接，原标签页下方的「最近任务与报告」列表也会实时刷新，随时可以点击「打开报告」。
5. **后续再分析其它包**：回到上传首页标签页选择新文件即可。若上一个任务还在运行，按钮会暂时置灰并提示「有任务正在分析中」，完成后自动恢复。
6. **停止服务**：关闭黑色控制台窗口（或在里面按 `Ctrl+C`）。已经生成的报告文件不受影响，仍可离线双击打开。

### 2.2 端口被占用或想换端口

- 换端口启动（例如换成 9998）：

  ```bat
  bh-web.bat --port 9998
  ```

- 直接用 CLI 启动网页服务时可用参数（`bhistorian serve --help` 可查完整说明）：

  | 参数 | 默认值 | 说明 |
  |---|---|---|
  | `--port <N>` | `9999` | 监听端口；`0` 表示由系统自动分配空闲端口。 |
  | `--bind <ip>` | `127.0.0.1` | 绑定地址。默认只监听本机回环。显式绑定非回环 IP 时服务端会在 stderr 打印醒目安全警告（局域网可达，风险自负）。 |
  | `--no-open` | 不加（自动开） | 启动后不自动打开浏览器上传页，只打印带 token 的地址。 |
  | `--out-dir <dir>` | `./bh-web-reports` | 上传临时文件、任务 case 与报告 HTML 的保存根目录。 |
  | `--max-upload-mb <N>` | `512` | 单个上传文件大小上限（MiB），范围 `1..=8192`。超限返回 HTTP 413。 |
  | `--keep <N>` | `20` | 自动清理时保留最近 N 个 `job-*` 任务目录；`0` 表示不自动清理。 |

### 2.3 网页端「高级/更多数据叠加」支持情况（如实说明）

预览版网页端**只把已经充分验证、零填写即可用好的能力放在表单上**，其余能力在「更多数据叠加能力说明（网页端后续提供支持）」折叠框中逐项标明「后续支持」及对应命令行用法：

| 原高级选项 | 网页端当前状态 | 当前可用途径 |
|---|---|---|
| Power Monitor 外部功耗仪文件 | 网页表单暂不开放，后续提供支持 | CLI `report --power-monitor-input <纯文本日志>`（不支持 zip；格式不符会中止导出） |
| Kernel Trace 文件 + 设备代号 | 网页表单暂不开放（需手填设备代号），后续提供支持 | CLI `report --kernel-trace-input <trace> --kernel-device <代号>` |
| 额外快照（多快照差分） | 网页表单暂不开放（身份门严格、需端到端验证），后续提供支持 | CLI `report --power-snapshot <文件>`（可重复） |
| 时区覆盖文本框 | 网页表单已隐藏（原选项只作用于厂商转换器，不改报告展示时区，易误导） | 报告时区始终自动取日志时区；厂商转换时区可用 CLI `--timezone` |
| 自动厂商私有数据转换开关 | **支持，保留并默认开启** | 网页勾选框 / CLI `--no-vendor` 关闭 |

后端 HTTP `/api/jobs` 接口保留了上述可选字段（供脚本或后续网页开发调用），但普通用户在网页上不会被要求填写或面对未就绪表单。

---

## 3. 方式二：拖拽一键出报告（不常驻服务）

- 把 bugreport `.zip` 或 `.txt` 文件直接拖到 **`bh-report.bat`** 图标上。
- 命令行窗口会依次执行厂商探测（可选）、解析封存和 HTML 导出；成功后自动用系统默认浏览器打开 `report.html`。
- 默认输出位置（相对 `bh-report.bat` 所在目录）：

  ```text
  bh-reports\<输入文件名>-<时间戳>\
    case\            封存后的 case 目录（可重复用于查询、差分、重新导出）
    html\report.html 离线报告
    vendor-extension.json / convert-report.json   仅在实际跑了厂商转换时产生
  ```

- 在 `cmd` 里也可以命令行调用预览包 `bh-report.bat`，额外参数直接透传给 `bhistorian report`（注意用 CLI 风格 `--参数名`，不是 PowerShell 风格 `-参数名`）：

  ```bat
  bh-report.bat D:\logs\sample.zip --out D:\reports\sample1
  bh-report.bat D:\logs\sample.zip --no-vendor
  ```

- 提示：若输入是 `.zip` 内嵌套目录，`report` 会把主输入识别后传给分析；`bh-report.bat` 每次自动生成带时间戳的输出目录，不会覆盖旧结果。若你手动指定了已存在 `case` 子目录的 `--out`，工具会拒绝覆盖并报 `exit 2`，换一个 `--out` 目录即可。

### 仓库源码目录里的 `tools/bh-report.ps1` / `tools/bh-report.cmd`

如果你是从源码仓库 `tools/` 目录运行脚本（区别于预览包内的 `bh-report.bat`）：

- `tools/bh-report.cmd <文件>`：给资源管理器拖拽和命令行双击用的包装，默认调用 PowerShell 并自动弹浏览器；传 `-NoOpen` 可抑制弹出。
- `tools/bh-report.ps1`：直接运行 `.ps1` **默认不自动打开浏览器**（脚本默认约定）；加 `-Open` 才打开，`-NoOpen` 优先级最高。PowerShell 参数名是 PascalCase：

  ```powershell
  powershell -ExecutionPolicy Bypass -File tools\bh-report.ps1 `
    -InputPath D:\logs\bugreport.zip -OutDir D:\reports\c1 `
    -Timezone Asia/Shanghai -ExtraSnapshots D:\logs\boot2.zip -Open
  ```

  其它常用参数名：`-PowerMonitorPath`、`-KernelTracePath`、`-KernelDevice`、`-SampleOrigin`、`-NoVendor`、`-LegacyUi`。

---

## 4. 方式三：命令行 CLI（脚本化与外部叠加场景）

### 4.1 一步报告：`bhistorian report`

`report` 与网页 `serve` 共用同一条流水线（`pipeline.rs`），保证同一份主输入与同名主文件产出的报告字节一致。

完整用法：

```text
bhistorian report --input <bugreport> [--out <dir>] [--open]
                  [--timezone <IANA>] [--sample-origin <label>]
                  [--power-monitor-input <file>]
                  [--kernel-trace-input <trace> --kernel-device <device>]
                  [--power-snapshot <path>]
                  [--no-vendor] [--legacy-ui] [--max-entries <N>]
```

| 旗标 | 默认 | 说明 |
|---|---|---|
| `--input <path>` | 必填 | `.zip`、`.txt` 或已解包目录。目录输入优先选 `bugreport-*.txt`（按大小、名称稳定排序），其次读 `main_entry.txt` 指向的主条目。 |
| `--out <dir>` | `<当前目录>/bh-reports/<输入名>-<时间戳>/` | 输出根目录。下面固定创建 `case/` 与 `html/report.html`。**若 `<out>/case` 已存在则拒绝执行（exit 2），绝不覆盖已有数据**。 |
| `--open` | 不加（不打开） | 成功后用系统默认浏览器打开 `report.html`。CLI 默认不弹窗，方便批处理。浏览器启动失败只在 stderr 告警，不影响报告本身与退出码 0。 |
| `--no-vendor` | 不加（开启探测） | 关闭私有电源数据的子进程探测与转换，直接生成主报告。 |
| `--timezone <IANA>` | 包内 `persist.sys.timezone` | **仅传给厂商转换器**（例如 `Asia/Shanghai`），用于把厂商本地民用时间换算为 UTC。**不改变报告页面展示时区**（报告时区始终取日志时区设置，缺失时显式标 UTC 回退）。 |
| `--sample-origin <label>` | 设备名（去空白），缺省 `user-supplied` | 厂商转换 sidecar `provenance.sample_origin` 标签；传了会覆盖默认取值（转换器要求非空且不含空白字符）。 |
| `--power-monitor-input <file>` | 无 | 叠加外部功耗仪日志（**纯文本格式，不支持 zip**）到 Timeline 数据。与主输入自动配对；格式或采样未通过校验会**中止导出**（exit 2），不会静默忽略。 |
| `--kernel-trace-input <trace>` + `--kernel-device <device>` | 无 | 叠加内核 trace 到 Timeline。两个旗标**必须成对给出**，否则在创建输出目录前直接返回 Usage 错误（exit `64`）。解析/匹配失败同样中止导出。 |
| `--power-snapshot <path>` | 无 | 可重复给出。给出时主 `--input` 自动作为第 1 份快照，这里的路径依次作为第 2..N 份（总数须 ≥2），且必须同设备、同一次开机（相同 `start_clock` 锚点）并通过版本/身份门。门不过**写盘前拒绝（零部分文件）**。 |
| `--legacy-ui` | 不加（v2） | 改用 v1 静态 HTML 导出旗标（不带 `--ui-v2`，走 `history-input + job-pairs-input`），输出文件名仍为 `html/report.html`。 |
| `--max-entries <N>` | `65535` | zip 容器允许的最大条目数预算。 |

常用命令示例（PowerShell / cmd / Git Bash 均可运行，路径按各自 shell 引号规则写）：

```bash
# 最简单：只生成报告，不自动弹窗
./bhistorian.exe report --input D:/logs/bugreport.zip --out D:/reports/job1

# 生成并立即在默认浏览器打开
./bhistorian.exe report --input D:/logs/bugreport.zip --out D:/reports/job2 --open

# 关闭扩展转换 + 手动给厂商转换器指定时区
./bhistorian.exe report --input D:/logs/bugreport.zip --out D:/reports/job3 --no-vendor
./bhistorian.exe report --input D:/logs/vendor_pkg.zip --out D:/reports/job4 --timezone Asia/Shanghai
```

成功时：
- **退出码约定**（遵循 `bhistorian/contracts/error-codes.json` 与 CLI 实现）：

  | 退出码 | 含义与典型场景 |
  |---|---|
  | `0` | 已生成请求结果（降级与警告通过 `notes` / `vendor_warnings` / `parse` 状态表达，不以非零退出码表示）。 |
  | `2` | 输入损坏、I/O 失败或输入约束不满足（如输入文件不存在、`<out>/case` 已存在、zip 超预算 `INPUT_LIMIT`、外部功耗仪/trace 校验失败 `TimelineCorrupt`、多快照身份门不过）。 |
  | `3` | 无可分析来源，或明确要求的格式/版本不支持（如 history/checkin 事件流版本门不支持 `UNSUPPORTED_VERSION`）。 |
  | `4` | 使用 `--fail-on-partial` 且结果存在部分解析或能力缺失（主程序约定；注意厂商转换器子进程自己的 `4` 是「契约自检失败」，见能力边界文档）。 |
  | `5` | 内部错误（含内部序列化/导出内部失败）。 |
  | `64` | 命令行用法错误（未知旗标、缺少旗标值、缺少 `--input`、非法数字参数、`--kernel-trace-input` 与 `--kernel-device` 未成对等；stderr 为 `bhistorian: <原因>` 或 Usage ErrorObject）。 |

- **stdout** 打印一段 JSON（便于脚本读取）：

  | 字段 | 含义 |
  |---|---|
  | `out_dir` / `case_dir` / `html_dir` / `report_path` | 本次输出目录与报告 HTML 路径 |
  | `record_count` | 封存的 canonical 记录数 |
  | `source_id` | 主输入来源身份（SHA-256 派生） |
  | `parse` | 整体解析状态（如 `Complete` / `Partial`） |
  | `vendor_applied` | 是否实际附加了厂商扩展数据（`true`/`false`） |
  | `vendor_warnings` | 厂商转换器返回的面向用户警告（如多段数据只解了首段的漏采提示、丢弃无样本序列等） |
  | `notes` | 降级、跳过或转换失败说明（如未装转换器、probe/convert 超时降级等） |
  | `html_sha256` | 生成的 `report.html` 文件内容 SHA-256（64 位十六进制） |

失败时：
- **stdout 为空**；**stderr** 输出结构化 `ErrorObject` JSON（含 `code`、`severity`、`message`、`source` 等字段；参数 parser 层 `Err(String)` 则输出 `bhistorian: <原因>` 文本并退出 `64`）。退出码见上表。

### 4.2 两步原子流程：`analyze` + `export`（适合反复分析同一 case）

适合需要多次换参数导出、运行查询命令，或者**手工接入第三方产出的厂商 sidecar**（不经过参考转换器）的场景：

```bash
# 第 1 步：解析并封存 case（不可变、带完整性哈希）
./bhistorian.exe analyze --input D:/logs/bugreport.zip --output D:/work/case1

# 若你已有第三方按契约产出的 sidecar JSON，可用 --vendor-extension 显式摄入：
./bhistorian.exe analyze --input D:/logs/bugreport.zip --output D:/work/case_v --vendor-extension D:/work/sidecar.json

# 第 2 步：导出增强 v2 HTML（--ui-v2 建议同时给 --history-input 以派生 Timeline / 耗电洞察 / read-time 面板）
./bhistorian.exe export --case D:/work/case1 --format html --out D:/work/case1_html \
  --ui-v2 --history-input D:/logs/bugreport.zip

# 若不加 --ui-v2：导出兼容基线 v1 静态 HTML（受整页 SHA 冻结保护）
./bhistorian.exe export --case D:/work/case1 --format html --out D:/work/case1_html_v1

# 可选：--open 在 export --format html 成功后打开浏览器（默认不打开）
./bhistorian.exe export --case D:/work/case1 --format html --out D:/work/case1_html2 --ui-v2 --open
```

注意事项：
- `--ui-v2` 必须显式搭配 `--format html`；`--power-snapshot` 和 `--insights-input` 必须与 `--ui-v2` 一起使用；`export --format ndjson` 不支持任何 read-time 旗标与 `--ui-v2` 系列参数。
- read-time 输入旗标（`--history-input`、`--job-pairs-input`、`--ctf-input` 等 8 个）若指定了文件，工具会校验其身份与 case 的 `source_id` 一致；不一致时拒绝导出且不留下半成品 HTML。
- `analyze` 与 `summary` 还支持 `--fail-on-partial`：当封存/读取的 `capabilities.parse` 整体状态为 `Partial` 时返回退出码 `4`（默认不加时不因 Partial 硬拒，未登记布局按受限安全降级记录在 capabilities 中）。
- 其余查询/审计子命令（`validate`、`summary`、`query`、`evidence`、`diff`、`power-use`、`power-window`、`findings`、`ai-context` 等共 29 个子命令）均可用 `./bhistorian.exe --help` 和 `./bhistorian.exe help <子命令>` 查看准确旗标。

---

## 5. 报告界面说明与使用技巧

### 5.1 顶部与语言切换

- **顶部 header**：标题「耗电分析报告」+ 5 格等宽网格：`设备`、`系统`、`Build`、`报告时区`、`BatteryStats 格式`。`Build` 过长时省略号截断，鼠标悬停可看完整值。
  - 预览版已按反馈**移除了顶部「抓取时间」「容器」「主条目」**，保持整洁；这些原始信息仍可在 Summary 设备信息区或底部原始字段折叠区查看。
- **语言切换**：页面右下角固定悬浮胶囊按钮 **「中文 / EN」**。
  - 默认每次打开都是中文（`<html lang="zh-CN">`），无需设置、不依赖浏览器语言或本地存储。
  - 切到 `EN` 会即时把导航、模块标题、按钮、表头、KPI 标签、折叠区标题、说明文字、SVG 图内标签与徽标翻译为英文，并同步翻译脚本运行后动态更新的计数文案（如筛选计数、「Legend #k」等）。
  - **保留原文的部分（有意设计）**：为保证时间轴交互脚本和审计字段不受翻译干扰，`Timeline` 页签内部的原始交互控件、每页底部「原始…字段表」折叠区（`data-i18n-skip`）以及 `<code>` 标签里的原始字段名/包名保持原文。再次点「中文」会完整还原中文，无需刷新页面。

### 5.2 折叠与展开规则（默认简洁，按需下钻）

- **耗电时段卡片默认折叠**：每张卡片标题行（即原生 `<summary>`，折叠状态下也完整可见）依次展示：
  1. **顺序编号**：深蓝色胶囊 `#1`、`#2`…，与上方「多段耗电时段概览图」上的 `#k` 标签一一对应。改变排序、档位、显示前 K 或勾选「含插电/充电时段」时，编号会自动同步重排。
  2. **时段**：`开始时刻（月-日 时:分:秒） → 结束时刻`，旁边小胶囊标 `时长`。
  3. **耗电概览**：`掉电（或充入）xx mAh`、`SOC` 变化、`亮屏`占比三个小胶囊，右侧带强度名次、图注编号、观测质量徽标。
- **展开方式**：
  - 点击卡片标题行任意空白处：展开该时段的完整指标卡、局部曲线（含顶部亮屏红条）、应用活动排名、锁名与唤醒原因 Top5、per-app mAh 口径与跳转按钮、原始微秒时间戳。
  - 点击工具栏「全部展开 / 全部收起」：批量展开或收起当前筛选下显示的全部时段卡（隐藏卡片不受影响）。
  - 点击多段耗电概览图上的色条（或 Tab 聚焦后按 Enter / 空格）：自动放开必要的筛选开关让目标卡片可见、滚动定位、**自动展开该卡片详情**并短暂高亮边框。
  - Summary「放电与耗电数据速览」表里的「查看归因 →」按钮同样会自动展开对应时段卡。
- **其它模块默认折叠规则**：模块的摘要说明、KPI 或主图保持可见；长明细表、次级统计图、规则命中卡详情、跳过原因列表以及底部原始字段表一律默认折叠（标题写明「共 N 项 / 点击展开」）。底部「原始字段表」用于审计核对，保留精确原始单位与键名。

### 5.3 各页签内容速查

顶部吸顶导航按用途分组（部分相关模块合并在一个顶栏按钮下，页内顶部有「本页模块跳转」按钮）：

| 导航按钮 | 里面有什么、适合解决什么问题 |
|---|---|
| `Summary` | 设备与系统固定信息（设备/ROM/配置/电池/内存/存储）、观测与解析概况 KPI、解析警告与降级来源（默认折叠）、非充电放电时段速览表（可下钻）、数据源有效观测覆盖图、累计耗电与 nature 折叠图、「未展示/降级说明」以及底部「原始统计与计数明细」。**底部「原始统计与计数明细」就是原始 metric 计数表、微秒时间窗口和契约版本号，不是「技术评分」**。 |
| `耗电洞察` | 核心耗电分析页：观测 KPI、库仑计剩余电量与 SOC 同图双轴对照、放电时段榜（严格/标准/宽松档位、显示前 K、按时间/mAh/SOC 速率/时长排序、含插电开关）、多段耗电概览图与可折叠时段详情卡、多快照差分 per-app mAh（有快照时）、自本次充电累计专区（`pwi` uid 模型估算）与 `Estimated power use` 文本段。 |
| `Vendor` | 仅当 case 含已校验的厂商扩展 sidecar 时出现。分面展示厂商上报曲线（如 RM、电流、温度等），统一标注 `厂商上报·未独立校准`，不与实测或模型估算相加。 |
| `Timeline` | BH 风格互动时间轴（泳道、拖拽缩放、时区显示、事件详情）。从耗电时段点「在 Timeline 聚焦此窗」跳过来时，顶部会出现蓝色上下文提示条，可「恢复之前时间范围」或「回到默认缩放」。 |
| `任务与 FGS` | 合并展示后台任务配对（Job Pairs）、前台服务（FGS）和任务完成原因诊断（JBC），顶部模块按钮可在三者间滚动定位。 |
| `唤醒与组播锁` | 合并展示聚合唤醒锁（AWL）与 WiFi 组播锁（WMCT）。AWL 的两个主视图（左侧带内联条形的 Top 10 视图与右侧数值明细 Top 10 视图）采用相同样式的卡片、标题、字号与固定行高逐行对齐；第 11 名以后与 0 ms 条目在下方折叠区。 |
| `异常信号` | 合并展示基于历史事件序列的 B2 History 规则信号与基于聚合表的 Findings 规则信号。每条命中默认折叠，点开看观测值 vs 阈值与证据。均为启发式事实比较，非因果判定。 |
| `CPU 频率` | 合并展示应用 CPU 频率驻留（CTF）与 CPU 支持的频率档位表（GCF），详见 §5.4。 |
| `能力与序列` | 解析能力矩阵（Capabilities：每类/字段 Complete/Partial/Unsupported 与原因码，支持状态筛选）与序列来源目录（Series：每条曲线的 nature/来源适配器/指纹）。用于回答「为什么某项没有数」。 |
| `Evidence` | 有限证据浏览：按 canonical 顺序取前 200 条记录做可读时间、单位格式化与关键字/metric 过滤。完整原始 `values` 请展开底部原始表或用 `export --format ndjson` / `evidence` 命令。 |

### 5.4 CPU 频率页：「支持的档位」还是「实际频率」？（重点释疑）

CPU 相关原始数据里有两个完全不同的概念，报告把它们分开说清楚：

1. **应用 CPU 频率驻留时间（CTF，`app.cpu_freq_time`）—— 是运行统计，但属于累计时长而非曲线**：
   - 含义：在统计时间段内，每个应用/UID 分别在各档 CPU 频率上累计运行了多少毫秒（总驻留），其中灭屏时运行了多少毫秒（灭屏驻留）。
   - **统计时间段**：指本次统计起点（日志 `bt.start_clock_time`）到抓取报告时刻这一段区间；所有时长都是这段区间内的加总，**没有逐秒变化曲线**，也不是按 `cpu0/cpu1` 核心拆分的。
   - 用法：切「全部驻留时长 / 灭屏驻留时长」看 Top 10 应用的驻留按频率堆叠分布，或展开下方明细表看每个应用最常待在哪些 MHz 档位。
2. **CPU 支持的频率档位表（GCF，`system.cpu_freq_table`）—— 是前者（支持的频率档位清单）**：
   - 它是一份**静态查找表**：每个频率编号（`frequency_index`）对应一个频率值（MHz）。它回答的是「这台设备的 CPU 硬件/驱动上报了哪些频率档位」，**不是实际运行频率随时间变化的曲线，也不携带起止时间**。
   - 因此预览版已把它**简化为紧凑的频率标签列表**（每个小标签显示 `#编号` 和 `MHz`，鼠标悬停可见原始 `kHz`），并提供折叠的「频率编号 ↔ MHz 完整对照表」供精确查编号。不再画巨幅滚动条形图，也不再使用「槽位」「分段 S1/S2」等容易误解的词。
   - 为什么会出现两个相同的 MHz 数值？通常是因为多簇 CPU（不同 cluster）各自的频率表在日志里被顺序拼接上报，编号不同、频率值重叠，属于原始数据的正常形态。
   - 「#数字」编号的作用：上方 CTF 表里的频率编号引用这里面的序号，靠它把编号翻译成 MHz；编号本身不代表时间先后或运行耗时。

---

## 6. 常见问题与排错（FAQ）

1. **双击 `bh-web.bat` 后浏览器没自动打开？**
   看黑色控制台窗口 stderr 打印的完整 `http://127.0.0.1:.../?t=...` 地址，复制到浏览器地址栏回车。不要只复制到端口号而漏掉 `?t=...`。
2. **浏览器打开显示「需要有效的访问令牌（401）」？**
   说明当前地址没带 `?t=` 且浏览器没有有效 Cookie。重新从控制台窗口复制带 `?t=` 的完整地址打开一次即可。
3. **提示端口被占用（`无法绑定 127.0.0.1:9999`）？**
   运行 `bh-web.bat --port 9998`（或任选空闲端口）。也可以直接用 CLI `bhistorian serve --port 0` 让系统自动分配端口（地址看 stderr）。
4. **点击「开始分析」提示「已有任务正在分析」（HTTP 409）？**
   服务同一时刻只执行 1 个分析任务以保护内存和磁盘。等当前任务完成（上传页任务列表变绿「已完成」）后再提交下一个。你也可以同时开第二个不同的输入用 CLI `report --input ... --out <不同目录>` 手动跑（CLI 不受 serve 单任务锁限制，但会占用额外 CPU/内存）。
5. **上传提示 HTTP 413 文件过大？**
   默认单文件上限 512 MiB。确认文件是否正确（不要把超大原始目录打成未压缩包），或在启动时调大限制：`bhistorian serve --max-upload-mb 1024`。
6. **CLI `report` 报「case 目录已存在」（exit 2）？**
   这是防覆盖保护。换一个 `--out` 目录即可；已封存的旧 `case/` 如需继续导出，用 `export --case <已有case目录> --out <新的html输出目录>`，不会动旧 case。
7. **为什么报告里没有出现厂商扩展页签（Vendor）？**
   三种常见原因：① 输入里没有可识别的私有电源数据（按内容签名未命中，属正常）；② 转换所需时区缺失（包内没有 `persist.sys.timezone` 且未传 `--timezone`，转换器按规则拒绝猜时区而退出，宿主降级出主报告）；③ 转换超时（probe 60s / convert 300s）、自检失败或转换器文件不在 `bhistorian.exe` 旁边。
   具体属于哪种，请看 CLI `report` JSON 的 `notes` / `vendor_warnings`，或网页任务卡片下的「查看提示与说明」折叠框。
8. **为什么网页上看不到 Power Monitor / 内核 Trace / 多快照的选项了？**
   它们没有被删掉能力，只是网页表单入口暂时隐藏并明确标注「后续版本提供支持」（时区覆盖框在原实现里只影响厂商转换器、不改报告时区，容易误导所以隐藏）。当前请用 `bhistorian report` 命令行的 `--power-monitor-input`、`--kernel-trace-input` + `--kernel-device`、重复 `--power-snapshot` 使用，注意它们采用严格校验，文件不合格会中止导出。
9. **命令行叠加外部功耗仪后整个报告失败了，为什么？**
   这是设计上的**严格失败策略**：`--power-monitor-input` 与 `--kernel-trace-input` 会和主输入一起派生 Timeline 数据，若功耗仪日志不是支持的纯文本格式、零有效样本，或 trace 与指定设备代号不匹配，导出会中止并给出错误原因（避免生成看似正常但缺曲线/错曲线的报告）。去掉这些可选参数即可正常生成主报告。
10. **把 `report.html` 发给别人要注意什么？**
    `report.html` 是自包含文件，对方不需要任何环境即可打开；但它可能包含应用包名、设备型号/Build、唤醒锁名称、粗略状态等敏感信息。跨团队或外部发送前请按公司/项目规定确认脱敏要求。
