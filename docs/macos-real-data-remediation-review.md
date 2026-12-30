# macOS 实测问题、修复方案与真实数据复核

日期：2026-12-30
范围：macOS 外壳、`bhistorian` CLI、checkin/history 投影、功耗模型、规则、结构化导出及厂商转换。

## 1. 复核口径

本文把结论分为：

- **已修复并复验**：源码、自动化测试和真实 bugreport 均覆盖。
- **已修复，合成验证**：实现和测试完成，但最初提到的特定真机文件或行号不在当前样本中。
- **兼容性保留**：原输出受 CLI 或 v1 HTML 冻结约束，修复放在新增选项或 v2 路径。
- **待证据**：没有已登记格式或公开数据支持，不生成推测值。

本轮使用了 `/Users/cxl/Developer/Test/` 下的 madrid、HUAWEI 原始 ZIP，并从连接的 Pixel 7 Pro 抓取了一份新 bugreport。真实报告、原始日志和导出文件均只用于本地验证，本文不收录设备序列号、包名清单或原始隐私日志。

`qwen4-max` 未执行：Kimi Code CLI 2.3.3 实测返回 `Model "qwen4-max" is not configured in config.toml`，用户随后确认当前设备上的 qwen 暂不可用。本文结论来自源码检查和本地真实数据复核；指定模型的独立复核仍待模型可用后执行。

## 2. 最终结论概览

| 原始项 | 判定 | 当前结论 |
|---|---|---|
| 1. records/v1 丢现代行，findings 空转 | 确认 | 已修复；madrid 的现代 wl/kwl/fg/st/wr 已投影，主规则只剩充放电样本不足 |
| 2. pwi 核心组件缺失、低覆盖无提示 | 确认 | 已修复；组件映射、模型审计、低覆盖和异常提示已进入 JSON/HTML/AI |
| 3. pwi.cell 异常值直出 | 确认 | 已修复；原值保留，但质量降级、异常表隔离，不再进入正常占比排名 |
| 4. B-KWL-SESSION 跨 pool/UID 错配 | 原因需按 AOSP 修正 | 采用全局状态位＋首次 holder 归因；不使用 release 的池索引重归属，歧义和右删失显式标记 |
| 5. 多张表 /Hr 未折算 | 确认 | v2 已统一小时分母；复核又修正 v21+ userspace wakelock 的 Total Duration 分子口径 |
| 6. B 类规则语义盲区 | 确认 | wr/Ewa 分源、阈值配置、di doze、mild 档位和 JBC 指标类别均已补齐 |
| 7. 大 ZIP 预算与入口不统一 | 确认 | checkin 命令共享流式读取和预算入口；600 MiB 声明式主条目默认预算实测通过 |
| 8. 好数据只在 HTML | 确认 | 导出 `bh-tables.json`，AI 接入核心 Top、history 摘要、功耗事实和厂商端点值 |
| 9. 输入、身份和错误契约不一致 | 大体确认 | 统一 checkin/ZIP 输入及预算；JSON 产物携带 source_id；同内容自比合法，跨身份仍拒绝 |
| 10. 版本门不醒目 | 确认 | 顶层及子命令 help 标出 legacy、版本门和现代替代命令 |
| 11. history-parse 错误刷屏/退出码 | 确认，但有冻结边界 | 新增 `--strict`；默认 Go 兼容面保持不变，现代分析引导至 history-events |
| 12. 厂商覆盖、zero-emit、GUI/CLI 不一致 | 确认主要链路问题 | 小米容错、嵌套 ZIP、notes、GUI 开关和 AI 厂商摘要已接通；MIUI 时段功耗仍待格式证据 |
| 13. window 与时区误导 | 确认 | 窗口类型和放电窗口分离；新增独立 `--display-timezone` 并实测 `+0800` |

## 3. 逐项定位与修复方案

### 3.1 现代 records/v1 投影与 findings 输入

**原始现象**：解析器已有 `wl/kwl/fg/st/wr` 等记录，但 records/v1 没有对应指标；capability 仍显示 complete，调用方无法区分“解析成功”和“实际投影”。

**源码根因**：多个投影分支仍有 `11..=21` 门，现代字段定义和聚合逻辑已经登记但未进入 records/v1。`history-records` 是另一种逐 token 事件契约，不能用它是否生成聚合指标判断 analyze 投影是否丢失。

**修复**：

- 将已登记类别的投影门扩展到 `11..=36`，补齐 `wl/st` 字段及聚合。
- 输出 `app.wakelock`、`app.foreground`、`app.state_time`、`system.kernel_wakelock`、`system.wakeup_reason` 等规则输入。
- `capability-detail.json` 升级为 `capability-detail/v2`，每类包含 `layout_status` 和独立 `projection {status, raw_count, emitted_count, dropped_count, reason_code}`。
- 保持 `history-records` 的 `*.history.*` 逐事件边界，不把聚合指标混入该契约。

**真实复验**：madrid 原 ZIP 产出 671 条主记录，其中 `app.wakelock=111`、`system.kernel_wakelock=149`、`app.foreground=12`、`app.state_time=62`、`system.wakeup_reason=10`。capability 中 wl、kwl、st、fg、wr 的 raw/emit 数量一致。主 findings 不再出现原来的 5 条输入缺失；当前只有 `B-CHG-ANOMALY` 和 `B-DSG-RAPID` 因充放电步记录不足而显式跳过。

### 3.2 pwi 组件映射和模型覆盖可信度

**原始现象**：15 个具名组件只剩 7 个，4 个 `???` 被当成最终名称；低覆盖仍正常输出 TopN。

**修复**：

- 补齐 CPU、camera、audio、video、sensors、GNSS、memory、ambient 等映射。
- `???` 保留为 `power.use.unknown`，用 `raw_occurrence` 区分原始行，不虚构 AOSP 枚举名。
- 新增 `model_total_mah`、`app_power_sum`、`discharge_total_mah`、`coverage_ratio`、`app_to_discharge_ratio` 和 `component_issues`。
- `coverage_ratio` 明确定义为 `app_power_sum / pws model_total`；`app_to_discharge_ratio` 单独表达与 dc 的关系，不把 `Σapp`、`pws`、`dc` 错当成守恒等式。
- 覆盖率低于 0.3 时生成 `POWER_MODEL_LOW_COVERAGE`，HTML 明示排名只代表已上报 UID 模型值。

**真实复验**：连接 Pixel 的模型总量 1537 mAh、dc 1578 mAh、UID 汇总约 50.64 mAh，覆盖率约 3.29%，已输出低覆盖警告。madrid 的 15 个具名组件及 4 个 unknown 均保留。

### 3.3 pwi.cell 异常值和警告闭环

**原始现象**：异常大值直接成为 mAh 和百分比，parse 仍为 complete 且无 warning。

**修复**：

- 对负值、组件值超过 pws/电池容量参照、UID 汇总超过参照进行确定性检查。
- 原始数值保留用于审计，但记录 `quality.evidence=low` 和结构化 warning。
- 异常组件移出正常百分比排名，进入独立异常表。
- 功耗事实和 AI warning 使用同一审计结果。

**复核新发现**：初版只把组件异常放进 `component_issues`，导致 HUAWEI 样本出现 `quality_evidence=low` 但 `model_audit.warnings=[]`。现已按异常类型补齐 warnings，无低覆盖时也会输出组件异常警告。

**真实复验**：当前 madrid 样本的 cell 为 206 mAh、pws 为 82.8 mAh，已标 `POWER_COMPONENT_EXCEEDS_REFERENCE`；HUAWEI 的 unacc 为 1821 mAh、pws 为 1699 mAh，也已进入 warnings。最初报告中的 369517575 mAh 特定样本未在当前目录中出现，因此精确行值未复现，等价异常路径已验证。

### 3.4 B-KWL-SESSION 的 w 语义

**原始判断**：应把每个 pool/UID 当独立锁会话配对。

**源码与 AOSP 复核**：`w` 对应 `HistoryItem.STATE_WAKE_LOCK_FLAG` 全局状态位；`wakelockTag` 是附加的 holder 标签。`printBitDescriptions` 在状态位未变化时还可输出裸 `w=` 标签更新。pool 索引是标签字典索引，不足以证明独立的 per-pool 会话。

AOSP 参考：[BatteryStats.java 状态位](https://github.com/aosp-mirror/platform_frameworks_base/blob/android-15.0.0_r1/core/java/android/os/BatteryStats.java#L1927)、[printBitDescriptions](https://github.com/aosp-mirror/platform_frameworks_base/blob/android-15.0.0_r1/core/java/android/os/BatteryStats.java#L6852-L6890)。

**修复**：

- 按全局 held 状态重建区间，保留首次取得者作为标签归因。
- release 的 pool/UID 不用于替换 start holder。
- 裸 `w=` 作为标签更新；RESET/START、OVERFLOW、解析跳过和 orphan release 进入显式边界或 PARTIAL_DATA。
- 负 UID、未解析池和无法归属的区间不冒充应用持锁。
- 输出 `attribution_scope=global_flag_initial_holder`、pool 证据、artifact 和 censored 状态。

**真实复验**：madrid 仍有一条约 4.08 小时信号，但它是 `censored=1` 的右删失全局区间，start/end 标签均为 pool 393；不能把它直接解释成“已证实某 UID 连续持锁 4.08 小时”，也没有证据表明它由跨 UID release 错配产生。最初提到的旧 checkin 第 3103/3311、89480/93236 行与当前文件不对应，精确旧样本回归仍需原文件。

### 3.5 bh-report-data 的 /Hr 列

**修复**：

- v2 corrected 路径统一使用 `battery.time.battery_realtime_msec / 3600000`。
- Count/Hr、Duration/Hr、CPU 时间/Hr 等共享同一分母。
- 缺分母或 CPU 功耗依据时显示 `N/A`，不补 0。
- v1 默认 HTML 继续走冻结旧路径。

**复核新发现**：userspace wakelock 的 v21+ Total Duration 展示 `total_ms`，初版 Duration/Hr 却使用 `duration_ms`。现已仅在 corrected 路径改用与 Total Duration 相同的 `total_duration` 分子；legacy 分支保持原值。

**真实复验**：madrid 首行 Total Duration 为 30.018 秒，窗口为 2.851864 小时，Duration/Hr 为 10.525 秒；Count 1 对应 Count/Hr 0.35064784。history 的 Device State、Scheduled Job、Wakeup Reason 等表也使用各自 summary 窗口折算。

### 3.6 B 类规则和 JBC 语义

- **B-WAKEUP-STORM**：wr 与 Ewa 分别计数、分别过阈值，不把内核唤醒与应用唤醒闹钟合并凑数；输出 wr_count、ewa_count、窗口起止和 Top 事件占比。
- **复核新发现**：内核 wr 的 `top_uid=0` 会把无应用归属误读成 root。现仅对 `app_ewa` 输出 top_uid/top_uid_count/top_uid_share；`kernel_wr` 改为 `top_reason` 与 top_event_count/top_event_share。
- **阈值**：主 findings 和 history-findings 共用严格 JSON `--rules-config`，未知规则、未知字段、非有限数和越界值失败；默认常量不变。
- **B-DOZE-INTRUSION**：除 Sd 外支持 `di=full`、`di=light`；madrid 的 history summary 已出现 full doze 区间。
- **B-SCREEN-OFF-DRAIN**：增加可配置 mild 档，保留 standard 档。
- **JBC**：`stop_reason_share` 顶层总量标为 `metric_kind=distribution_total`、`not_applicable_reason=distribution_total_not_ratio`；列表项仍是 ratio，避免把分布总数误当零分母比例。

### 3.7 大 ZIP、流式 checkin 和预算入口

**修复**：

- 标准声明式 ZIP 通过 main_entry 定位主报告，流式扫描并计算原主条目 SHA，只物化 checkin 段。
- 直接处理原 ZIP 可保持 source_id，不再要求手工切 checkin.txt。
- 功耗、比较、job、JBC、history、export、AI 等 read-time 命令统一接受 `--max-uncompressed-mb 1..=8192`。
- 需要完整报告、包 dump 或 shared UID 标签的命令先走完整解析；只在 InputLimit 时使用能力明确的快速路径，避免改变小文件输出。
- 路径、条目数、符号链接、压缩比和身份校验保持 fail-closed。

**真实与合成复验**：

- madrid、HUAWEI、Pixel 原 ZIP 均直接执行成功。
- 本地合成 ZIP 的主条目为 600 MiB，包含 main_entry 声明，压缩比约 39.8；默认预算和显式 8192 MiB 均成功，两次 source_id 相同。
- 全零高压缩比样本仍被压缩比防护拒绝，说明安全门未因流式路径被取消。
- 无声明的超大主条目仍走完整解析并受单条目预算限制，这是兼容回退路径；标准现代 bugreport 的声明式路径已覆盖本次目标。

### 3.8 结构化表格和 AI 选择

**修复**：

- HTML 导出同步生成 `bh-tables.json`，manifest 记录文件名及 SHA-256。
- AI 增加功耗事实、应用 wakelock/CPU、内核 wakelock/wakeup Top、history summaries。
- job-pairs JSON 增加 `read_time` 身份元数据；loader 校验 source_id 和 report_version。
- AI 的 Job 在同一审计优先级内按 total_time_msec 降序，可用 `--max-job-rows 0..64` 调节。
- 厂商数据以独立 `vendor_reported` 摘要输出，包含首末时间/值、单位、样本数及 `calibrated=false`。

**真实复验**：madrid 的 AI history 部分有 `findings_total=2`、两条 rows 和一段 summary；job-pairs 有 18 条记录并可回挂原 case；JBC 可直接读取该 JSON。厂商 report case 的 AI 摘要含 SOH、满充容量、循环次数、电流、电压、SOC 等 12 条优先序列，26 条序列标记为 vendor_reported。

### 3.9 输入身份与错误契约

- `power-window` 同一文件或相同内容自比使用 `identity_mode=same_source_content`，不再误报 fingerprint 缺失。
- 不同内容且无法建立身份时仍拒绝，不用 fingerprint 猜测掩盖身份不确定性。
- 手工切出的 checkin.txt 会生成不同 source_id；export/AI 会拒绝把它挂到原 ZIP case。错误 message 已包含 expected/actual source_id，推荐直接使用原 ZIP。
- read-time 输入先校验产物内 source_id，旧 JSON 缺身份时要求重新生成，不猜 canonical path。
- 当前源码不存在名为 `real-time` 的子命令；该项需要实际命令名和复现输入，不能据此修改不存在的接口。

### 3.10 版本门与 history-parse

- 顶层 help 和子命令说明标出 legacy/Go 兼容命令及现代替代命令。
- `history-parse` 默认 stdout、exit 0 和 Go 风格错误文本保持兼容。
- 新增 `--strict`：解析错误聚合成一个 ErrorObject，写 stderr 并 exit 2；错误详情最多保留 32 条。
- 复核发现 package-list/package-mapping 旧警告仍混用纯文本，现已在 strict 下聚合为一个 `severity=warning` 的 ErrorObject，详情同样有界；默认打印分支保持原样。
- madrid 实测 strict stderr 只有两条 JSON：391 条包警告的 warning 对象和 484 条解析错误的 error 对象，exit 2。默认 stderr 逐字节一致。
- 同一版本的默认 stdout 连续运行会出现相同数值行的顺序差异，属于 legacy 摘要既有哈希遍历非确定性；本轮未改该展示排序，现代结构化命令使用确定性顺序。

### 3.11 厂商链与 macOS 对齐

- 小米 CSV 改为列级容错：非法数字只丢该字段采样，其他有效列继续转换。
- probe 支持 charge_logger.tar 内嵌 ZIP 的登记资产发现。
- probe 禁用、未命中、失败、超时及 unsupported 均写入 notes；成功时 notes 可为空。
- macOS Home 的厂商开关默认开启并真实传递，MainWindow 不再固定 `vendor:false`。
- madrid 实测 `bh-vendor-convert probe` 命中 `xiaomi.mca`，完整 `report` 返回 `vendor_applied=true`。
- MIUI `power_log` 当前只登记资产发现及 `unsupported`；在没有已验证公开格式前，不生成单 bugreport 时段 per-app mAh。
- bugreport 内公开且已验证的数据可进入内置适配器；其他私有或不可获得的数据通过独立厂商扩展/sidecar 接入，并保留来源、单位和未校准标记。
- `wakeup-reason --device` 对已登记设备已有实际码表解码；未登记设备现在输出 `decoded=false` 警告并保留原值。该项不是“所有设备都无效”。

### 3.12 window 与时区

- 主 summary/findings 的 `window_kind=record_time_bounds`，明确它是记录时间戳 min/max。
- history-findings 使用 `window_kind=history_event_bounds`。
- 放电窗口单独表示；可由放电步或 `battery.time.battery_realtime_msec` 提供，不能与记录跨度混称。
- `--timezone` 仍只用于厂商转换；`--display-timezone` 独立控制 v2 报告展示。
- madrid 使用 `--display-timezone Asia/Shanghai` 后，history summary 起止均为 `+0800 CST`；实时秒数表继续保留 realtime 口径。

## 4. 对改进建议的采纳结论

| 建议 | 结论 | 说明 |
|---|---|---|
| S-P0-1 重写 B-KWL 配对键 | 调整采纳 | 按 AOSP 全局状态位建模，未采用 per-pool/per-UID 栈；禁止 release 重归属 |
| S-P0-2 修 /Hr | 采纳 | 同分母、缺值 N/A；真实复核又修正 userspace Total Duration 分子 |
| S-P0-3 pwi 映射、异常和覆盖门 | 采纳 | unknown 不猜名；原值保留并降级；覆盖率不是强行守恒断言 |
| S-P0-4 Wakeup Storm 可解释字段 | 采纳并修正 | wr/Ewa 分源；UID 仅用于 Ewa，wr 输出 top_reason |
| S-P1-1 对齐投影与能力状态 | 部分采纳 | 主 records/v1 已补齐；history-records 保持逐事件契约，不混入聚合指标 |
| S-P1-2 流式与预算统一 | 采纳 | 原 ZIP 直读、统一预算入口，安全门保持 |
| S-P1-3 结构化表格与 AI | 采纳 | 采用 export/report 生成 bh-tables.json，未新增重复 tables 子命令 |
| S-P1-4 小米容错、GUI 和 SOH 交叉提示 | 采纳 | 已有真实 madrid 转换与 AI 摘要证据 |
| S-P1-5 di 与 mild 档 | 采纳 | 默认 standard 不变，可配置 mild |
| S-P2-1 输入、身份和错误统一 | 部分采纳 | 统一输入和身份校验；切段文件保持不同 source_id，拒绝不安全回挂 |
| S-P2-2 清理旧 parser | 兼容性采纳 | 标 legacy、提供 strict；默认旧输出不能为修错而破坏冻结契约 |
| S-P2-3 MIUI 单报告时段 mAh | 暂缓 | 当前只有资产发现证据；需要可验证格式和真实样例，私有数据走独立扩展 |
| S-P2-4 元信息、码表和展示时区 | 采纳 | JBC、window、unsupported decoded 警告及 display-timezone 已落地 |

## 5. 验证记录

- `cargo fmt --all -- --check`：通过。
- `cargo test -p bh-output`：318 项通过。
- `cargo test -p bh-cli`：11 项通过，包括 strict 诊断 JSON 类型与 32 条详情上限。
- `history-parse` madrid 实测：默认 exit 0，strict exit 2；strict stderr 为两条 ErrorObject JSON，无纯文本混写。
- `cargo build --release --bin bhistorian --bin bh-vendor-convert`：通过。
- macOS `tools/build_macos_app.sh`：通过；`codesign --verify --deep --strict` 通过。
- v1 冻结样本：新旧 records.jsonl 和默认 report.html 均逐字节一致；HTML 261138 字节，SHA-256 为 `42e79fb59073bf298d33a3ad9d674ead0754b75200efea60715dd7a6c3cff62e`。
- madrid：analyze/findings/power-use/history-findings/report/AI/job-pairs/JBC 均完成真实调用。
- HUAWEI：analyze/findings/power-use 完成；覆盖组件异常 warning 路径。
- Pixel 7 Pro：新抓取 bugreport 的 analyze/findings/power-use/history-findings/AI 均完成；覆盖低功耗模型覆盖率和现代 AOSP 数据。
- `bh-checkin` 测试目标仍受仓库未签入 `testdata/bugreport/synthetic-job-pairs.txt` 阻断；新增功耗警告行为已由可执行的 bh-output 回归覆盖。
- 厂商转换器既有完整测试仍有依赖未签入 `testdata/vendor/convert/mca-synthetic` 的用例，不能把这些用例记为通过。

## 6. 仍需跟进

1. `qwen4-max` 可用后，使用本文和当前 diff 做独立只读复核；本轮没有指定模型的结论。
2. 原始 369517575 mAh 样本、旧行号样本及 lhasa/xiaomi15 文件若需逐项销号，需要对应原文件；当前 madrid 文件已覆盖主要共享路径。
3. 原生 UI 点击复验需要系统 Computer App Access；当前只完成构建、签名、HTTP 流水线和代码路径验证。
4. MIUI 私有功耗格式的时段归因需要另行提供可验证样本或独立扩展，不把资产存在等同于格式已支持。
5. legacy `history-parse` 的默认摘要存在同输入多次运行的行序非确定性；现代任务使用 history-events/history-findings，默认 Go 展示面留待独立兼容性决策。
