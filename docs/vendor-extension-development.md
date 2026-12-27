# 厂商扩展接口开发与约束规范（v1）

> 面向读者：后续要为新厂商/新私有电源格式做适配的工程师、厂商侧对接工程师，以及维护扩展数据在 case / 查询 / 报告链路展示的开发者。
> 本文定义**正式对外契约**与**仓库内参考转换器/宿主接口**两层边界，并列出后续开发必须遵守的红线与验收清单。
> 依据代码与契约文件：`bhistorian/contracts/vendor-extension-v1.schema.json`、`bhistorian/crates/bh-vendor/src/lib.rs`、`bhistorian/adapters/vendor-input/src/lib.rs`、`bhistorian/crates/bh-vendor-convert/`、`bhistorian/crates/bh-cli/src/pipeline.rs`。

---

## 1. 最高原则与两层接口边界

### 1.1 三条不可动摇的总原则

1. **厂商产物是数据，不是代码**。
   - 工具**不加载、不执行**任何厂商提供的动态库（`.dll`/`.so`/`.dylib`）、原生 ABI 插件、WASM 模块或脚本插件。
   - 进程内运行的只有随工具构建、经过代码审核的可信适配器 `vendor-input`；厂商或外部转换器交付给工具的只是一份 JSON **数据文档**，必须按不可信输入做 schema 校验、预算限制、只读处理与确定性拒绝。
2. **扩展数据走独立旁路，不污染 `records/v1`**。
   - `records/v1` 是 BH 兼容规范投影，保持冻结；厂商值**严禁写入 `records.jsonl`**（`vendor-input` 的 `SourceAdapter::parse_unit` 必须 **zero-emit**：向 `RecordSink` 输出 0 条记录，返回 `records_emitted: 0`）。
   - 实际进入 case 的路径是类型化摄入通道：`VendorInputAdapter::ingest` → `bh-extract` 薄委托 → `bh-engine`（`analyze_with_vendor`）→ `CaseBuilder::set_vendor_extension`，封存为 case 目录内独立旁路文件 `vendor-extension.ndjson`。
3. **诚实标注证据等级，不跨 `nature` 混算**。
   - 厂商扩展数据一律 `nature = "vendor_reported"` 且 `calibrated = false`（契约强制，校验拒绝其它取值）。
   - 展示时必须可见标注「厂商上报·未独立校准」；**禁止**升格为 `measured`、**禁止**与 `estimated`（AOSP 模型 mAh）或 `measured`（库仑计）求和、求占比分母、同轴归一化或拼成同一条线。

### 1.2 两层接口分别是什么、谁该用哪一层

| 层 | 名称与位置 | 定位与稳定性 | 谁来使用 |
|---|---|---|---|
| **对外正式接口**（厂商对接的唯一契约） | `vendor-extension/v1` 数据契约：`bhistorian/contracts/vendor-extension-v1.schema.json`；通用摄入适配器：`bhistorian/adapters/vendor-input`（核心校验在 `bh-vendor` crate 的 `bh_vendor::ingest_bytes` / `VendorExtension::validate`） | **这是厂商对接定义的接口本体**。自描述 JSON 文档 + `schema_fingerprint` + 单位/时钟/区间/缺口约束 + 必填 `provenance` + 确定性预算与校验。 | 任何厂商或外部团队想让自己的私有电源数据进入工具：自行用任意语言把数据转换成符合本契约的 JSON 文件即可，**零 Rust 依赖、零 ABI、不依赖参考转换器**。 |
| **契约外参考转换器 + 宿主进程协议**（仓库内便利实现） | 参考转换器 `bh-vendor-convert`（独立可执行文件，`bhistorian/crates/bh-vendor-convert/`）；宿主调用方 `bh-cli`（`pipeline.rs`） | **不是对外接口的一部分，不享有编译期可信地位**。方便用户把已知格式（当前 `xiaomi.mca`）自动转成 sidecar。`bh-cli` 只通过**子进程 CLI**调用它（外加文件产物），绝不 `use` 链接它。 | 仓库内新增/维护参考格式族解码器的开发者；需要调试或替换子进程转换器的高级用户。 |

**架构硬约束（CI 与评审会卡）**：
- `bh-cli` / `bh-engine` / `bh-store` / `bh-query` 的 `Cargo.toml` **禁止新增对 `bh-vendor-convert` 的 crate 依赖**。只能像 `pipeline.rs` 那样通过 `std::process::Command` 子进程调用可执行文件。
- `bh-vendor`（契约 crate）只依赖 `bh-domain`、`serde`/`serde_json`、`schemars`、`sha2` 这类基础库；**禁止依赖 `bh-engine`、`bh-store`、`bh-query`、UI/输出 crate**。
- `vendor-input` 适配器只依赖 `bh-adapter-api`、`bh-vendor`、`bh-source`、`bh-domain`；**禁止依赖 `engine` / `store` / `query` / UI**。
- 修改依赖后必须逐项核对上述依赖方向约束，确认没有引入反向依赖。

---

## 2. 正式数据契约 `vendor-extension/v1` 全字段规范

### 2.1 严格字段规则（多一个字段都会被拒绝）

契约的所有结构体（`VendorExtension`、`VendorProvenance`、`VendorSeries`、`VendorSample`、`VendorGap` 以及 case 内 canonical 首行 `VendorHeader`）在 Rust 中均标注 `#[serde(deny_unknown_fields)]`，且 JSON Schema 均为 `"additionalProperties": false`：

- **多写任何一个 schema 未定义的字段，都会在反序列化阶段被拒绝**（报 `INPUT_CORRUPT`）。不要自作主张添加 `"comment"`、`"device_model"` 等自定义顶层或子级字段。
- 缺必填字段同样报 `INPUT_CORRUPT`（`Option` 字段也显式声明为必填键时按 schema `required` 列表给值，如 `section_name` 是 `required` 但类型允许 `string | null`，必须显式给出键）。
- 未知枚举值（`format`/`nature`/`calibrated`/`clock`/`epoch`/`unit`/`source_form`）一律拒绝。

### 2.2 顶层字段表（`VendorExtension`）

| 字段 | JSON 类型 | 必填 | 强制校验规则（来自 `bh-vendor/src/lib.rs`） |
|---|---|---|---|
| `format` | string | 是 | 必须精确等于 `"vendor-extension/v1"`。 |
| `schema_fingerprint` | string | 是 | 必须匹配 `^[0-9a-f]{64}$`，且等于工具当前编译内嵌的 `bhistorian/contracts/vendor-extension-v1.schema.json` **文件原始字节**的 SHA-256（64 位小写 hex）。不等报 **`SCHEMA_FINGERPRINT_MISMATCH`**（退出码 2 类输入错误码）。**注意是按文件字节（含换行符）求哈希，不是重新格式化后的 JSON**。 |
| `vendor_id` | string | 是 | 稳定非空标识（`trim()` 后不能为空），如 `"xiaomi"`、`"huawei"`、`"synthetic-vendor"`。仅作来源标识，工具不靠它决定解析逻辑。 |
| `adapter_version` | string | 是 | 非空字符串（`trim()` 非空），整数主版本语义描述；参考转换器填 `env!("CARGO_PKG_VERSION")`（即 workspace `0.1.0`）。自行实现转换器时填你自己的适配器版本字符串并保持稳定可追溯。 |
| `provenance` | object | 是 | 见 §2.3。 |
| `nature` | string | 是 | 必须恒为 `"vendor_reported"`（单 variant 枚举，schema 层与代码双重强制）。 |
| `calibrated` | boolean | 是 | 必须恒为 `false`（bool，不是字符串）。传 `true` 报 `INPUT_CORRUPT`。 |
| `series` | array | 是 | 长度必须 ≥1 且 ≤ **256**；数组内各元素 `metric_name` **不得重复**。元素结构见 §2.4。 |

### 2.3 `provenance` 子字段表（`VendorProvenance`）

| 字段 | 类型 | 必填 | 规则 |
|---|---|---|---|
| `source_form` | string | 是 | 二选一：`"bugreport_section"`（数据来自 bugreport 内厂商私有 section/成员）或 `"sidecar_file"`（随报告独立提供的 sidecar 文件）。 |
| `section_name` | string \| null | 是（键必须出现） | `source_form = "bugreport_section"` 时：**必须为非空非空白字符串**（通常填私有产物名/成员标识），否则 `INPUT_CORRUPT`。`source_form = "sidecar_file"` 时：规范约定填 `null`（代码也允许非空非空白字符串，但不允许空字符串 `""`）。 |
| `sample_origin` | string | 是 | `trim()` 后非空。样本来源标识：`synthetic_sanitized`（合成脱敏样本）或真机设备代号/型号标识。通过参考转换器 `--sample-origin` 传入时**不得含任何空白字符**（转换器 CLI 门直接拒 exit `2`）。 |
| `collected_at` | string | 是 | `trim()` 后非空的采集时间描述。**红线：必须是样本数据自身固有的时间信息，严禁填程序运行时的当前时间 `now()`**（违反确定性契约）。通过参考转换器 `--collected-at` 指定时格式强制为 **`YYYY-MM-DDTHH:MM:SSZ`**（20 字符秒精度 UTC，带 `Z`；不接受 `+08:00` 偏移写法，请预先换算成 UTC）。 |

### 2.4 `series[]` 单条序列字段表（`VendorSeries`）

| 字段 | JSON 类型 | 必填 | 规则 |
|---|---|---|---|
| `metric_name` | string | 是 | `trim()` 非空；同一文档内唯一。建议小写点分层命名（如 `<family>.<metric>`）。工具的 UI `series_id` 由工具按 `"{metric_name}\|{source_id}"` **派生**，不在输入里传 `series_id`（传了会因多余字段被拒）。 |
| `entity_ref` | string | 是 | `trim()` 非空。schema 约定形态为 `hardware:battery`、`package:<包名>` 或 `uid:<uid 数字>`（代码强制非空，展示与分组建议使用上述清晰前缀；整机硬件电池用 `hardware:battery`）。 |
| `unit` | string | 是 | 必须在登记的 **15 项 `VENDOR_UNITS` 词表**内（见 §2.5 完整表），否则 `INPUT_CORRUPT`。禁止自造 `"mV"` 以外的大小写变体或自由文本单位。 |
| `clock` | string | 是 | 时间域四选一：`"wall_clock"`（墙上时间）、`"elapsed_realtime"`（Android elapsedRealtime，含深度睡眠）、`"uptime"`（Android uptime，不含深度睡眠）、`"kernel_monotonic"`（内核单调时钟）。不同时间域不得互相替代或混轴算差。 |
| `epoch` | string | 是 | 固定 `"unix_us"`（纪元与 `t` 单位契约：epoch 微秒整数 i64）。原始日志若是相对秒/毫秒或本地民用时间，转换器必须在解码阶段借助可靠锚点与时区换算为 epoch µs 的 `t`，**不能拿抓取当前时间凑锚点**。 |
| `valid_from` | integer (int64) | 是 | 有效区间起点（epoch µs），必须 `valid_from <= valid_to`。 |
| `valid_to` | integer (int64) | 是 | 有效区间终点（epoch µs），必须 `>= valid_from`。 |
| `samples` | array | 是 | **非空**（`[]` 会被拒绝，无样本的序列必须在组装时丢弃，参考组装器会丢弃空序列并写 warning）；长度 ≤ **100,000**；全部 `series` 的 `samples` 总数 ≤ **1,000,000**。元素见 §2.6。 |
| `gaps` | array | 是 | 缺口声明数组（无缺口给 `[]`，不可省略键）。元素 `{from, to, reason_code}`，见 §2.7。**禁止用补 0 样本冒充缺口**。 |
| `reason_code` | string | 是 | series 级原因码，必须是 `RegisteredReason` 12 个登记码之一（见 §2.8）。厂商扩展序列通常用 `"VENDOR_EXTENSION"` 或 `"UNCALIBRATED"`。 |

### 2.5 15 项登记单位（`VENDOR_UNITS`）与展示换算精确表

契约 `unit` 只接受下表左列字符串。`samples[].value` 必须是以该单位缩放表示的 **JSON 整数（`i64`）**。页面显示换算（`bh-output/src/format_value.rs::convert_vendor_value`）如下：

| `unit` 字符串 | 物理量含义 | `value` 整数缩放 | 页面数值换算公式 | 显示单位与说明 |
|---|---|---|---|---|
| `uA` | 电流（微安） | 1 µA | `value / 1000` | `mA`（最多 2 位小数） |
| `mA` | 电流（毫安） | 1 mA | `value` | `mA`（最多 1 位小数） |
| `mAh` | 电量（毫安时） | 1 mAh | `value` | `mAh`（最多 2 位小数） |
| `uAh` | 电量（微安时） | 1 µAh | `value / 1000` | `mAh`（最多 2 位小数） |
| `uV` | 电压（微伏） | 1 µV | `value / 1000` | `mV`（最多 2 位小数） |
| `mV` | 电压（毫伏） | 1 mV | `value` | `mV`（最多 1 位小数） |
| `mOhm` | 电阻/内阻（毫欧） | 1 mΩ | `value` | `mΩ`（最多 1 位小数） |
| `deci_celsius` | 温度（0.1 摄氏度） | 0.1 °C | `value / 10` | `°C`（固定 1 位小数，如 `25.0 °C`） |
| `percent` | 百分比（1% 精度） | 1 % | `value` | `%`（最多 2 位小数） |
| `deci_percent` | 百分比（0.1% 精度） | 0.1 % | `value / 10` | `%`（最多 1 位小数，常用于 SOH/RSOC 千分比） |
| `centi_percent` | 百分比（0.01% 精度） | 0.01 % | `value / 100` | `%`（最多 2 位小数，如 `7850` → `78.50%`） |
| `count` | 次数/计数 | 1 次 | `value` | `次`（整数千分位格式化） |
| `us` | 时长（微秒） | 1 µs | `value / 1000` → ms | 可读时长（按 ms 格式化，如 `1.5 s` / `12m 3s`） |
| `ms` | 时长（毫秒） | 1 ms | `value` | 可读时长（按 ms 格式化） |
| `s` | 时长（秒） | 1 s | `value * 1000`（饱和乘法防 i64 溢出） | 可读时长（按 ms 格式化） |

**单位与符号约定开发要求**：
- **先乘除后取整必须在转换器里确定**：契约只收整数 `value`。原始浮点数（例如 `3.8765 V` 原始 float V）应在转换器中按声明单位缩放后用明确的舍入规则转成整数 `uV = 3876500`（不要截断丢失精度后又声明 `mV`）。禁止把 `f64` 浮点序列化进 `value`（`serde` 解析 `i64` 失败直接拒绝）。
- **禁止用 `f64` 累加样本值**：累加功率/电荷/计数时用整数或定点整数运算，最后统一缩放（Design §14）。
- **符号约定必须一致并在文档/report 声明**：例如电流到底是「放电正/充电负」还是「充电正/放电负」，必须在格式族文档和转换报告 `SeriesReport.sign_convention` 中写清，组装时统一（参考 `xiaomi.mca` 的转换约定）。
- **改词表 = 改契约**：给 `VENDOR_UNITS` 增删任何一项都会改变 `vendor-extension-v1.schema.json` 内容与指纹，必须走 §7 契约演进流程，不能在某个格式族里私自塞一个不在词表的新单位字符串。

### 2.6 `samples[]` 采样点规则

- 元素结构 `{"t": <int64>, "value": <int64>}`（恰好这两个键，多键拒绝）。
- `t`：epoch 微秒整数；必须满足 `valid_from <= t <= valid_to`（闭区间，越界一条即整条 series 校验失败 `INPUT_CORRUPT`）。
- `t` 顺序：必须**单调不减**（`samples[i].t >= samples[i-1].t`，代码允许相等时间戳，但建议解码器同 series 同刻去重或按规则合并，避免歧义点）。乱序样本必须先由解码器排序后再输出。
- `value`：`i64` 整数，单位按 §2.5 缩放；不允许浮点字面量（如 `123.0`）、不允许 `null`、不允许字符串数字。

### 2.7 `gaps[]` 缺口声明规则

- 元素结构 `{"from": <int64>, "to": <int64>, "reason_code": "<登记码>"}`（恰好三个键）。
- 区间约束：`from <= to`，且 **`from >= valid_from` 且 `to <= valid_to`**（缺口必须落在 series 声明的有效时间区间内，越界拒绝）。
- `reason_code`：必须能被 `bh_domain::quality::RegisteredReason::from_code` 识别（见 §2.8 表），**禁止写自由英文/中文句子**（如 `"sensor reset at noon"` 会直接被拒）。人类可读的细节放在转换报告的 `not_emitted` / `warnings` 中，sidecar 里只放登记码。
- 语义：缺口表示「这段区间没有可信采样」，图表按 gap 断线/标记，不把缺口前值线性插值穿过缺口，也不把缺口当 0。

### 2.8 12 个登记原因码（`RegisteredReason`）完整词表

`series.reason_code` 和 `gaps[].reason_code` 只允许下表 12 个大写代码（定义在 `bh-domain/src/quality.rs`，不在 `error-codes.json` 的进程错误码表里，二者不要混淆）：

| 代码 | 含义 |
|---|---|
| `PARTIAL_DATA` | 字段/数据部分缺失（多段日志漏采等部分覆盖场景可用） |
| `ESTIMATED_TIMESTAMP` | 时间戳为估算值（非精确记录时刻） |
| `TIMEZONE_DEFAULTED` | 时区缺失默认 UTC（注意：参考转换器对需要本地时区的解码**不默认时区**，只有明确符合登记语义时才用此码） |
| `UNSUPPORTED_FORMAT` | 格式不受支持 |
| `TRUNCATED` | 数据被截断（如缓冲溢出、提前结束） |
| `VENDOR_EXTENSION` | 厂商扩展字段（厂商 sidecar series 最常用） |
| `DERIVED_COMPUTATION` | 由推导/积分等计算得出 |
| `INSUFFICIENT_SAMPLES` | 样本不足 |
| `UNCALIBRATED` | 未经校准（厂商自报未独立校准语义吻合） |
| `VERSION_INFERRED` | 版本由兼容推断 |
| `VERSION_UNREGISTERED` | 版本未登记（`reportVersion` 超出登记域或该类别此版本无布局） |
| `LAYOUT_UNVERIFIED` | 布局未取证（AOSP 写出点未取证，`evidence_status=unverified`） |

---

## 3. 预算上限、校验错误码与身份派生规则

### 3.1 硬预算常量（`bh-vendor/src/lib.rs`）

| 常量 | 值 | 超限行为 |
|---|---|---|
| `VENDOR_MAX_FILE_BYTES` | `8 MiB`（8,388,608 字节） | sidecar JSON 文件字节数超过上限 → `INPUT_LIMIT`。宿主摄入时取 `min(budget.max_total_bytes, VENDOR_MAX_FILE_BYTES)`（默认 `SourceBudget.max_total_bytes` 为 512 MiB，因此有效上限就是 8 MiB）。 |
| `VENDOR_MAX_SERIES` | `256` | `series.len()` 超上限 → `INPUT_LIMIT`。 |
| `VENDOR_MAX_SAMPLES_PER_SERIES` | `100,000` | 任一序列样本数超上限 → `INPUT_LIMIT`。 |
| `VENDOR_MAX_TOTAL_SAMPLES` | `1,000,000` | 全文件样本总数超上限 → `INPUT_LIMIT`。 |
| `VENDOR_ADAPTER_ID` | `"vendor-input"` | 工具侧通用适配器固定标识。 |
| `VENDOR_EXTENSION_SCHEMA_VERSION` | `"vendor-extension/v1"` | `format` 字段唯一合法值。 |

### 3.2 摄入错误码（`VendorError::code()`，零新码原则）

所有 sidecar 拒绝都映射到 `contracts/error-codes.json` 已登记码，**不允许为厂商扩展发明未登记的新错误码**：

| `VendorError` 变体 | 稳定错误码 `code` | 典型触发场景 |
|---|---|---|
| `Io` | `INPUT_IO` | 读取 sidecar 文件失败（不存在、权限、磁盘 I/O 错误）。 |
| `Corrupt` | `INPUT_CORRUPT` | 空文件、JSON 语法错误、多余字段（`deny_unknown_fields`）、缺必填字段、类型错误（`value` 非整数）、`format` 错、`vendor_id`/`adapter_version`/`provenance` 字段空或缺 `section_name`、`nature`/`calibrated` 不符、`series` 为空或重复 `metric_name`、单位未登记、`valid_from > valid_to`、`samples` 空、样本 `t` 越界或乱序、`gaps` 区间非法或 `reason_code` 未登记、canonical NDJSON 重序列化复核不一致。 |
| `Limit` | `INPUT_LIMIT` | 超 8 MiB 文件上限、series 数 >256、单 series 样本 >100,000、总样本 >1,000,000。 |
| `FingerprintMismatch` | `SCHEMA_FINGERPRINT_MISMATCH` | `schema_fingerprint` 与工具当前编译内嵌的 schema 文件 SHA-256 不一致。 |
| `UnsupportedFormat` | `UNSUPPORTED_FORMAT` | 输入类型未实现（保留错误分支）。 |

### 3.3 Canonical NDJSON 与 `source_id` / `series_id` 确定性身份

校验通过之后，sidecar JSON **不会原样落盘进 case**，而是转成 canonical NDJSON 存入 `<case>/vendor-extension.ndjson`（常量 `VENDOR_EXTENSION_FILE`）：

1. **第 1 行 header**：`VendorHeader` 结构体的 compact JSON（字段顺序固定为结构体声明序：`format`, `schema_fingerprint`, `vendor_id`, `adapter_version`, `provenance`, `nature`, `calibrated`）+ 换行符 `\n`。不含 `series`。
2. **后续行 series**：把 `series` 按 **`metric_name` 字典序（Rust 字符串字节序）排序**，逐行序列化为 compact JSON（`VendorSeries` 声明字段序）+ `\n`。保留末尾 `\n`。
3. **`source_id`**：对上述 canonical NDJSON **完整字节（含所有换行）**计算 **SHA-256**，取 64 位小写 hex。
   - `CaseReader` 重开 case 时用 `parse_canonical_ndjson` 解析并**重新序列化复核与文件逐字节一致**（非 canonical 字节一律拒绝）且重算 `source_id` 对拍。
   - 因此输入 JSON 里 `series` 数组顺序不同但内容相同 → canonical 后 `source_id` 相同；反之任何一个样本数值变化 → `source_id` 必然变化（内容寻址身份）。
4. **`series_id` 派生**：`VendorExtension::series_id(metric_name, source_id)` = `"{metric_name}|{source_id}"`。查询接口 `timeline-query/v1` 的 `SeriesRequest` 已含 `source_id` 精确匹配字段，查询侧无需改动契约。

---

## 4. case 与查询、展示链路集成规则

### 4.1 第三方 sidecar 如何进入工具（不经过参考转换器）

厂商自己产出了 `vendor-extension/v1` 的 JSON sidecar 后，接入工具的标准路径是**两步法 `analyze --vendor-extension` + `export`**：

```bash
# 1) 校验 sidecar 并连同主 bugreport 一起原子封存进 case（sidecar 非法则 fail-closed，不写半成品 case）
bhistorian analyze --input D:/logs/bugreport.zip --output D:/work/case_v \
  --vendor-extension D:/vendor/my-sidecar.json

# 2) 从 case 导出报告（v2 加 --ui-v2；tab-vendor 面板由 case 内 vendor-extension.ndjson 自动渲染，无需再传 sidecar）
bhistorian export --case D:/work/case_v --format html --out D:/work/case_v_html \
  --ui-v2 --history-input D:/logs/bugreport.zip
```

注意当前旗标分工（不要传错子命令）：
- `analyze` 支持 `--vendor-extension <path>`、`--max-entries <N>`、`--fail-on-partial`（`cli` 中 `analyze` 的旗标集合见 `main.rs`）。
- 一步命令 `report` 与网页 `serve` **不接收外部手传 `--vendor-extension` 文件**：它们面向「原始 bugreport → 自动子进程探测/转换 → 报告」场景（可用 `--no-vendor` 关闭自动转换）。外部厂商自带 sidecar 请走上面的两步法。
- case 内的厂商数据可用 `validate` 校验封存完整性、`query` 按 `series_id`/`source_id` 查询、`export --format ndjson` 等只读接口消费（厂商扩展本体在 case 旁路 `vendor-extension.ndjson`，不在 `records.jsonl` 里，因此查 `records/v1` 行数不会多出厂商样本行——这是正确行为而非 bug）。

### 4.2 `series-metadata/v1` 旁路契约与前端着色依据

- 契约约束：**不改 `timeline-frame/v1`**（它是 `additionalProperties: false`，加 `nature`/`calibrated` 字段属于破坏式变更）。前端获取某条序列来源性质的依据是旁路 **`series-metadata/v1`**（携带 `series_id / source_id / nature / adapter_ref / schema_fingerprint / calibrated` 等）。
- 前端/UI 开发者**禁止**靠 `series_id` 字符串前缀硬编码猜测「这是厂商线还是 BH 估算线」，必须读 `series-metadata` 的 `nature` 与 `calibrated` 字段。

### 4.3 报告 UI 硬约束（含 v1 冻结锚点与 v2 规则）

1. **显著标注**：厂商面板/曲线必须可见标注「厂商上报·未独立校准」（v1 `vendor_r4` 面板固定包含 `厂商上报·未独立校准` 字样）。
2. **分面不混算**：
   - 厂商剩余电量（RM）曲线单独成卡展示，不与 Bcc 剩余电量混成一条线。
   - 耗电洞察里「厂商 RM 对照掉电」只作为并列参考小卡（`nature` 徽标 `vendor_reported`），**绝不与窗口主掉电相加或互相替代**；主掉电仍取库仑计/电流实测端点口径。
   - `pwi` 模型 mAh（Estimated）与厂商 mAh（VendorReported）各自分区展示。
3. **能力声明**：case 含扩展数据时，`capabilities` / `capability-detail` 能声明扩展数据存在与覆盖状态（`total_gaps()` 反映缺口计数；含缺口声明时在能力/说明中体现覆盖边界，不静默隐藏）。
4. **v1 厂商面板（`vendor_r4.rs`）冻结锚点不可破坏**：
   - 必须保留 `data-tab="vendor"`、`id="tab-vendor"`、`厂商上报·未独立校准`、`PARTIAL_DATA`、`vendor-extension/v1` 等兼容性锚点；
   - 面板输出不得出现 `http://` 或 `https://` 字面量（CSP 自包含要求）；SVG 不带 `xmlns`；内嵌脚本不使用 `createElementNS`；
   - 双跑逐字节确定：无 vendor case 时 nav/section/script 全空，不残留空壳按钮。
5. **v2 面板规则**：`report`/`serve` 的 v2 外壳不新增整页 HTML SHA 冻结，只写结构/语义断言与 Node `vm` 测试；新增 CSS 选择器放在 v2 作用域内（`.pv2-root` 下或独立 v2 `<style>` 块），不污染 `#tab-timeline`；中英文切换遵守 `report_v2_i18n.rs` 的作用域约定（原始审计区可用 `data-i18n-skip="1"` 保留原文）。

---

## 5. 契约外参考转换器 `bh-vendor-convert` 接口规范

> 以下约定针对仓库内独立参考转换器及其与 `pipeline.rs` 的子进程协作。**修改 `bh-vendor-convert` 的 stdout/stderr/文件输出都可能改变转换产物的确定性字节，修改前请阅读 §5.6 的版本与兼容性约束。**

### 5.1 宿主如何定位并调用转换器（`pipeline.rs` 实际行为）

定位顺序（`find_vendor_converter`）：
1. 环境变量 `BH_VENDOR_CONVERT`：若已设置且其指向路径是存在的文件（`is_file()`）→ 使用该路径；若设置了但文件不存在 → **直接返回 `None`（视为无转换器，不再查默认目录）**。调试自定义转换器时推荐用它指定绝对路径。
2. 环境变量未设置时：取当前进程 `current_exe()` 所在目录，以及该目录的**上一级目录**，依次查找 `bh-vendor-convert[.exe]`，取第一个存在的文件。
3. **不搜索系统 PATH**。找不到时宿主在 `notes` 记「未找到 bh-vendor-convert 可执行文件，跳过厂商转换（主报告不受影响）」并继续生成主报告。

宿主调用序列：
1. 跑 `probe`：`bh-vendor-convert probe <input>`（子进程超时 **60 秒**）。
   - 进程启动失败或超时 → 记 `notes` 跳过厂商转换。
   - 退出码非 `0` → 记 `notes`（`厂商 probe 返回退出码 N`）跳过。
   - `stdout` 不是合法 JSON → 记 `notes` 跳过。
   - 解析 `stdout` JSON 的 `families` 数组：**只有至少一个元素 `status == "matched"` 时才继续 convert**；`status == "probed"` 但全是 `header_mismatch`，或 `status == "no_family_found"`，都视为未命中，直接返回主报告（不写多余 `notes`）。
2. 准备 `convert` 参数：
   - 输出路径固定在 `out_dir/vendor-extension.json`（`--out`）与 `out_dir/convert-report.json`（`--report`）。
   - **调用前先删除已存在的旧 `vendor-extension.json`**：若存在且删除失败（如被占用），记 `notes` 并放弃本次厂商转换，绝不误读上一次残留的旧 sidecar（防复用 `--out` 目录串数据）。
   - **时区解析**：`opts.timezone`（CLI `--timezone`；网页默认 `None`）非空优先；否则只读主 bugreport getprop 中的 `persist.sys.timezone`。**不做静默默认时区**。
     - 若最终有时区但形状不是合法 IANA 形式（`is_valid_iana_shape` 预检），记 `notes` 并跳过转换。
   - **`--sample-origin` 取值**：`opts.sample_origin` 非空优先 → 否则 `ro.product.device` 去空白转下划线 → 再缺省 `"user-supplied"`。
   - 宿主参数固定形态：
     ```text
     bh-vendor-convert convert <input> --out <sidecar.json> --report <report.json> --sample-origin <id> [--timezone <IANA>]
     ```
     注意宿主 `pipeline.rs` 目前**不传 `--collected-at`**（由转换器自行从数据推导采集时间；外部手动直接调用转换器 CLI 时可传 `--collected-at`）。`--timezone` 仅在解析到有效时区时附加。
3. 跑 `convert`（子进程超时 **300 秒**）并处理结果：
   - 超时 → `kill` 子进程并记 `notes`（明确写超时 300 秒与已降级主报告），跳过厂商页签。
   - 退出码非 0 或未生成 sidecar 文件 → 若 `convert-report.json` 有 `warnings` 取首条写入 `notes`（`厂商 convert 报告提示：...`），再把 stderr（stderr 为空则 stdout）压缩空白后尾部 240 字符写入 `notes`，降级生成主报告。
   - 退出码 `0` 且 sidecar 文件存在 → 收集 `vendor_warnings`（见 §5.3），把 sidecar 路径交给 `bh_engine::analyze_with_vendor` 封存。此时 sidecar 仍要过 `vendor-input` 摄入校验；若校验失败，整个 `analyze_with_vendor` 报错（这一步 fail-closed）。

### 5.2 `probe` / `convert` CLI 协议与退出码

`bh-vendor-convert` CLI 自身的退出码与主程序 `bhistorian` 的退出码是**两套独立空间**（尤其两边都有 `4`，含义完全不同）：

| `bh-vendor-convert` 退出码 | 常量名 | 语义与文件写出行为 |
|---|---|---|
| `0` | `OK` | ① `probe` 正常完成（无论是否找到族）；② `convert` 成功自检并写出 sidecar 与 report；③ `convert` 输入未命中任何族（`no_family_found`）→ 此时 stdout 打印 `ProbeOutput` JSON，**不写 sidecar**。 |
| `2` | `USAGE` | 用法错误 / I/O 错误 / 缺必需参数（如缺 `--out`/`--report`/`--sample-origin`）/ `--sample-origin` 为空或含空白 / `--timezone` 非合法 IANA / `--collected-at` 格式错 / 输入超限 / **解码需要本地时区但未给 IANA 时区**。**`USAGE` 类错误不写任何输出文件**（`on_decode_error` 对退出码 2 直接返回、不落盘 report，防误用）。 |
| `3` | `UNDECODABLE` | 发现了格式族但无可解码数据（如全部表头不符、零有效样本、非 usage 的解码数据损坏错误）。此时把失败报告（`status: "undecodable"`、`warnings` 含错误摘要）写入 `--report` 路径，**不写出有效 sidecar**。 |
| `4` | `SELF_CHECK` | 契约自检失败或内部序列化失败：sidecar 序列化后先用 `bh_vendor::ingest_bytes` 自检，未通过契约校验则拒绝写出 sidecar 并报错。 |

IO 流约定：
- **`stdout` 只输出 JSON**（pretty 格式，`serde_json::to_string_pretty`；文件 sidecar 是 compact JSON + `\n`），供机器解析；**人读提示、错误原因一律写 `stderr`**（形如 `error <code>: <message>`）。
- 写 JSON 文件前自动创建父目录；`--report` 总是 pretty JSON + 尾换行 `\n`。

`probe` 的 `stdout` JSON（`format = "bh-vendor-convert-probe/1"`）字段：
- `format`、`converter_version`、`status`（`"probed"` 或 `"no_family_found"`）
- `input`：`{ kind, label, files, bytes, sha256 }`（`sha256` 为输入来源摘要哈希）
- `families`：**只列非 `Absent` 的族**，按 `registry::decoders()` 注册顺序排列；每项：
  - `family`：格式族字符串（如 `"xiaomi.mca"`）
  - `status`：`"matched"` | `"header_mismatch"` | `"absent"`（`absent` 已被 `probe_all` 过滤，不会出现在输出里）
  - `evidence`: string[]（匹配/未匹配证据说明）
  - `sources`：命中来源列表 `[{ name, kind, bytes, rows, sha256_16, header_ok }]`（`kind` 为 `csv`/`charge_log`/`mca_log` 等来源类别；`sha256_16` 为 SHA-256 前 16 hex；`header_ok` 表示表头是否匹配已知版本）

`convert` 成功时 `stdout` 摘要 JSON：
`{ "status": "ok", "family": "<family>", "sidecar": { "bytes", "sha256", "source_id", "series", "samples" }, "report": "<report 文件路径>" }`
（注意：这个 stdout 摘要对象里**默认不含顶层 `warnings` 字段**；完整警告在 `--report` 文件里，见 §5.3。）

`--report` 完整报告（`format = "bh-vendor-convert-report/1"`，`ConvertReport`）字段：
`format`、`converter_version`、`schema_fingerprint`、`status`（`"ok"` / `"undecodable"`）、`input`、`probe`（族命中详情数组）、`assumptions`（`vendor_id`/`sample_origin`/`timezone`/`timezone_origin`/`collected_at`/`collected_at_origin`）、`series`（逐序列摘要 `SeriesReport`：`metric_name`/`source`/`entity_ref`/`unit`/`scale`/`samples`/`gaps`/`gap_threshold_s`/`first_t`/`last_t`/`unit_status`/`sign_convention`/`constant_value`）、`not_emitted`（未发射字段清单）、`skipped_lines`（跳过行统计）、`warnings`（字符串数组）、`sidecar`（成功时含 `bytes/sha256/source_id/series/samples`，失败为 `null`）。

### 5.3 `warnings` 传递契约（本次已修复并对齐）

- **权威来源**：`--report`（`convert-report.json`）中的 `warnings` 数组。参考转换器的 `ConvertReport::success` 会把 `IrBundle.warnings` 加上组装期额外警告（如 `series X 无样本，已丢弃`）合并进这里。
- **stdout 兼容**：宿主 `collect_convert_warnings` 先读 `convert-report.json` 的 `warnings`，再读 `stdout` JSON 顶层的 `warnings`（若第三方自定义转换器放在 stdout），合并时按清洗后的字符串去重。
- **清洗与限幅**：去掉控制字符（替换为空格）、按空白折叠成单行、去空串、单条最长 **400 字符**、最多 **32 条**。
- **展示出口**：
  - 成功附加 sidecar 时 → `ReportOutcome.vendor_warnings` → CLI `report` stdout JSON `vendor_warnings` 字段；网页 `serve` 任务 JSON `vendor_warnings` → 任务卡片「查看提示与说明」里以「数据提示：」前缀列出（中文默认界面）。
  - 降级说明（未找到转换器、probe/convert 超时或失败原因）写在 `notes` 中，同样在 `notes` 列表展示。
- **对转换器开发者的要求**：凡是「用户必须知道的数据覆盖缺口、字段未发射原因摘要、多文件只解码部分」都必须写进 `warnings`（或在 `not_emitted` 给出结构化清单并对关键漏采补 `warnings` 摘要），**不能只 `eprintln!` 打到 stderr**——因为 `convert` 退出码为 0 时宿主不会把 stderr 展示给用户！

### 5.4 在参考转换器里新增格式族：`Decoder` trait 与步骤

`bhistorian/crates/bh-vendor-convert/src/registry.rs` 定义解码器接口：

```rust
pub trait Decoder: Sync {
    fn family(&self) -> &'static str;
    fn vendor_id(&self) -> &'static str;
    fn section_name(&self) -> &'static str;
    fn probe(&self, bundle: &InputBundle) -> FamilyHit;
    fn decode(&self, bundle: &InputBundle, zone: Option<&Zone>) -> Result<IrBundle, ConvertError>;
}
```

实现与注册步骤：

1. **新建解码模块**：放在 `bh-vendor-convert/src/decoders/<厂商>_<族>/mod.rs`（子解析文件如 `csv.rs`/`log.rs` 就近拆分，并在 `decoders/mod.rs` 声明子模块）。纯函数式解析：输入 `&InputBundle`（已按预算从 zip/tar/目录/文件中只读载入内存的成员视图），输出 `IrBundle`。
2. **实现 `probe`（按内容签名，不按机型）**：
   - 只读成员文件名后缀/签名特征与**有界表头/签名行**，不依赖 `ro.product.model` 等机型字符串判定是否支持（防止同厂商不同机型误套模板）。
   - 每个候选来源构造 `SourceEvidence { name, kind, bytes, rows, sha256_16, header_ok }`。
   - 用 `status_from_sources(&sources)` 得到族状态：无来源 → `Absent`（用 `FamilyHit::absent(family)`）；有来源但全部 `header_ok == false` → `HeaderMismatch`；至少一个 `header_ok` → `Matched`。
   - **探测互斥要求（当前架构重要边界）**：`cmd_convert` 目前取 `hits`（所有非 `Absent` 族，按注册顺序）的 **`hits[0]` 第一个族**进行转换，**一次 convert 只转换一个族**！因此新增 decoder 的 `probe` 签名必须与已有 decoder **互斥**（不同文件格式/表头不会同时 `matched`），或者在注册顺序上明确优先级并在文档写明「输入同时含多族时本次只转换首个命中族」的行为与覆盖说明。若产品要求一次同时转换多个族，需先修改 `main.rs` `cmd_convert` 单族逻辑并评审多族 sidecar 合并与 `metric_name` 冲突规则，不能静默只转第一个让用户以为全转了。
3. **实现 `decode`（输出 `IrBundle`）**：
   - **时区红线**：若解析的数据含本地民用时间（不带时区偏移的时间字符串）且 `zone` 为 `None`，**必须返回 `ConvertError::usage(...)`（退出码 2）**，绝不默认 UTC 或 `Asia/Shanghai`。`Zone::parse` 只接受 `chrono_tz` 认识的合法 IANA 名称（如 `Asia/Shanghai`、`UTC`）。
   - 夏令时/歧义时刻处理遵循 `clock.rs` 的既有规则（`local_to_utc_us` 对夏令时回拨歧义、春季跳过空洞时间有确定性策略），不得自行用系统本地时区 `TZ` 转换。
   - **时间换算**：把本地时间或相对时间锚点转成 epoch µs（`i64`）的 `t`，按目标单位缩放成整数 `value`（缩放规则与 §2.5 一致，符号约定明确），同 series 按 `t` 排序（或构建时就保证单调不减）、裁剪出 `valid_from`/`valid_to`，超出合理阈值间隔处声明 `gaps`（`from`/`to` 落在 `[valid_from, valid_to]` 内，配登记 `reason_code`）。
   - **空序列处理**：没有有效样本的序列不要塞进 `IrBundle.series`（组装器也会丢弃空序列并产生 warning，契约校验直接拒绝空 `samples`）。
   - **完整记录未发射与跳过信息**：识别到但决定不发射的字段填入 `not_emitted`（`NotEmitted { source, field, reason, detail, evidence }`）；解析中跳过的坏行/畸形行统计进 `skipped`（`SkippedLines { file, count, first }`，`first` 只写行号/位置摘要，**不要贴整行含设备标识的原文**）；重要覆盖限制写 `warnings`。
4. **在 `registry.rs` 的 `decoders()` 注册**：把 `Box::new(YourDecoder)` 加进返回 `Vec<Box<dyn Decoder>>`（顺序稳定，不要每次运行 HashMap 乱序遍历）。`decoders()` 返回顺序即 `probe_all` 输出顺序，务必保持确定性。
5. **复用 `assembler::assemble` 组装 sidecar**：`main.rs` 已统一调用 `assemble(&ir, &ProvenanceSpec { vendor_id, sample_origin, collected_at: opts.flag("collected-at"), section_name })` 产出 `assembled.document`（`VendorExtension`），自动生成合规 `schema_fingerprint`、`collected_at`（若未传则从数据推导并记录 `collected_at_origin`）、`nature=VendorReported`、`calibrated=false`，并在写盘前用 `bh_vendor::ingest_bytes` 自检。**新增 decoder 只需专注产出正确的 `IrBundle`，不要自己重写 sidecar 拼装与写盘逻辑**。

### 5.5 转换器安全、隐私与确定性红线

以下规则来自 `bh-vendor-convert/src/lib.rs`、`input.rs`、`report.rs` 的既有设计红线，新增解码器必须继承：

1. **输入视为不可信归档**：
   - zip/tar 成员**只在内存中读取，绝不把归档成员按原始路径解包落盘**（杜绝 zip-slip 路径穿越写任意文件）。
   - 对成员数量、单成员大小、总解压大小、行数等做预算检查，超限返回 `ConvertError::usage`（exit 2）或明确的限制错误，不允许无界 `read_to_end` 吃爆内存。
   - `probe` 只读必要的成员名和有限表头/签名行（probe 不应为做表头探测就解压整个几百 MB 日志文件）。
2. **隐私脱敏（07 §7 硬规则）**：
   - **设备标识字段只列字段名，永不出值**：`convert-report.json`、`warnings`、`not_emitted.evidence`、sidecar、stdout/stderr 里**严禁出现** IMEI、序列号（SN）、MAC 地址、手机号、IMSI、账号、精确位置坐标等设备/个人标识的**具体取值**。需要指代时写字段名或键名（如 `"字段 serialno 未纳入发射"`）。
   - 新增解码器提交前必须跑脱敏测试（构造包含假 IMEI/SN/MAC 的样本，断言所有输出 JSON 与 stderr 文本中 `grep` 不到这些测试值）。
3. **逐字节确定性（无当前时间、无随机、顺序全由排序决定）**：
   - 禁止调用 `SystemTime::now()` / `Utc::now()` / 随机数生成器决定输出字段；`collected_at` 未显式传入时必须从数据内容推导。
   - 所有来自目录遍历、HashMap/HashSet 的数据在序列化或聚合前必须排成确定顺序（用 `BTreeMap`/`BTreeSet` 或显式 `sort_by`）。成员列表按固定键排序，相同 tie-break 也要确定。
   - `samples` 按 `t` 非递减；同输入同参数运行两次，`stdout`、sidecar、`convert-report.json` 字节应完全一致（注意 `convert` 的 `stdout` 里 `report` 字段是你传入的 `--report` 路径字符串——比较确定性时用相同参数路径比，或比较产物文件本身哈希）。

### 5.6 契约演进、版本号与冻结基线纪律（极易踩坑）

1. **任何字段集变化都是破坏式变更**：
   - 由于全部 struct `deny_unknown_fields`，给 sidecar 顶层、`provenance`、`series`、`samples`、`gaps` 任意一层**新增字段**，旧版本工具都会以 `INPUT_CORRUPT` 拒绝；删字段、改类型、改必填性同理。
   - `VENDOR_UNITS`、`VendorClock`、`SourceForm` 等词表增删改同样改变契约。
   - 因此**不要在不升 `format` 版本的情况下悄悄加字段**。正式演进流程：
     a. 评审接口演进提案（必要时引入 `vendor-extension/v2` 新 `format` 字符串，或明确同主版本同步升级策略）；
     b. 修改 `bh-vendor/src/lib.rs` 的 serde 类型与常量（这是 schema 的源头）；
     c. **用生成器生成 schema，严禁手写或用 JSON 输出反推 schema**：
        ```bash
        cargo run -p bh-vendor --example gen_vendor_schemas
        ```
        该 example 无需参数，直接用 `schemars::schema_for!(bh_vendor::VendorExtension)` 生成 pretty JSON + 尾换行 `\n`，写入固定路径 `<bhistorian>/contracts/vendor-extension-v1.schema.json`（按 `CARGO_MANIFEST_DIR/../../contracts` 定位）；随后跑 `vendor_extension_schema_generation_is_stable` 单测确认防漂移。
     d. 同步更新你自己的 sidecar 生成器样本、`schema_fingerprint` 期望值以及转换器/查询相关测试。
2. **schema 指纹不匹配是 fail-closed 特性**：外部厂商按旧 schema 文件生成的 `schema_fingerprint`，在新工具改了契约指纹后会收到明确的 `SCHEMA_FINGERPRINT_MISMATCH` 拒绝（`INPUT_CORRUPT` 之外的独立错误码）。这保护用户不会静默读错结构。因此工具与随包 `bh-vendor-convert.exe` 应同版本发布，外部厂商生成器也要同步使用当前发布包对应的 `vendor-extension-v1.schema.json` 文件字节计算 SHA-256。
3. **不要随意修改 workspace `Cargo.toml` 的 `version`**：
   - `bh-vendor-convert` 的 `CONVERTER_VERSION = env!("CARGO_PKG_VERSION")`，直接写入 sidecar `adapter_version` 和 `convert-report.json.converter_version`；改动 workspace `version` 会改变转换产物字节，升级版本时需注意这一点。
   - 预览版/试用版标识走压缩包文件名、`BUILD-INFO.json` 的 `package_tag` 与网页页头，不走修改 Cargo `version`。
4. **v1 HTML SHA 与 v2 断言规则**：
   - 非 `--ui-v2` 的 v1 默认 HTML 受整页 SHA 冻结保护（无 vendor 的 `DEFAULT_HTML` 基线不受影响）；`vendor_r4` 改动若影响非 v2 输出字节，需保留 §4.3 列出的 DOM/文案锚点。
   - v2 自有增强不新增整页 SHA，写结构/语义/锚点断言与浏览器行为检查。

---

## 6. 新增厂商/格式族合入验收清单（Definition of Done）

提交新厂商 sidecar 生成器、新参考 `Decoder` 或扩展链路改动前，逐项自查并给出验证证据：

### 6.1 契约与校验（通用必做）
- [ ] sidecar 能通过 `bh_vendor::ingest_bytes` 与工具内 `analyze --vendor-extension` 真实摄入，`validate` 校验 case 通过。
- [ ] 契约负例测试全部通过（至少覆盖以下拒绝场景）：
  - 多余未知字段（顶层与 `series` 内各测一个）→ 拒绝；
  - `calibrated: true`、非 `"vendor_reported"` 的 `nature`、非 `"vendor-extension/v1"` 的 `format` → 拒绝；
  - 错误 `schema_fingerprint` → `SCHEMA_FINGERPRINT_MISMATCH`；
  - `unit` 不在 15 项词表、`gaps[].reason_code` 或 `reason_code` 不在 12 个 `RegisteredReason` 内 → `INPUT_CORRUPT`；
  - `value` 为小数浮点、`t` 乱序、`t` 超出 `[valid_from, valid_to]`、`valid_from > valid_to`、`samples: []` → `INPUT_CORRUPT`；
  - 超 8 MiB 文件、>256 series、单 series >100,000 samples、总样本 >1,000,000 → `INPUT_LIMIT`；
  - `bugreport_section` 时 `section_name` 为 null/空 → `INPUT_CORRUPT`。
- [ ] 确定性测试：同输入跑两次生成的 sidecar / canonical NDJSON 与 `source_id` 完全一致；改变输入 JSON 里 `series` 数组初始顺序后 `source_id` 不变（canonical 排序保证）。
- [ ] 隐私脱敏测试：样本埋入合成 IMEI/SN/MAC 等值，断言 sidecar、`convert-report.json`、stdout、stderr 均不含这些值。

### 6.2 解码语义与覆盖诚实性（参考转换器必做）
- [ ] `probe` 按内容签名与表头识别，不依赖机型字符串；与 `registry.rs` 已注册其它族 `probe` 结果互斥（或已在设计中显式处理多族命中策略并写明）。
- [ ] 含本地时间而无 IANA 时区时返回退出码 `2`（usage）且不写 sidecar，不默认时区；给定 `Asia/Shanghai` 等合法 `--timezone` 后时间换算到 epoch µs 正确（用独立手算/Python `zoneinfo` 交叉验证边界时刻，含跨午夜/月界/夏令时地区样本若适用）。
- [ ] 单位缩放与符号约定核对：抽样若干点用独立脚本（Python/Go）按原始日志重算整数 `value`，与 sidecar 一致；电流正负方向、电压 µV/mV、温度 `deci_celsius` 与 §2.5 表一致。
- [ ] 漏采不静默：同族多文件/多段日志若只解一部分，必须在 `warnings` 明确给出未解码文件名，并在 `convert-report.json` 可见（网页任务卡片与 CLI `vendor_warnings` 中均应能看到该警告，`collect_convert_warnings` 会从 `convert-report.json` 正确读取）。
- [ ] 无样本序列不产生空 `samples` 数组；`gaps` 的 `from/to` 在有效区间内且用登记 `reason_code`，没有用 0 样本冒充缺口。

### 6.3 构建、测试与浏览器实测
- [ ] 依赖方向与 workspace 构建检查：
  ```bash
  cargo fmt --all -- --check
  cargo clippy --workspace --bins -- -D warnings
  cargo build --workspace
  ```
- [ ] 真实端到端双入口验证：
  - CLI：`bhistorian report --input <真实包> --out <新目录> --open`，确认扩展页签出现、标注 `厂商上报·未独立校准`，且与 `measured`/`estimated` 不混算。
  - 网页：启动 `bhistorian serve`（或 `bh-web.bat`），上传同一文件跑完自动打开报告，展开厂商面板与耗电洞察厂商对照卡检查渲染与单位；CLI 与网页在保留主文件名前提下 `report.html` SHA-256 一致。
  - 浏览器冒烟检查：在现代 Chrome / Edge 打开 `<report.html>`，确认无外部网络请求、无控制台运行时异常，多段概览/折叠与中英文切换正常。
- [ ] 打包验证：`python -X utf8 tools/build_preview.py --tag <预览标签>` 生成 zip 后，在解压到全新目录的绿色包里实测（确认 `bhistorian.exe` 与 `bh-vendor-convert.exe` 同目录自动被找到、文档齐全、`SHA256SUMS.txt` 校验通过）。
