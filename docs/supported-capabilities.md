# 支持能力与边界说明（v1 预览版）

本文回答三个问题：**支持什么输入和分析能力？边界在哪里（什么情况正常降级、什么情况严格失败）？工具明确不做什么？**
所有条目均以当前代码实现与契约为依据（非规划目标），并区分「网页 `serve` 入口」「一步 `report` 入口」「两步 `analyze`/`export` 入口」。

---

## 1. 输入类型与资源预算边界

### 1.1 主输入类型

| 输入形态 | `report` / `serve` 网页上传 | `analyze` 两步法 | 说明 |
|---|---|---|---|
| bugreport `.zip` 压缩包 | 支持（网页只收单文件 `.zip`） | 支持 | 从 zip 中定位主 bugreport 文本、checkin 段、getprop、电池/内存 dump 等。 |
| bugreport 主 `.txt` 文件 | 支持 | 支持 | 直接按文本解析；`--history-input` 同步使用该路径派生 Timeline 与历史规则。 |
| 已解包目录 | `report --input <目录>` 支持；网页上传不支持目录（只能选单个文件） | 支持 | 目录选择主文件规则：优先 `bugreport-*.txt`（按文件大小降序、文件名升序稳定排序后取首个），否则读 `main_entry.txt` 指向的相对路径主条目（校验不含 `..` 且文件存在）。 |
| 已封存 case 目录 | 不直接作为 `report` 输入（`report` 输入是原始日志） | `export --case <case目录>` 及各查询子命令直接读取 | case 不可变、带哈希封存；适合反复导出、查询、差分与审计。 |

### 1.2 解析与解压资源预算（`SourceBudget::default()`）

工具对容器解压与文本读取有硬预算，超过预算返回 `INPUT_LIMIT`（退出码 `2`），不会无限制吃内存：

| 预算项 | 默认值 | 说明 |
|---|---|---|
| zip 成员条目数 `max_entries` | `65,535` | `report --max-entries <N>` 或 `analyze --max-entries <N>` 可调小/调大该值。 |
| 单成员解压后字节 `max_entry_uncompressed` | `512 MiB`（536,870,912 字节） | 防止单个超大文件/膨胀炸弹。 |
| 全部成员累计解压字节 `max_total_uncompressed` | `1 GiB`（1,073,741,824 字节） | 整包解压总量上限。 |
| 最大压缩比 `max_compression_ratio` | `200` | 解压比超阈值判为可疑压缩炸弹并拒绝。 |
| 单行最大长度 `max_line_len` | `1 MiB`（1,048,576 字节） | 超长畸形行保护。 |
| 主读取字节预算 `max_total_bytes` | `512 MiB`（536,870,912 字节） | 常规输入读取预算上限。 |

> 网页上传本身另有一层上传文件体积上限（HTTP 层默认 512 MiB，可用 `serve --max-upload-mb` 调，见 §5）。即使上传层放行了大文件，进入解析层仍受上述 `SourceBudget` 约束。

---

## 2. 版本兼容、能力矩阵与降级哲学

### 2.1 版本门（不要只记一个版本号）

Android `bugreport` 内的 checkin 段有 `vers`（`report_version`）标识，**不同数据族有不同的登记窗口**，不能笼统说「所有指标都支持某个版本」：

- **未登记版本的安全降级**：对带版本门的原始记录族（例如 `dc` 等登记窗口为 `11..36` 的族），当预扫描 `report_version` 不在登记窗口内时，解析器**不套用旧布局硬猜列**，而是产生 `RestrictedVersion` 登记通知并跳过该族 raw 解析（受限安全降级），在 `capabilities` 中如实反映。
- **`records/v1` canonical 投影与 v2 自动面板**：`records/v1` 各指标族按登记的投影窗口输出（部分传统状态/控制器族窗口为 `11..=21`，现代 CTF/GCF/AWL/FGS/WMCT/Job 等核心族窗口为 `35..=36`，部分控制器族覆盖更宽）。
  - 在 `report` / `serve` 的 v2 自动派生模式下，当主输入 `report_version` **不在 `35..=36`** 时，工具会**自动隐藏 CTF / GCF / AWL / FGS / WMCT / Job Pairs / JBC 这组 read-time 页签**，并在 Summary 的「未展示、降级或未核验说明」里显式写明原因（`report_version=... 不在 35..=36 范围…`）；`power-use`（`pwi`）无此版本门，仍会照常尝试解析。此时耗电洞察、Summary、Timeline（若 history 门通过）等按各自数据源可用性展示。
  - B2 History Findings / Timeline 派生对版本有独立门（版本不支持时导出层错误码为 `UNSUPPORTED_VERSION`，`report` 中映射退出码 `3`）。
- **单份日志以报告「能力与序列 → 解析能力矩阵」面板为准**：面板逐类别/字段给出 `完整 Complete` / `部分 Partial` / `不支持 Unsupported` 及中文原因与原始登记原因码（如 `VERSION_UNREGISTERED`、`UNSUPPORTED_VERSION`、`PARTIAL_DATA`、`INSUFFICIENT_SAMPLES` 等）。**看到某指标没有数值时，先看该面板确认是解析器按规则跳过，而不是把缺失当成「0 耗电」。**

### 2.2 降级 vs 严格失败：两条完全不同的策略（重要）

| 场景 | 策略 | 结果与提示位置 |
|---|---|---|
| 找不到 `bh-vendor-convert` 转换器 / 输入未命中扩展格式 | **正常跳过** | 主报告照常生成；未找到转换器时 `notes` 记一条说明，未命中格式不报错。 |
| 厂商转换器 `probe` 失败、超时或非 JSON 输出 | **正常降级** | 跳过厂商转换，主报告照常生成，`notes` 写明原因。 |
| 厂商转换器 `convert` 非零退出、超时、未产出 sidecar | **正常降级** | 主报告照常生成，`notes` 记录退出码与 stderr/stdout 尾部摘要（最长 240 字符）；若 `convert-report.json` 中有警告，取首条写入 `notes`。 |
| sidecar 未通过契约/预算/指纹校验 | **封存拒绝（针对显式 `--vendor-extension`）** | 若通过 `analyze --vendor-extension` 显式传入坏 sidecar，`analyze_with_vendor` 直接拒绝封存（fail-closed，exit `2`，不留半成品 case）。自动转换路径转换器写盘前已自检，且同样经 `ingest` 校验。 |
| 未登记 checkin 版本 / 部分字段缺失 | **按能力降级** | 对应字段跳过并登记原因码，`parse` 可能为 `Partial`；默认仍出报告（`--fail-on-partial` 时改判 exit `4`）。 |
| `--power-monitor-input` 文件格式不符、零样本或超限 | **严格失败，整单中止导出** | `report`/`export --ui-v2` 在 `explicit_hist=true` 路径下返回 `V2ExportFailure::History`，stdout 无成功 JSON，目标 HTML 不写出，按错误类型退出 `2`（I/O/损坏/超限由登记码映射，通常 `2`）。**不会静默忽略坏功耗仪文件假装叠加成功**。 |
| `--kernel-trace-input` 与 `--kernel-device` 未成对 | **写盘前 Usage 拒绝** | 退出码 `64`，不创建输出目录/不生成部分 HTML。 |
| Kernel trace 与指定设备代号不匹配 / trace 解析失败 | **严格失败，整单中止导出** | 同外部功耗仪，返回错误并退出 `2`，中止生成报告。 |
| 多快照 `--power-snapshot` 数量 <2、跨版本、跨设备或 `start_clock` 不一致等身份门失败 | **写盘前严格拒绝** | 返回错误（`InputCorrupt` 类 exit `2` / 版本门 exit `3`，见 `cli_report_v2` 负例测试），目标目录不生成、零部分文件。 |
| 网页上传超限 / 目录穿越 / 非法 token / 并发任务 | **HTTP 层直接拒绝** | 分别返回 `413` / `400` 或安全错误码 / `401`·`403` / `409`，服务端不落非法数据。 |

---

## 3. 各分析视图的数据口径与边界（读懂报告前必看）

### 3.1 数据性质（`nature`）四态与「不跨性质混算」红线

报告和序列元数据（`series-metadata/v1`）严格区分四种来源性质：

| nature | 含义 | 例子 |
|---|---|---|
| `measured`（设备观测） | 系统/传感器直接记录或硬件端点读数差 | 库仑计（Bcc）读数与端点差、history `Bl` 电量、实测亮灭屏区间、应用唤醒锁持有时长 |
| `estimated`（模型估算） | AOSP 功耗模型计算/分摊的估算值 | checkin `pwi` 的 per-UID mAh、`power.use.*`、文本段 `Estimated power use` 分量、多快照差分 mAh |
| `vendor_reported`（厂商上报） | 厂商私有日志或属性自报，**未经本工具独立校准** | 厂商 RM 剩余电量、厂商电流/温度（`mca.*` 或 sidecar 序列）、厂商 SOH 提示属性 |
| `derived`（工具派生） | 本工具基于原始数据按确定性规则二次计算 | 厂商电流梯形积分折算电量、覆盖率、部分比例/排名指标 |

**硬边界**：
- 不把 `estimated` 与 `measured`（库仑计 mAh）相加或互相替代；不把 `vendor_reported` 与 `estimated` / `measured` 求和、求占比分母、同轴归一化或画成同一条混合线。
- 图表标题/徽标与 `series-metadata/v1` 明示 nature；跨通道数值不同（如 `pwi` unacc 与文本段 Global wifi）时并列说明属于模型归集/分摊通道差异，不强行拉齐。

### 3.2 耗电洞察（Power Insights）口径边界

- **时段划分**：由库仑计（Bcc）或可用电池电流序列按启发式规则自动分段（综合重置清态边界、采样间隔覆盖、最小持续时长、端点掉电门限、充电重叠占比与观测质量）。它是**分析切窗**，不是系统原生的「高耗电事件」标记。
- **掉电数值**：主掉电取**库仑计端点差**（本机 Bcc 原始读数为累计放出电量口径时，曲线自动换算为剩余电量参考方向与 SOC 同向展示，但窗口掉电取原始端点差值，换算常数相消），不是「估算平均电流」。页面不展示估算平均电流作为主指标（内部 10 mA 折算速率仅作档位筛选门限）。
- **三档筛选门限（严格 / 标准 / 宽松）**：档位只做候选筛选、不重算数据；默认「标准」档要求时长 ≥5 min、单窗端点掉电 ≥ 下限（与标称容量基准关联）、折算放电速率 ≥10 mA、充电重叠 <50% 且净放电、观测质量 ∈ {高, 中}（具体下限数值见页面「? 档位门限与筛选排序规则」实时说明）。若当前窗口无命中，页面给出显式提示并建议切「宽松」或勾选「含插电/充电时段」，不伪造候选。
- **多段概览图与顺序号**：概览图横条宽度按真实时间比例（过窄给最小可见宽度），编号 `#k` 按当前筛选+排序后前 K 个显示卡片顺序编号（隐藏或超出前 K 的候选段显示浅色条且不打编号）；卡片顺序号胶囊、`图注 #k` 徽标与图上 `#k` 三者始终一致。
- **窗内 per-app mAh 诚信边界**：
  - **单快照绝不把「自充电累计 mAh」摊入时段**（防止把几小时累计值伪装成半小时消耗）。因此单快照时段卡只给实测行为指标（唤醒锁持有/覆盖占比、Job、唤醒次数 `Ewa`、临时白名单、Dcpu 折算 CPU 时间（样本 ≥10 桶且非全 0 时才显示列，否则显式隐藏））和上下文证据（锁名 Top5、唤醒原因 `wr` Top5、状态上下文），per-app mAh 栏显示明确的「—（口径说明）」。
  - 只有多快照差分边界与时段吻合（容差 ≤30 s）时，才给窗内 per-app mAh，并明确标 `Estimated 模型估算，非实测`。
  - 多快照差分中 `proportionalSmearMah` 重分摊可能使某窗 delta 出现**负值**：工具忠实保留并标注「重分摊」，**负值代表模型重新分摊，不代表真的充回了电**。
- **自本次充电以来累计专区与 `Estimated power use` 文本段**：前者来自 checkin `pwi`（含 `screenPowerMah`、`proportionalSmearMah` 子列，均已包含在总 mAh 内不可重复相加；分母为 Σ 全部 pwi uid 行模型估算值，不是整机实测掉电）；后者来自文本 dump 的 Estimated power use 段。二者与 `pwi` 是不同 dumpsys 通道，累计值可能有秒级微差，并列对照、不跨源相加。文本段行首 `Capacity` / `Computed drain` 若触发显著偏离判据（相对标称 <0.3 倍或 >3 倍，或 Computed drain 与 `pws` 差 >2 倍且绝对差 ≥50 mAh），不会把失真行首值提升为 KPI，而改用标称容量、Global 主分量合计与 `pws` 模型算耗对照。

### 3.3 CPU 频率、唤醒锁、FGS、JBC 与规则信号边界

| 模块 | 它是什么 | 它不是什么 / 不能怎么解读 |
|---|---|---|
| GCF（`system.cpu_freq_table`） | CPU **支持的频率档位静态查找表**（`frequency_index` → kHz/MHz）。同一 MHz 重复多为多簇频率表拼接。 | **不是**运行时频率变化曲线，**没有时间维度**，也不说明哪个核心或应用在用它。已简化成芯片标签＋折叠编号对照表。 |
| CTF（`app.cpu_freq_time`） | 按应用/UID 统计的各频率档位**累计驻留时长**（总驻留与灭屏驻留），归属区间为统计起点（`bt.start_clock_time`）到抓取时刻。 | 不是逐秒频率曲线，也不是按 `cpu0/cpu1` 核心拆分的时长（展示粒度按应用/UID，受原始日志口径限制）。 |
| AWL（`app.aggregated_wakelock`） | 按 UID/组件汇总的唤醒锁总持锁时长与后台持锁时长。 | 与 Timeline 里逐名称 `wakelock` 泳道口径不同（汇总表 vs 具名时间区间），不可直接把行数等同锁名个数。0 ms 条目保留在折叠区不代表异常。 |
| WMCT（`system.wifi_multicast`） | checkin 系统全局 WiFi 组播锁累计持锁时长与次数（原始行 `uid` 恒为 0，无包名归属）。 | 不能从 `wmct` 判断「是哪个 App 持的锁」（必须结合 Timeline/Event Log 其它证据）；其累计时长与 Battery History 布尔状态区间跨度口径不同，不要求相等、不求和。 |
| FGS（`app.foreground_service`） | checkin 聚合的累计时长（ms）与次数，附 Event Log 中按包名匹配的 `am_foreground_service_start/stop` 参考时刻。 | checkin 行**本身没有单次起止时间戳**；Event Log 缓冲起点可能早于统计窗口，因此「统计窗口累计时长」与「Event Log 列出的事件对」不能直接互推时长。 |
| JBC Diagnostics | 完成记录侧配对覆盖/有效率/丢弃比与各停止原因索引计数与占比。 | 若码表状态为 `unresolved`（当前固件停止原因映射未在工具码表登记），只显示索引编号与占比，**不猜中文原因名**；索引累计次数合计可大于配对组数。 |
| B2 History / Findings 异常信号 | 启发式固定阈值下的事实比较（观测值 vs 阈值）与关联证据 ID。 | **非因果判决**，命中不代表根因定性；`censored` 表示区间被 history 边界截断；合计 0 命中**不等于「设备无异常」**（部分 legacy 规则在现代 checkin 缺少所需 metric 时被显式跳过，跳过原因在折叠列表可查）。 |

---

## 4. 外部叠加能力边界：CLI 与网页的区别

| 能力 | CLI `report` / `export --ui-v2` | 网页 `serve` 上传页 | 输入与校验要求 |
|---|---|---|---|
| 主 bugreport 分析 + v2 报告 | 支持 | 支持（已端到端验证） | `.zip` 或 `.txt`；网页单文件默认 ≤512 MiB，解析另受 §1.2 预算约束。 |
| 私有电源扩展数据自动转换 | 支持（默认开，`--no-vendor` 关） | 支持（默认勾选） | 需 `bh-vendor-convert` 子进程；失败自动降级出主报告（见 §4.1）。 |
| Power Monitor 外部功耗仪 | 支持 `--power-monitor-input <纯文本文件>` | **网页后续提供支持**（表单已隐藏并明示） | Monsoon `power_monitor` 纯文本格式（秒/毫秒两种词法），**不支持 ZIP**；进入 Timeline `Power Monitor` 事件源。格式错误/无样本严格中止导出（exit 2）。 |
| Kernel Trace 内核跟踪 | 支持 `--kernel-trace-input` + `--kernel-device` | **网页后续提供支持**（表单已隐藏并明示） | 两个参数必须成对（否则 exit 64）；需与主输入和设备代号匹配；校验失败严格中止导出。 |
| 多快照 per-app mAh 差分 | 支持重复 `--power-snapshot` | **网页后续提供支持**（表单已隐藏并明示） | 主输入自动作第 1 份快照，传入的快照依次续后，总数 ≥2；须同设备、同次开机（同 `start_clock`）并过身份/版本门；写盘前门失败零部分文件。 |
| 报告展示时区手动覆盖 | **不支持在 `report` 覆盖报告时区**（`--timezone` 仅用于厂商转换器） | **网页后续提供支持**（原误导输入框已移除并说明） | 报告展示时区由 `persist.sys.timezone` / history 报告时区等日志信息决定；缺失或无法识别时回退 UTC 并显式标注 `UTC（默认：未获取报告时区…）`，**绝不静默默认 `Asia/Shanghai` 或冒充本机时区**。 |

### 4.1 厂商私有数据转换的边界细节

- **识别依据**：参考转换器按**内容签名与表头**识别格式族，不靠机型名白名单判断；当前参考实现支持 1 个格式族（`xiaomi.mca`，来自 bugreport 内对应厂商充电私有归档数据）。没有命中时 `probe` 返回 `no_family_found` 或族 `status` 非 `matched`，宿主安静跳过厂商页签。
- **格式版本表头不符**：`probe` 区分 `header_mismatch`（文件名命中但表头与已知版本不符）；宿主 `pipeline.rs` 只在存在 `status == "matched"` 的族时才调用 `convert`，因此表头版本不符不会进入 convert，自动走主报告。
- **多段同类文件漏采提示（D5 已落地并修正传递链）**：若同一输入含多个同类数据文件而当前只解码排序后首个，转换器会发出明确警告并列出**未解码文件名**，`series` 本身与单文件一致不混拼；宿主从 `convert-report.json` 的 `warnings` 读取该警告（同时兼容 stdout `warnings` 去重，单条截 400 字符、最多 32 条），写入 `ReportOutcome.vendor_warnings`，在 CLI JSON 和网页任务卡片「查看提示与说明」中展示。**看到这条警告说明厂商曲线只覆盖了部分片段，不能把未解码段当成无数据或无耗电。**
- **子进程保护上限**：宿主 `run_child` 对 `probe` 超时 **60 秒**、`convert` 超时 **300 秒**强制终止并降级；stdout 最多读取 4 MiB、stderr 最多读取 256 KiB（防失控子进程占满内存或管道死锁）。宿主每次 `convert` 前清理目标 `vendor-extension.json` 旧文件，避免复用 `--out` 目录时误读陈旧 sidecar。
- **查找路径**：`BH_VENDOR_CONVERT` 环境变量若设置，必须指向存在的文件才采用（设置了但文件不存在则视为「无转换器」，不再继续找默认目录）；未设置时依次查 `bhistorian.exe` 所在目录和上一级目录的 `bh-vendor-convert[.exe]`。**不搜索 PATH**。这也保证了绿色压缩包双击即用的确定性。

---

## 5. 网页服务（`bhistorian serve`）安全与运行边界

1. **绑定与暴露面**：
   - 默认绑定 `127.0.0.1`（本机回环），局域网其它机器默认无法访问；默认端口 `9999`。
   - 若用户显式 `--bind` 非回环 IP，服务仍可启动但会在 stderr 打醒目安全警告——此时局域网内持有 token 的任何人都能提交/读取报告，公共网络慎用。
2. **令牌（Token）与 Cookie**：
   - 每次启动生成 **128 位随机 token**（16 随机字节转 32 位 hex），出现在 stderr 打印的完整地址 `http://127.0.0.1:<port>/?t=<token>`。
   - 首次携带正确 `?t=` 访问会设置 Cookie `bh_token=<token>; HttpOnly; SameSite=Strict`。未携带有效 `?t=` 且无有效 Cookie 的页面/报告请求返回 **401**。报告直接 URL（如 `/cases/job-.../report.html`）不带 token 且无 Cookie 同样返回 **401**。
   - `token` 能访问本服务任务和报告，请只在本机可信环境使用，不要把完整带 token 链接发到公网或不受信任群聊。
3. **防跨站与防走私请求门禁（均有自动化集成测试覆盖）**：
   - **Host 白名单**：只接受 `127.0.0.1` / `localhost` / `[::1]` 且端口等于实际监听端口的 Host 头，防 DNS rebinding。
   - **CSRF 防护**：所有 `POST` 必须携带自定义头 `X-BH-Token` 且值匹配；同时校验 `Origin` 头为本服务来源（`http://127.0.0.1:<port>` / `http://localhost:<port>`）。不响应 `OPTIONS` CORS 预检放行（`OPTIONS` 返回 403），跨源网页无法用脚本悄悄提交或读取。
   - **HTTP 解析严格性**：拒绝 `Transfer-Encoding`、重复 `Content-Length`、折行头（header folding）等请求走私特征。
   - **路径与文件名白名单**：`upload_id` 必须匹配 `u` + 16 个小写 hex 字符；`job_id` 必须匹配服务端生成的 `job-<毫秒>-<序号>` 格式（含 `..`、斜杠、非数字直接拒绝）；下载报告路径只按服务端白名单 id 拼接，杜绝目录穿越。上传原始文件名经 `safe_main_fs_name` 过滤（去 `..`、冒号 ADS、控制字符、Windows 保留名如 `CON`），保留安全原始文件名使网页上传与 CLI 同输入文件名产出的 HTML 字节一致。
4. **上传与任务并发边界**：
   - 流式分块（64 KiB）写入 `payload.part` 临时文件并实时计数限容，超限返回 **413** 并中断连接（`shutdown(Both)`），不残留完整超限文件。
   - **单任务互斥**：同一服务进程同一时刻只运行 1 个分析任务；已有任务运行时提交新任务返回 **409 Conflict** 并附 `running_job` id，不排队堆积内存。
   - 目录清理：`--keep N`（默认 20）保留最近 N 个 `job-*` 目录，`0` 表示关闭自动清理。服务重启后内存中的任务列表清空（磁盘上已生成的 `job-*` 目录与 HTML 仍在文件系统里，可直接打开 HTML 文件）。
5. **进程与控制台约定**：
   - 启动横幅、完整带 token URL 与运行日志写 **stderr**，**stdout 保持空**（方便脚本包裹）。
   - 停止方式：关闭控制台窗口或 `Ctrl+C`。停止服务后，已保存到 `<out-dir>/job-*/html/report.html` 的报告不受影响，可离线双击打开。

---

## 6. 输出确定性、冻结契约与存储边界

- **自包含与 CSP**：`report.html` 内嵌全部 CSS、JS、SVG 与 JSON 数据；带 CSP `<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data:">`，禁止一切外部脚本/样式/字体/网络请求（`cdp` 冒烟测试断言零外部请求与零未捕获异常）。
- **确定性输出**：契约 JSON、case `records.jsonl` 与 HTML 渲染本身不含当前生成时间、随机 ID 或机器绝对路径（渲染时区固定按报告时区而非本机系统时区，不读 `TZ`/locale）。同一封存 case 和同一输入参数多次 `export` 产出的 HTML 逐字节相同；网页 `serve` 与 CLI `report` 对相同主输入（保留同名主文件）产出 HTML 逐字节一致（集成测试断言 SHA-256 相等）。
  - 区分「内容确定」与「外层目录命名」：`report` 默认 `--out` 目录名带时间戳、`serve` 的 `job_id` 与 token 带时间戳/随机性，这些是外层文件组织标识，不进入 HTML 报告内容；CLI `report` 的 stdout JSON 里会带本次 `out_dir` 等路径字段供脚本定位文件。
- **v1 与 v2 报告的冻结策略不同**：
  - **v1**（`export --format html` 不加 `--ui-v2`）：继续受整页 HTML **SHA-256 冻结**保护（默认输出 `DEFAULT_HTML` 的 SHA-256 基线），任何改动不得让 v1 默认输出字节漂移。本预览版所有界面优化均只作用于 v2 分支，v1 字节零变化。
  - **v2**（`report`、`serve` 默认报告，或 `export --ui-v2`）：**不新增整页 HTML SHA 冻结**，改用结构/语义断言（DOM 结构、id/锚点、CSP 自包含、关键内嵌 JSON 或代码锚点）、Node `vm` 行为测试以及浏览器冒烟检查保护质量。v2 继承的 v1 Timeline 内部 inner 与原始字段表仍按原冻结规则逐字保护。
- **厂商转换输出确定性**：`bh-vendor-convert` 的参考转换输出保持确定性（同一输入与版本逐字节一致），且 `CONVERTER_VERSION = env!("CARGO_PKG_VERSION")` 直接写入 sidecar `adapter_version`。修改转换逻辑需注意产物字节变化；发布标识走压缩包标签与 `BUILD-INFO.json`。

### 6.1 Case 存储形态与规模边界

- V1 生产 case store 正式为 **JSONL + `manifest.json` 原子内容哈希封存**（不是 DuckDB，DuckDB 为缓议历史备选）。`<dir>.building` 临时目录写完后原子 rename 发布；核心文件 `manifest.json`、`records.jsonl`、`capabilities.json`、`capability-detail.json`、`findings.json`，以及可选厂商旁路 `vendor-extension.ndjson`。
- `CaseReader::open` 重开时重算 `records_sha256` 与 manifest 对拍并逐条校验；防篡改、fail-closed。`timeline-tiles.json` 只是可重建查询缓存（`query --rebuild-tiles`），删除不影响数值。
- 规模定位：面向单 bugreport 典型数百至数万条 canonical 记录（`BTreeMap` 内存索引重开全量校验）。DuckDB 存储的重评估触发线为典型 `records.jsonl` 持续 **> 2,000,000 行**或 **> 2 GiB**、冷读校验 > 10 s 或冷查询 > 2 s 且 profiling 证实瓶颈、或正式提出多 case 大规模 SQL 联表需求；未触发前不引入 C++/cmake 存储依赖。

---

## 7. 平台、运行环境与「明确不做」清单

### 7.1 平台与运行环境

- **预览压缩包**：面向 **Windows 10 / 11 x86_64**，`x86_64-pc-windows-gnu` release 构建，PE 导入仅含系统 DLL（`KERNEL32`/`ntdll`/`bcryptprimitives`/`api-ms-win-crt-*` 等），目标机器无需安装 Rust、Python、Node、MinGW 或 VC++ Redistributable。
- 自动打开浏览器：在 Windows 上用非阻塞方式调用系统 `file:///` 关联（`rundll32 url.dll,FileProtocolHandler ...`，带 `CREATE_NO_WINDOW`）；macOS 调用系统 `open`，Linux 桌面调用 `xdg-open`。若自动打开失败，只在 stderr 提示路径，报告文件已完整生成，不影响 `report` 成功退出码。
- 源码跨平台：Rust workspace 使用纯 Rust 跨平台依赖，可在 Windows（MSVC/GNU）、macOS、Linux 上执行 `cargo build --release` 构建 `bhistorian` 与 `bh-vendor-convert`。本预览打包脚本 `tools/build_preview.py` 与 `.bat`/`.ps1` 脚本只针对 Windows；macOS/Linux 直接运行二进制 CLI 或 `serve` 即可（无桌面环境的 Linux 服务器请加 `--no-open`，手动复制或本地打开生成的 HTML）。

### 7.2 本工具明确不做的事（V1 边界）

- **不做运行时第三方代码插件加载**：不支持也不加载厂商动态库（`.dll`/`.so`）、原生插件 ABI、WASM 模块或脚本插件。厂商扩展只走「数据契约 + 唯一可信 `vendor-input` 校验摄入」通道（详见扩展开发规范）。
- **不改写 AOSP/BH 兼容投影基线**：厂商扩展数据不写入 `records.jsonl`，不污染 `records/v1` golden 差分基线；`records/v1` 作为 BH 兼容投影保持冻结。
- **不做故障因果自动定性**：所有异常信号都是启发式阈值下的事实比较，不输出「确定是某 App 导致耗电」之类的因果结论，也不替代工程师结合复现步骤与场景做判断。
- **不把模型估算冒充实测**：Estimated mAh 永远标 `estimated`，厂商数据永远标 `vendor_reported · 未独立校准`，未观测到的值显示「— / 未提供 / 未单列」而不补 `0`。
- **不解析非文本 proto 二进制为完整 canonical**：文本 checkin / batterystats / dumpsys 文本段是主要输入面；对 proto 二进制或某些未登记二进制段不做强行伪造解析（以 capabilities 声明为准）。
- **不内置特定厂商私有解析进内核**：`bh` 内核与通用 `vendor-input` 不含厂商专有解析逻辑；仓库内的 `bh-vendor-convert` 只是独立参考子进程，可替换、可删除。
- **网页端暂不做的交互**：网页端不提供外部账号登录、多用户权限管理、云端存储、远程跨机器上传队列；不提供未在 §4 标明支持的扩展叠加网页表单（后续版本再开放）。
- **不自动修改工作区/源码版本与基线**：普通分析只在你指定的输出目录写 `case/` 与 `html/`（以及可选转换 sidecar 报告），不会修改输入的原始 bugreport 文件（对输入只读）。
