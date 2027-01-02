//! bhistorian CLI（设计 3.3 的最小 M0 子集，R3-06；C1 新增 extract-records）。
//!
//! 命令：
//!   bhistorian analyze --input <bugreport> --output <case-dir> [--max-entries <N>] [--max-uncompressed-mb <N>]
//!   bhistorian summary --case <case-dir> --format json
//!   bhistorian extract-records [--projection records/v1] [--max-entries <N>] [--max-uncompressed-mb <N>] [--input <bugreport>] [<bugreport>]
//!
//! extract-records 输出契约（交接任务 2）：
//!   stdout 只输出符合 contracts/records-v1.schema.json 的 envelope JSON，
//!   不混入日志或 notice；notice 与解析统计以结构化 JSON 摘要输出到 stderr
//!   （counts + 有界 samples + omitted）。`--input` 与位置参数两种形式等价
//!   （compare-rust.sh 使用位置参数）。
//!
//! 退出码（contracts/error-codes.json）：
//!   0 成功；2 输入损坏/I/O/约束；3 无可分析来源或格式不支持；
//!   4 --fail-on-partial 且部分解析（summary 按封存 capabilities 整体 parse
//!   判定，与 analyze 同口径）；5 内部错误；64 用法错误。

mod bh_report_feed;
mod history_window;
mod pipeline;
mod serve;
mod serve_workbench;

use crate::pipeline::cmd_report;
use crate::serve::cmd_serve;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("bhistorian: {e}");
            ExitCode::from(64)
        }
    }
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    let Some(cmd) = args.first() else {
        return Err(usage());
    };
    if let Some(help_text) = subcommand_usage(cmd) {
        if args[1..].iter().any(|a| a == "--help" || a == "-h") {
            println!("{help_text}");
            return Ok(ExitCode::from(0));
        }
    }
    match cmd.as_str() {
        "analyze" => cmd_analyze(&args[1..]),
        "summary" => cmd_summary(&args[1..]),
        "query" => cmd_query(&args[1..]),
        "validate" => cmd_validate(&args[1..]),
        "evidence" => cmd_evidence(&args[1..]),
        "diff" => cmd_diff(&args[1..]),
        "export" => cmd_export(&args[1..]),
        "report" => cmd_report(&args[1..]),
        "serve" => cmd_serve(&args[1..]),
        "ai-context" => cmd_ai_context(&args[1..]),
        "findings" => cmd_findings(&args[1..]),
        "attribute" => cmd_attribute(&args[1..]),
        "power-use" => cmd_power_use(&args[1..]),
        "power-window" => cmd_power_window(&args[1..]),
        "extract-records" => cmd_extract_records(&args[1..]),
        "job-pairs" => cmd_job_pairs(&args[1..]),
        "jbc-diagnostics" => cmd_jbc_diagnostics(&args[1..]),
        "history-parse" => cmd_history_parse(&args[1..]),
        "history-events" => cmd_history_events(&args[1..]),
        "history-records" => cmd_history_records(&args[1..]),
        "history-window" => cmd_history_window(&args[1..]),
        "history-findings" => cmd_history_findings(&args[1..]),
        "checkin-compare" => cmd_checkin_compare(&args[1..]),
        "power-monitor" => cmd_power_monitor(&args[1..]),
        "kernel-trace" => cmd_kernel_trace(&args[1..]),
        "wakeup-reason" => cmd_wakeup_reason(&args[1..]),
        "broadcasts" => cmd_broadcasts(&args[1..]),
        "dmesg" => cmd_dmesg(&args[1..]),
        "wearable" => cmd_wearable(&args[1..]),
        "activity" => cmd_activity(&args[1..]),
        "--help" | "-h" => {
            println!("{}", usage());
            Ok(ExitCode::from(0))
        }
        "help" => {
            if let Some(topic) = args.get(1) {
                let Some(text) = subcommand_usage(topic) else {
                    return Err(format!("未知命令 {topic:?}\n{}", usage()));
                };
                println!("{text}");
            } else {
                println!("{}", usage());
            }
            Ok(ExitCode::from(0))
        }
        "--version" | "-V" => {
            println!("bhistorian {}", env!("CARGO_PKG_VERSION"));
            Ok(ExitCode::from(0))
        }
        other => Err(format!("未知命令 {other:?}\n{}", usage())),
    }
}

struct CmdHelp {
    name: &'static str,
    usage: &'static str,
    summary: &'static str,
    details: &'static str,
}

const CMD_HELPS: &[CmdHelp] = &[
    CmdHelp {
        name: "analyze",
        usage: "bhistorian analyze --input <bugreport|checkin.txt> --output <case-dir> [--max-entries <N>] [--max-uncompressed-mb <N>] [--vendor-extension <path>] [--fail-on-partial]",
        summary: "解析 bugreport（TXT/ZIP）或裸 checkin 并构建原子封存 case 目录",
        details: r#"--input 与 --output 必填，支持完整 bugreport（TXT/ZIP）或裸 checkin.txt。未登记版本按 restricted 降级并写入 capabilities，不硬拒（--fail-on-partial 且整体 parse=Partial 时 exit 4）。
--max-entries 取 1..=262144（ZIP 条目预算）；--max-uncompressed-mb 取 1..=8192，显式同时设置 ZIP 总解压、单条目和纯文本输入上限（MiB），默认 8192（与 GUI 一致）；--vendor-extension 挂载经校验的 vendor-extension/v1 sidecar（zero-emit，records/manifest 与不带时逐字节一致）。
stdout：{case_dir, record_count, source_id, parse} JSON；落盘 manifest.json / records.jsonl / capabilities.json / capability-detail.json / findings.json。
case records_sha256 含 container.metadata/device.metadata 两条容器注记记录与条目名派生的 record id；同一内容在 ZIP 与解压 txt/单文件容器间该哈希不同属预期，跨容器对账应比较 checkin 投影指标与窗口（finding 证据 ID 在相同主条目名时一致）。
错误（exit 2/3/5）：stderr ErrorObject JSON，stdout 空。"#,
    },
    CmdHelp {
        name: "summary",
        usage: "bhistorian summary --case <case-dir> [--format json] [--fail-on-partial]",
        summary: "读取封存 case 的全部记录信封与观测窗口",
        details: r#"--case 必填；--format 默认 json（仅支持 json）。
--fail-on-partial 按封存 capabilities.parse == Partial 判定返回 exit 4（与 analyze 同口径，stdout 仍输出结果）。
stdout：records/v1 envelope JSON 附加 window {from/to/axis}、window_kind、record_time_bounds 与 discharge_window（单行）。window 使用 battery.time 起始时刻 + battery_realtime_msec；record_time_bounds 仅保留记录时间戳 min/max 供诊断；discharge_window 与 window 时长一致。"#,
    },
    CmdHelp {
        name: "query",
        usage: "bhistorian query --case <case-dir> --request <query.json> --strategy direct|indexed [--rebuild-tiles]",
        summary: "按视口请求 JSON 查询时间轴分桶帧（timeline-frame/v1）",
        details: r#"--case、--request（query-request JSON 文件路径）、--strategy 均必填；--strategy 取 direct 或 indexed。
--rebuild-tiles 只可与 --strategy indexed 组合（向 case 目录写入可重建缓存 timeline-tiles.json）；direct/indexed 输出逐字节等价。
stdout：timeline-frame/v1 JSON；错误 stdout 空、stderr ErrorObject JSON。"#,
    },
    CmdHelp {
        name: "validate",
        usage: "bhistorian validate --case <case-dir> [--format json]",
        summary: "校验 case 完整性、schema 与内容哈希",
        details: r#"--case 必填；--format 仅支持 json（默认）。
stdout：validation-report/v1 单行 JSON；--format 非 json → exit 3（UNSUPPORTED_FORMAT）。"#,
    },
    CmdHelp {
        name: "evidence",
        usage: "bhistorian evidence --case <case-dir> --finding <record-id|finding-id|metric> [--limit <N>] [--format json]",
        summary: "按 finding/record/metric 反查证据记录帧（evidence-frame/v1）",
        details: r#"--case 与 --finding 均必填；--finding 可给 record_id、finding_id 或 metric 名；--limit 取 1..=10000（默认 50）；--format 仅 json。
stdout：evidence-frame/v1 单行 JSON（优先用可重建 tile 索引，缺失/异常冷回退 canonical 扫描）。"#,
    },
    CmdHelp {
        name: "diff",
        usage: "bhistorian diff --older <case-dir> --newer <case-dir> [--out <report.json>] [--format json]",
        summary: "比较两个已封存 case 的 canonical 记录差集（diff-report/v1）",
        details: r#"--older 与 --newer 必填；--out 可选同时落盘 JSON；--format 仅 json。
stdout：diff-report/v1 单行 JSON。同会话多快照 mAh 差分可用 power-window，多快照计数器归因可用 attribute。"#,
    },
    CmdHelp {
        name: "export",
        usage: "bhistorian export --case <case-dir> --out <dir> [--format ndjson|html] [--open] [--job-pairs-input <path>] [--history-input <path>] [--jbc-diagnostics-input <path>] [--ctf-input <path>] [--gcf-input <path>] [--awl-input <path>] [--fgs-input <path>] [--wmct-input <path>] [--suspend-chain-input <path>] [--connectivity-input <path>] [--power-monitor-input <file>] [--kernel-trace-input <trace> --kernel-device <device>] [--ui-v2] [--insights-input <path>] [--power-snapshot <path>] [--display-timezone <IANA>] [--max-uncompressed-mb <N>]",
        summary: "导出 records.ndjson 或离线自包含 report.html（支持 read-time 与 v2 UI）",
        details: r#"--case 与 --out 必填；--format 默认 ndjson（取值 ndjson|html）。
互斥与配对规则（违反时写盘前 fail-closed，exit 64/2）：
  - --format ndjson 不支持任何 read-time 旗标与 --ui-v2 系列参数；
  - --power-monitor-input 或 --kernel-trace-input 必须与 --history-input 同用；--kernel-trace-input 与 --kernel-device 必须成对；
  - --ui-v2 必须显式配 --format html；--insights-input 与 --power-snapshot 必须与 --ui-v2 同用；--power-snapshot 可重复但须 ≥2 个快照（同 start_clock/身份/版本门校验）。
--insights-input 指定 v2 主洞察数据输入路径（未给时依次回退 --history-input、--job-pairs-input、首个 --power-snapshot）。
read-time 旗标均要求与 case source_id 一致，不一致 exit 2 且不写部分 HTML；非 v2 默认 HTML 受字节冻结保护，--ui-v2 启用耗电洞察首屏与增强面板。
--display-timezone 仅与 --ui-v2 同用，控制 history.summaries 的展示时区；缺省取日志时区，无有效日志时区用 UTC。v2 的 bh-report-data /Hr 列统一按 battery.time.battery_realtime_msec 折算，分母或 CPU 功耗依据缺失时显示 N/A。
--open 仅可与 --format html 同用：默认不打开浏览器，显式 --open 才在导出成功后调系统默认浏览器打开 report.html（启动失败只写 stderr 警告，不改退出码与产物）。
stdout：export-manifest/v1 JSON（列出 report.html / records.ndjson 与 export.json 路径及 SHA）。"#,
    },
    CmdHelp {
        name: "report",
        usage: "bhistorian report --input <bugreport> [--out <dir>] [--open] [--timezone <IANA>] [--display-timezone <IANA>] [--power-monitor-input <file>] [--kernel-trace-input <trace> --kernel-device <device>] [--power-snapshot <path>] [--no-vendor] [--max-entries <N>] [--max-uncompressed-mb <N>]",
        summary: "一步完成厂商探测（可选）+ analyze 封存 + v2 离线 HTML 导出（与网页 serve 同一流水线）",
        details: r#"--input 必填（bugreport .zip / .txt 或已解包目录；目录输入自动选主 bugreport-*.txt）；--out 可选，缺省写到 <当前目录>/bh-reports/<文件名>-<时间戳>/。
输出布局与 tools/bh-report.ps1 一致：<out>/case（封存 case）与 <out>/html/report.html（v2 离线自包含报告）；为避免覆盖数据，若 <out>/case 已存在则拒绝执行（exit 2）。
厂商转换：默认查找 bh-vendor-convert 可执行文件（优先环境变量 BH_VENDOR_CONVERT 指向的文件，否则查当前 bhistorian.exe 同目录及上一级目录，不查 PATH）；probe 命中后以子进程 convert（不在 crate 内链接 bh-vendor-convert，保持独立子进程边界），时区取 --timezone 或 bugreport 内 persist.sys.timezone（不做静默默认猜测）；探测/转换失败、超时（probe 60s / convert 300s）或超限输出自动降级并记入 notes，不阻塞报告。--timezone 仅作用于厂商转换器，不改变报告展示时区（报告时区取日志时区）。--no-vendor 关闭；可选 --sample-origin <label> 覆盖来源标签（默认取设备名去空白，缺省 user-supplied）。
--power-snapshot 可重复：给出时自动把主输入作为第 1 个快照、所给路径依次作为后续快照（与 -ExtraSnapshots 语义一致，总数须 >=2 且过版本/身份门）。--power-monitor-input / --kernel-trace-input 始终与主输入 --history-input 配对（与 ps1 脚本一致）。
--max-uncompressed-mb 取 1..=8192，显式同时设置 ZIP 总解压、单条目和纯文本输入上限（MiB），默认 8192（与 GUI 一致），并贯穿 analyze 与 HTML 导出；ZIP 压缩比防护不变。
--display-timezone 独立于 --timezone，仅改变 v2 history.summaries 的展示时区；缺省取日志时区，无有效日志时区用 UTC。v2 /Hr 表统一按 battery_realtime 折算，缺分母或 CPU 功耗依据时显示 N/A。
--legacy-ui（可选）改用 v1 静态 HTML 导出旗标（--history-input + --job-pairs-input，不加 --ui-v2），输出文件名仍为 report.html；不支持 --display-timezone。
--open：默认不打开浏览器；显式给出才在成功后打开 <out>/html/report.html。
stdout：成功输出 JSON {out_dir, case_dir, report_path, record_count, source_id, parse, vendor_applied, html_sha256, notes}；错误 stdout 空、stderr ErrorObject JSON（退出码沿用 contracts/error-codes.json）。
case records_sha256 含两条容器注记记录与条目名派生 record id，ZIP 与解压 txt 间不同属预期；跨容器对账比较 checkin 投影指标与窗口。"#,
    },
    CmdHelp {
        name: "serve",
        usage: "bhistorian serve [--port <N>] [--bind <ip>]",
        summary: "启动本机网页上传服务（拖拽选择 bugreport、浏览器分析并在新标签页打开 v2 报告）",
        details: r#"--port 默认 9999（0 表示系统分配空闲端口）；--bind 默认 127.0.0.1（仅回环；显式指定非回环地址时 stderr 打醒目安全警告）。
其它可选旗标：--no-open（启动后不自动打开上传页）；--out-dir <dir>（报告/任务存放根目录，默认当前目录下 ./bh-web-reports）；--max-upload-mb <N>（单文件上传上限，默认 512，范围 1..=8192）；--max-uncompressed-mb <N>（本服务任务的 ZIP 总解压、单条目和纯文本输入上限，MiB，范围 1..=8192，默认 8192）；--keep <N>（自动清理时保留最近 N 个 job-* 任务目录，默认 20，0 表示不自动清理）。
安全模型：启动时生成 128 位随机 token，完整地址形如 http://127.0.0.1:<port>/?t=<token>，请用该地址访问（--open 默认会自动打开它）。首次携带正确 ?t= 访问会种下 SameSite=Strict; HttpOnly 的 bh_token Cookie，之后页面内跳转/刷新无需再带 query token。
防护：校验 Host 为本机地址（防 DNS rebinding）；POST/DELETE 必须带 X-BH-Token 自定义头并校验 Origin（拦截跨站网页 CSRF；不响应任何 CORS 预检放行）；上传按 Content-Length 流式落临时文件并限容（超限 413，拒绝 Transfer-Encoding）；报告与 DELETE /api/jobs/<id> 路径只接受服务端生成的 job id（杜绝目录穿越），删除仅针对任务目录且运行/排队任务返回 409；同一时刻只执行 1 个分析任务（其余返回 409）。
流程：点击「开始分析」先在本页上传并创建任务（服务端立即开始分析），随即打开新标签页 /watch/<job_id> 进度页 → 分析完成自动跳转 /cases/<job_id>/report.html；若宿主将新窗口转成当前页跳转、或拦截弹窗/用户关闭进度页，分析均不中断，原上传页任务列表与页面链接仍可随时打开报告。报告本身完全离线自包含，服务停止后已下载/保存的 report.html 仍可双击打开。
输出约定：启动横幅与 URL 打印到 stderr，stdout 保持空；Ctrl+C 或关闭控制台窗口即停止服务。"#,
    },
    CmdHelp {
        name: "ai-context",
        usage: "bhistorian ai-context --case <case-dir> [--format json] [--max-bytes <N>] [--max-job-rows <N>] [--max-uncompressed-mb <N>] [--vendor-window-start-us <US> --vendor-window-end-us <US>] [--job-pairs-input <path>] [--history-input <path>] [--jbc-diagnostics-input <path>] [--ctf-input <path>] [--gcf-input <path>] [--awl-input <path>] [--fgs-input <path>] [--wmct-input <path>] [--suspend-chain-input <path>] [--connectivity-input <path>]",
        summary: "输出有界脱敏的 AI 上下文包（ai-context/v1）",
        details: r#"--case 必填；--format 仅 json（默认）；--max-bytes 取 1..=65536（默认 65536）。
支持 10 个 read-time 输入旗标（job-pairs / history / jbc / ctf / gcf / awl / fgs / wmct / suspend-chain / connectivity；不支持 power-monitor/kernel-trace 与 --ui-v2/--power-snapshot/--insights-input）。
--suspend-chain-input / --connectivity-input 给出时在顶层追加 suspend_chain_facts / connectivity_facts 有界摘要（top N）；未给时输出字节不变。
所有 read-time 输入与 case 身份不符时 exit 2，stdout 空。
stdout：≤ --max-bytes 的 ai-context/v1 JSON（含 findings 有界摘要与 evidence 引用）。"#,
    },
    CmdHelp {
        name: "findings",
        usage: "bhistorian findings --case <case-dir> [--format json] [--rules-config <rules.json>] [--max-findings <N>]",
        summary: "读取 case 异常信号报告（findings/v1）",
        details: r#"--case 必填；--format 仅 json。默认优先读封存 findings.json，旧 case 回退读时派生。
--rules-config 指定 JSON 阈值覆盖（如 {"rules":{"B-DSG-RAPID":{"min_rate_pct_per_hour":20}}}）；给出时从当前 case 记录重算并在 rules/threshold 中写明实际阈值，不改写封存文件。
--max-findings 取 1..=10000（默认 64）；报告包含 matched_count/emitted_count，截断按严重度优先并保证各命中规则至少一条（预算允许时）。
stdout：findings/v1 JSON（启发式事实比较＋evidence_record_ids，非因果断言）。"#,
    },
    CmdHelp {
        name: "attribute",
        usage: "bhistorian attribute --input <checkin.txt> --input <checkin.txt> [--top <N>] [--max-uncompressed-mb <N>] --format json  # 仅支持 checkin vers 11..=21",
        summary: "多快照时窗计数器归因（attribution/v1；非 mAh）",
        details: r#"--input 可重复，至少给 2 份 checkin 输入（按 dumpstate 时间排序）；--format json 必须显式给出（缺省报错）；--top 取 1..=100（默认 10）。
白名单计数器（时长/字节等，power_ma_ms 显式不纳入 mAh）；compare 门限 vers 11..=21 等规则见 attribution 错误说明。"#,
    },
    CmdHelp {
        name: "power-use",
        usage: "bhistorian power-use --input <checkin|bugreport> [--top <N>] [--format json|html] [--max-uncompressed-mb <N>]",
        summary: "单快照自本次充电以来 per-app 耗电排名（Estimated mAh）",
        details: r#"--input 必填（仅一份，仅 --input 旗标形式）；--top 取 1..=100（默认 10）；--format 默认 json，可选 html。
口径：AOSP power_profile 模型估算（since_charged 累计，非实测、非时段差分）；无版本门。
stdout：--format json 输出 power-use/v1 JSON；--format html 输出自包含静态 HTML。"#,
    },
    CmdHelp {
        name: "power-window",
        usage: "bhistorian power-window --input <checkin|bugreport> --input <checkin|bugreport> [--top <N>] [--format json|html] [--max-uncompressed-mb <N>]",
        summary: "多快照同放电会话 per-app mAh 差分矩阵（power-window/v1）",
        details: r#"--input 可重复，至少 2 份（同一次放电会话快照）；--top 取 1..=100（默认 10）；--format 默认 json，可选 html。
门禁（fail-closed）：checkin vers 11..=36（不符 exit 3）；bt.start_clock_time_msec 精确相等（不符 exit 2）；设备身份三态校验（device_id 优先，缺失走 fingerprint_fallback，均不可判定拒绝）。
stdout：--format json 输出 power-window/v1 JSON（缺失值 null 不补 0）；--format html 输出自包含 HTML。"#,
    },
    CmdHelp {
        name: "extract-records",
        usage: "bhistorian extract-records [--input <bugreport>] [<bugreport>] [--projection records/v1] [--max-entries <N>] [--max-uncompressed-mb <N>]",
        summary: "行级解析并输出 records/v1 投影信封 JSON",
        details: r#"输入路径可用 --input <bugreport> 或位置参数二选一（重复给报错）；--projection 目前支持 records/v1；--max-entries 取 1..=262144；--max-uncompressed-mb 取 1..=8192，显式同时设置 ZIP 总解压、单条目和纯文本输入上限（MiB），默认 8192（与 GUI 一致）。
stdout：符合 contracts/records-v1.schema.json 的 envelope JSON；stderr：脱敏统计摘要 JSON（counts + 有界 samples + omitted，不混进 stdout）。
未登记版本 restricted 降级不硬拒。
envelope/case records_sha256 含 container.metadata/device.metadata 两条容器注记与条目名派生 record id；ZIP 与解压 txt 间该哈希不同属预期，跨容器对账比较 checkin 投影指标与窗口。"#,
    },
    CmdHelp {
        name: "job-pairs",
        usage: "bhistorian job-pairs [--input <bugreport|job-pairs.json>] [<bugreport|job-pairs.json>] [--max-uncompressed-mb <N>]",
        summary: "jb/jbc 全外联接配对，输出 app.job_pair 记录（门 vers 35..=36）",
        details: r#"输入用 --input <bugreport|checkin.txt|ZIP> 或单一位置参数（二选一）；版本门 35..=36（不符 exit 3）。
stdout：仅 app.job_pair 的 records/v1 envelope JSON；stderr：配对摘要 JSON。"#,
    },
    CmdHelp {
        name: "jbc-diagnostics",
        usage: "bhistorian jbc-diagnostics [--input <bugreport|job-pairs.json>] [<bugreport|job-pairs.json>] [--max-uncompressed-mb <N>]",
        summary: "Job 停止原因码表诊断（jbc-diagnostics/v1，门 35..=36）",
        details: r#"输入用 --input 或单一位置参数；版本门 35..=36（不符 exit 3）。
按观测值列数 K_obs 匹配已登记码表（T12/T13/T21/T16/T17），无匹配表保持 unresolved/no_table_for_k 不猜名。
未登记 K（如中间 flag 构建的 K=13，无公开标准码表）时 table.table_id 与 stop_reason_share[].code 刻意为 null（N/A 语义），table.reason="no_table_for_k"、name_state="unresolved"；消费者不得把 null 当 0 或解析失败，也不得凭 vers 猜码表。扩充已取证码表须按 K_obs 提供 AOSP JobParameters.JOB_STOP_REASON_CODES 同长同序源码锚点后登记。
stdout：jbc-diagnostics/v1 JSON；成功时 stderr 空。"#,
    },
    CmdHelp {
        name: "history-parse",
        usage: "bhistorian history-parse --input <bugreport|dir> [--summary batteryLevel|totalTime] [--csv <path>] [--scrub|--no-scrub] [--multiple] [--strict] [--max-uncompressed-mb <N>]  # legacy/Go 兼容；现代 v35/v36 结构化分析用 history-events",
        summary: "Go 兼容 history 文本/CSV 解析与摘要打印",
        details: r#"--input 必填（文件或目录）；--summary 取 batteryLevel（默认）或 totalTime；--csv 指定 CSV 落盘路径（可选）。
--scrub 默认开启，--no-scrub 关闭；--multiple 递归遍历目录（要求 --input 为目录，否则 exit 64）。
--max-uncompressed-mb 取 1..=8192（MiB），显式同时设置 ZIP 总解压、单条目和纯文本输入上限；缺省沿用默认预算 8192，不改变默认 stdout。
默认 stdout 为 Go 风格摘要文本（非 JSON），解析错误原文仍写 stdout 且 exit 0。--strict 将解析错误与包映射警告分别聚合为 ErrorObject JSON 写 stderr，并以 exit 2 报告部分失败；CSV 与摘要保持可生成。
错误 JSON 口径：用法错误（未知选项/缺值/重复旗标/非法数值/缺 --input/非法 --summary/multiple 非目录）stderr 单行 ErrorObject JSON code=USAGE exit 64、stdout 空；超预算 code=INPUT_LIMIT exit 2、stdout 空。默认路径输入错误（文件不存在/非 bugreport/IO）保留冻结 Go 兼容纯文本 rc=64（与 Go log.Fatal rc=1 的偏差已登记）。
现代 v35/v36 的结构化事件分析请用 history-events / history-findings。"#,
    },
    CmdHelp {
        name: "history-events",
        usage: "bhistorian history-events [--input <bugreport>] [<bugreport>] [--max-uncompressed-mb <N>]",
        summary: "输出 history 事件流 NDJSON（门 35..=36）",
        details: r#"输入用 --input 或单一位置参数；版本门 35..=36（不符 exit 3）。
stdout：history-events 四行型 NDJSON（逐行 JSON，非整份单 JSON 对象）。"#,
    },
    CmdHelp {
        name: "history-records",
        usage: "bhistorian history-records [--input <bugreport>] [<bugreport>] [--max-uncompressed-mb <N>]",
        summary: "输出 history 的 records/v1 投影（门 35..=36）",
        details: r#"输入用 --input 或单一位置参数；版本门 35..=36（不符 exit 3）。
stdout：records/v1 envelope 流；stderr：投影统计摘要。"#,
    },
    CmdHelp {
        name: "history-window",
        usage: "bhistorian history-window [--input <bugreport>] [<bugreport>] [--from-ms <epoch_ms> --to-ms <epoch_ms>] [--top-apps <N>] [--top-windows <N>] [--max-uncompressed-mb <N>]",
        summary: "重放 history 事件流输出时间窗（或自动最高放电窗）事实摘要（history-window/v1，门 35..=36）",
        details: r#"输入用 --input 或单一位置参数；版本门 35..=36（不符 exit 3）。
状态（Bl/Bcc/screen/top/state video/camera）从 history 起点重放，因此任意窗口起点都带初始状态；不给 --from-ms/--to-ms 时，按 Bcc 放电段（采样间隔 <=20min、时长 >=5min、掉电 >=10mAh，按平均放电电流降序）自动选最高窗；--from-ms/--to-ms 必须成对且 from<to（epoch 毫秒）。--top-apps 取 1..=50（默认 10），--top-windows 取 1..=20（默认 3）。
输出只做 L1/L2 客观聚合：窗口电量（Bcc/Bl 起止与差值）、亮屏时长/占比、前台应用时长 top、state=video/camera 活跃时长（按 UID）、自动候选放电窗口与 notes；不做因果断言。
stdout：history-window/v1 JSON；成功 stderr 空。"#,
    },
    CmdHelp {
        name: "history-findings",
        usage: "bhistorian history-findings [--input <bugreport>] [<bugreport>] [--rules-config <rules.json>] [--max-uncompressed-mb <N>] [--max-findings <N>]",
        summary: "基于 history 的异常规则检测（findings/v1，门 35..=36）",
        details: r#"输入用 --input 或单一位置参数；版本门 35..=36（不符 exit 3）。--rules-config 与 findings 共用 JSON 格式，可覆盖 B-CHG-ANOMALY、B-DSG-RAPID、B-SCREEN-OFF-DRAIN、B-KWL-SESSION、B-DOZE-INTRUSION、B-WAKEUP-STORM 的登记阈值。
默认跳过 B-KWL-SESSION 与 B-DOZE-INTRUSION（skipped 中 reason_code=RULE_PENDING_VALIDATION）：v36 的 w 是系统全局布尔位、Ewl 含起始快照且迁移受 mRecordAllHistory 门控。可用 --rules-config 设 {"rules":{"B-KWL-SESSION":{"enabled":1},"B-DOZE-INTRUSION":{"enabled":1}}} 显式开启，开启后仍强制过 Ewl 流一致性门与 checkin app.wakelock 对账门（不一致以 LOCK_STATE_INCONSISTENT / RECONCILIATION_MISMATCH / RECONCILIATION_UNAVAILABLE 整规则 skip，零部分结论；未闭合会话不外推）。
--max-findings 取 1..=10000（默认 64）；报告包含 matched_count/emitted_count，截断按严重度优先并保证各命中规则至少一条（预算允许时）。
stdout：findings/v1 JSON（六规则 CHG/DSG/DOZE/KWL/SCREEN/WAKE，启发式·非因果）；stderr：per_rule 评估摘要 JSON。
stderr 摘要截断语义（旧键保留）：truncated/output_truncated＝输出条数截断（超 --max-findings 预算）；overflow_stopped/scan_stopped＝扫描因 history OVERFLOW 中止（二者同值，新键为加性别名）。
case.records_sha256 为 history 投影信封哈希（与 analyze case 的 records_sha256 口径不同）；含容器注记与条目名派生 record id，ZIP 与解压 txt 间不同属预期，跨容器对账比较投影指标与窗口。"#,
    },
    CmdHelp {
        name: "checkin-compare",
        usage: "bhistorian checkin-compare --first <bugreport> --second <bugreport> [--max-entries <N>] [--max-uncompressed-mb <N>]  # 仅支持 checkin vers 11..=21；现代版本用 power-window",
        summary: "双 checkin 比较（checkin-comparison/v1，门 vers 11..=21）",
        details: r#"--first 与 --second 必填；--max-entries 取 1..=262144。版本门 11..=21（现代 v35/36 输入 exit 3）。
stdout：checkin-comparison/v1 JSON（mode/results/warnings/anchors）；归一化零时长等约束不满足 exit 2。"#,
    },
    CmdHelp {
        name: "power-monitor",
        usage: "bhistorian power-monitor --input <power-monitor-file>",
        summary: "外部功耗仪 Power Monitor 文本转 CSV（实测电流，非模型估算）",
        details: r#"--input 必填（仅 --input 旗标）。支持秒/毫秒整数或双布局探测；歧义 fail-closed（不移植 Go time.Now() 猜测）。
stdout：CSV（header metric,type,start_time,end_time,value,opt，行尾 LF）。"#,
    },
    CmdHelp {
        name: "kernel-trace",
        usage: "bhistorian kernel-trace --bugreport <bugreport> --trace <trace> --device <device>",
        summary: "内核 ftrace 唤醒源轨迹转 canonical CSV",
        details: r#"--bugreport、--trace、--device 均必填。设备白名单仅 4 款：hammerhead、shamu、flounder、flounder_lte（其他设备 exit 3）。
需有效 suspend 锚点校准时间轴；stdout：canonical CSV（UTF-8，含 header，LF 行尾）。"#,
    },
    CmdHelp {
        name: "wakeup-reason",
        usage: "bhistorian wakeup-reason --input <bugreport> --device <device> [--max-uncompressed-mb <N>]",
        summary: "唤醒原因码表解码（wakeupreason-csv/v1）",
        details: r#"--input 与 --device 均必填。不支持设备按冻结 presenter 口径原样输出且 rc=0（不套用 kernel-trace 的 exit 3）。
stdout：CSV（position,name,title,time_msec,count）；stderr：warnings JSON 数组（无警告时为空数组 []）。"#,
    },
    CmdHelp {
        name: "broadcasts",
        usage: "bhistorian broadcasts --input <bugreport>",
        summary: "解析 Broadcast 时间线 CSV",
        details: r#"--input 必填（仅 --input 旗标）。stdout：CSV（metric,type,start_time,end_time,value,opt）；失败 stdout 空、stderr ErrorObject JSON。"#,
    },
    CmdHelp {
        name: "dmesg",
        usage: "bhistorian dmesg --input <bugreport>",
        summary: "解析 dmesg 内核日志时间线 CSV",
        details: r#"--input 必填（仅 --input 旗标）。stdout：CSV（metric,type,start_time,end_time,value,opt）；失败 stdout 空、stderr ErrorObject JSON。"#,
    },
    CmdHelp {
        name: "wearable",
        usage: "bhistorian wearable --input <bugreport>",
        summary: "解析可穿戴历史时间线 CSV",
        details: r#"--input 必填（仅 --input 旗标）。输入无对应段落 → exit 3。stdout：CSV（metric,type,start_time,end_time,value,opt）。"#,
    },
    CmdHelp {
        name: "activity",
        usage: "bhistorian activity --input <bugreport> --packages <packages.json>",
        summary: "解析 Activity/Event Log 时间线 CSV（activity）",
        details: r#"--input 与 --packages（包名→UID 映射 JSON 文件路径）均必填（仅旗标形式）。
stdout：canonical 排序 CSV；warnings 非空时以 JSON 写 stderr（非致命）；致命 Parse errors → exit 2 且 stdout 空。"#,
    },
];

fn usage() -> String {
    let mut s = String::from(
        "用法（每个子命令可用 `bhistorian <cmd> --help` 或 `bhistorian help <cmd>` 查看完整说明）：\n",
    );
    for c in CMD_HELPS {
        s.push_str("  ");
        s.push_str(c.usage);
        s.push('\n');
    }
    s.push_str(
        "  bhistorian --help | -h | help          显示本帮助\n  \
         bhistorian --version | -V              显示版本\n",
    );
    s.push_str(&format!(
        "通用说明：退出码 0=成功，2=输入损坏/IO/约束，3=格式或版本不支持，4=--fail-on-partial 且部分解析，5=内部错误，64=用法错误。\n\
         数值范围：--max-entries 1..={}；--max-uncompressed-mb 1..={}；evidence --limit 1..={}；ai-context --max-bytes 1..={}；attribute/power-use/power-window --top 1..=100。\n\
         错误口径：大多数命令在错误时 stdout 恒空、stderr 输出 ErrorObject JSON（少数原始文本面命令 usage 错误为纯文本 stderr＋64，详见子命令说明）。",
        bh_engine::MAX_ENTRIES_CEILING,
        MAX_UNCOMPRESSED_MB_CEILING,
        bh_output::MAX_EVIDENCE_LIMIT,
        bh_output::AI_CONTEXT_MAX_BYTES,
    ));
    s
}

fn subcommand_usage(cmd: &str) -> Option<String> {
    let c = CMD_HELPS.iter().find(|c| c.name == cmd)?;
    let mut details = String::new();
    for line in c.details.lines() {
        details.push_str("  ");
        details.push_str(line);
        details.push('\n');
    }
    Some(format!(
        "{}（{}）\n\n用法：\n  {}\n\n说明：\n{}",
        c.name, c.summary, c.usage, details
    ))
}

fn parse_max_entries(value: &str) -> Result<u32, String> {
    let invalid = || {
        format!(
            "--max-entries 需要 1..={} 的整数，收到 {value:?}\n{}",
            bh_engine::MAX_ENTRIES_CEILING,
            usage()
        )
    };
    let n: u32 = value.parse().map_err(|_| invalid())?;
    if !(1..=bh_engine::MAX_ENTRIES_CEILING).contains(&n) {
        return Err(invalid());
    }
    Ok(n)
}

const MAX_UNCOMPRESSED_MB_CEILING: u64 = 8192;

fn parse_max_uncompressed_mb(value: &str) -> Result<u64, String> {
    parse_max_uncompressed_mb_bare(value).map_err(|e| format!("{e}\n{}", usage()))
}

/// 范围校验唯一实现（SSOT）；不带全量 usage 后缀，供 history-parse 等需要
/// 简短 ErrorObject message 的出口复用。
fn parse_max_uncompressed_mb_bare(value: &str) -> Result<u64, String> {
    let invalid = || {
        format!(
            "--max-uncompressed-mb 需要 1..={MAX_UNCOMPRESSED_MB_CEILING} 的整数，收到 {value:?}"
        )
    };
    let n: u64 = value.parse().map_err(|_| invalid())?;
    if !(1..=MAX_UNCOMPRESSED_MB_CEILING).contains(&n) {
        return Err(invalid());
    }
    Ok(n)
}

fn budget_with_limits(
    max_entries: Option<u32>,
    max_uncompressed_mb: Option<u64>,
) -> bh_engine::SourceBudget {
    let mut budget = bh_engine::SourceBudget::default();
    if let Some(n) = max_entries {
        budget.max_entries = n;
    }
    if let Some(mb) = max_uncompressed_mb {
        let bytes = mb * 1024 * 1024;
        budget.max_entry_uncompressed = bytes;
        budget.max_total_uncompressed = bytes;
        budget.max_total_bytes = bytes;
    }
    budget
}

struct BudgetArgs {
    args: Vec<String>,
    budget: bh_engine::SourceBudget,
    explicit: bool,
}

fn extract_budget_args(args: &[String]) -> Result<BudgetArgs, String> {
    let mut rest = Vec::with_capacity(args.len());
    let mut max_entries = None;
    let mut max_uncompressed_mb = None;
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        if matches!(flag, "--max-entries" | "--max-uncompressed-mb") {
            i += 1;
            let value = args.get(i).ok_or_else(|| format!("{flag} 缺少值"))?;
            if flag == "--max-entries" {
                if max_entries.replace(parse_max_entries(value)?).is_some() {
                    return Err("重复的 --max-entries".to_string());
                }
            } else if max_uncompressed_mb
                .replace(parse_max_uncompressed_mb(value)?)
                .is_some()
            {
                return Err("重复的 --max-uncompressed-mb".to_string());
            }
        } else {
            rest.push(args[i].clone());
        }
        i += 1;
    }
    let explicit = max_entries.is_some() || max_uncompressed_mb.is_some();
    Ok(BudgetArgs {
        args: rest,
        budget: budget_with_limits(max_entries, max_uncompressed_mb),
        explicit,
    })
}

struct Opts {
    input: Option<PathBuf>,
    output: Option<PathBuf>,
    case: Option<PathBuf>,
    format: String,
    fail_on_partial: bool,
    max_entries: Option<u32>,
    max_uncompressed_mb: Option<u64>,
    vendor_extension: Option<PathBuf>,
}

fn parse_opts(args: &[String]) -> Result<Opts, String> {
    let mut opts = Opts {
        input: None,
        output: None,
        case: None,
        format: "json".to_string(),
        fail_on_partial: false,
        max_entries: None,
        max_uncompressed_mb: None,
        vendor_extension: None,
    };
    let mut i = 0;
    while i < args.len() {
        let take_value = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| "参数缺少值".to_string())
        };
        match args[i].as_str() {
            "--input" => opts.input = Some(PathBuf::from(take_value(&mut i)?)),
            "--output" => opts.output = Some(PathBuf::from(take_value(&mut i)?)),
            "--case" => opts.case = Some(PathBuf::from(take_value(&mut i)?)),
            "--format" => opts.format = take_value(&mut i)?,
            "--max-entries" => opts.max_entries = Some(parse_max_entries(&take_value(&mut i)?)?),
            "--max-uncompressed-mb" => {
                opts.max_uncompressed_mb = Some(parse_max_uncompressed_mb(&take_value(&mut i)?)?)
            }
            "--vendor-extension" => {
                opts.vendor_extension = Some(PathBuf::from(take_value(&mut i)?))
            }
            "--fail-on-partial" => opts.fail_on_partial = true,
            other => return Err(format!("未知选项 {other:?}")),
        }
        i += 1;
    }
    Ok(opts)
}

fn cmd_analyze(args: &[String]) -> Result<ExitCode, String> {
    let opts = parse_opts(args)?;
    let (input, output) = match (opts.input, opts.output) {
        (Some(i), Some(o)) => (i, o),
        _ => return Err(format!("analyze 需要 --input 与 --output\n{}", usage())),
    };
    let budget = budget_with_limits(opts.max_entries, opts.max_uncompressed_mb);
    let result = match &opts.vendor_extension {
        Some(vp) => bh_engine::analyze_with_vendor(&input, &output, &budget, vp),
        None => bh_engine::analyze(&input, &output, &budget),
    };
    match result {
        Ok(outcome) => {
            let json = serde_json::json!({
                "case_dir": outcome.case_dir,
                "record_count": outcome.record_count,
                "source_id": outcome.source_id,
                "parse": format!("{:?}", outcome.parse),
            });
            println!("{}", serde_json::to_string_pretty(&json).unwrap());
            if opts.fail_on_partial && outcome.parse == bh_domain::ParseQuality::Partial {
                return Ok(ExitCode::from(4));
            }
            Ok(ExitCode::from(0))
        }
        Err(e) => {
            let (exit, obj) = error_object(&e);
            eprintln!("{}", serde_json::to_string(&obj).unwrap());
            Ok(ExitCode::from(exit))
        }
    }
}

/// 引擎错误 -> (退出码, 统一错误对象)（contracts/error-codes.json 退出码映射）。
fn error_object(e: &bh_engine::EngineError) -> (u8, bh_engine::ErrorObject) {
    use bh_engine::EngineError;
    match e {
        EngineError::Source(se) => {
            let exit = match se {
                bh_engine::SourceError::UnsupportedFormat { .. }
                | bh_engine::SourceError::UnsupportedVersion { .. } => 3,
                _ => 2,
            };
            (exit, bh_engine::ErrorObject::from_source_error(se))
        }
        EngineError::Store(se) => (
            5,
            bh_engine::ErrorObject {
                code: "INTERNAL".to_string(),
                severity: "error".to_string(),
                message: se.to_string(),
                source: "bh-store".to_string(),
                locator: None,
                details: None,
            },
        ),
        // P29／M4：vendor 输入错误 → exit 2（输入约束不满足；精确登记码）。
        EngineError::Vendor(ve) => (
            2,
            bh_engine::ErrorObject {
                code: ve.code().to_string(),
                severity: "error".to_string(),
                message: ve.to_string(),
                source: "bh-vendor".to_string(),
                locator: None,
                details: None,
            },
        ),
    }
}

// ── M1-9 CLI 命令面（设计 §3.3 / §10；PLAN-P23） ──────────────────────────
// validate / evidence / diff / export 共用同一输出契约与错误出口：
// 成功 stdout 仅版本化 JSON、stderr 空；错误写既有 ErrorObject，stdout 恒空。

#[derive(Default)]
struct M19Opts {
    case: Option<PathBuf>,
    older: Option<PathBuf>,
    newer: Option<PathBuf>,
    finding: Option<String>,
    format: Option<String>,
    limit: Option<u32>,
    out: Option<PathBuf>,
    max_bytes: Option<usize>,
    max_job_rows: Option<usize>,
    max_findings: Option<usize>,
    job_pairs_input: Option<PathBuf>,
    history_input: Option<PathBuf>,
    jbc_diagnostics_input: Option<PathBuf>,
    ctf_input: Option<PathBuf>,
    gcf_input: Option<PathBuf>,
    awl_input: Option<PathBuf>,
    fgs_input: Option<PathBuf>,
    wmct_input: Option<PathBuf>,
    suspend_chain_input: Option<PathBuf>,
    connectivity_input: Option<PathBuf>,
    vendor_window_start_us: Option<i64>,
    vendor_window_end_us: Option<i64>,
    power_monitor_input: Option<PathBuf>,
    kernel_trace_input: Option<PathBuf>,
    kernel_device: Option<String>,
    rules_config: Option<PathBuf>,
}

fn output_usage_error(message: impl std::fmt::Display) -> bh_output::OutputError {
    bh_output::OutputError::Usage(message.to_string())
}

fn output_next_value(
    args: &[String],
    i: &mut usize,
    flag: &str,
) -> Result<String, bh_output::OutputError> {
    *i += 1;
    args.get(*i)
        .cloned()
        .ok_or_else(|| output_usage_error(format!("{flag} 缺少值")))
}

fn output_error_exit(e: &bh_output::OutputError) -> ExitCode {
    let obj = bh_engine::ErrorObject {
        code: e.code().to_string(),
        severity: "error".to_string(),
        message: e.message().to_string(),
        source: "bh-output".to_string(),
        locator: None,
        details: None,
    };
    eprintln!("{}", serde_json::to_string(&obj).unwrap());
    ExitCode::from(e.exit_code())
}

fn parse_m19(args: &[String], allowed: &[&str]) -> Result<M19Opts, bh_output::OutputError> {
    let mut o = M19Opts::default();
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        if !allowed.contains(&flag) {
            return Err(output_usage_error(format!("未知选项 {flag:?}")));
        }
        let val = output_next_value(args, &mut i, flag)?;
        let dup = || output_usage_error(format!("重复的 {flag}"));
        match flag {
            "--case" => {
                if o.case.is_some() {
                    return Err(dup());
                }
                o.case = Some(PathBuf::from(val));
            }
            "--older" => {
                if o.older.is_some() {
                    return Err(dup());
                }
                o.older = Some(PathBuf::from(val));
            }
            "--newer" => {
                if o.newer.is_some() {
                    return Err(dup());
                }
                o.newer = Some(PathBuf::from(val));
            }
            "--finding" => {
                if o.finding.is_some() {
                    return Err(dup());
                }
                if val.is_empty() {
                    return Err(output_usage_error("--finding 不得为空"));
                }
                o.finding = Some(val);
            }
            "--format" => {
                if o.format.is_some() {
                    return Err(dup());
                }
                o.format = Some(val);
            }
            "--out" => {
                if o.out.is_some() {
                    return Err(dup());
                }
                o.out = Some(PathBuf::from(val));
            }
            "--limit" => {
                if o.limit.is_some() {
                    return Err(dup());
                }
                let n: u32 = val.parse().map_err(|_| {
                    output_usage_error(format!(
                        "--limit 需要 1..={} 的整数，收到 {val:?}",
                        bh_output::MAX_EVIDENCE_LIMIT
                    ))
                })?;
                if n == 0 || n > bh_output::MAX_EVIDENCE_LIMIT {
                    return Err(output_usage_error(format!(
                        "--limit 需要 1..={} 的整数，收到 {val:?}",
                        bh_output::MAX_EVIDENCE_LIMIT
                    )));
                }
                o.limit = Some(n);
            }
            "--max-bytes" => {
                if o.max_bytes.is_some() {
                    return Err(dup());
                }
                let n: usize = val.parse().map_err(|_| {
                    output_usage_error(format!(
                        "--max-bytes 需要 1..={} 的整数，收到 {val:?}",
                        bh_output::AI_CONTEXT_MAX_BYTES
                    ))
                })?;
                if n == 0 || n > bh_output::AI_CONTEXT_MAX_BYTES {
                    return Err(output_usage_error(format!(
                        "--max-bytes 需要 1..={} 的整数，收到 {val:?}",
                        bh_output::AI_CONTEXT_MAX_BYTES
                    )));
                }
                o.max_bytes = Some(n);
            }
            "--max-job-rows" => {
                if o.max_job_rows.is_some() {
                    return Err(dup());
                }
                let n = val
                    .parse::<usize>()
                    .ok()
                    .filter(|n| *n <= 64)
                    .ok_or_else(|| output_usage_error("--max-job-rows 需要 0..=64 的整数"))?;
                o.max_job_rows = Some(n);
            }
            "--max-findings" => {
                if o.max_findings.is_some() {
                    return Err(dup());
                }
                let n = val
                    .parse::<usize>()
                    .ok()
                    .filter(|n| (1..=bh_output::MAX_FINDINGS_LIMIT).contains(n))
                    .ok_or_else(|| {
                        output_usage_error(format!(
                            "--max-findings 需要 1..={} 的整数",
                            bh_output::MAX_FINDINGS_LIMIT
                        ))
                    })?;
                o.max_findings = Some(n);
            }
            "--job-pairs-input" => {
                if o.job_pairs_input.is_some() {
                    return Err(dup());
                }
                o.job_pairs_input = Some(PathBuf::from(val));
            }
            "--history-input" => {
                if o.history_input.is_some() {
                    return Err(dup());
                }
                o.history_input = Some(PathBuf::from(val));
            }
            "--vendor-window-start-us" => {
                if o.vendor_window_start_us.is_some() {
                    return Err(dup());
                }
                o.vendor_window_start_us = Some(val.parse().map_err(|_| {
                    output_usage_error("--vendor-window-start-us 需要 Unix 微秒整数")
                })?);
            }
            "--vendor-window-end-us" => {
                if o.vendor_window_end_us.is_some() {
                    return Err(dup());
                }
                o.vendor_window_end_us = Some(val.parse().map_err(|_| {
                    output_usage_error("--vendor-window-end-us 需要 Unix 微秒整数")
                })?);
            }
            "--power-monitor-input" => {
                if o.power_monitor_input.is_some() {
                    return Err(dup());
                }
                o.power_monitor_input = Some(PathBuf::from(val));
            }
            "--kernel-trace-input" => {
                if o.kernel_trace_input.is_some() {
                    return Err(dup());
                }
                o.kernel_trace_input = Some(PathBuf::from(val));
            }
            "--kernel-device" => {
                if o.kernel_device.is_some() {
                    return Err(dup());
                }
                o.kernel_device = Some(val);
            }
            "--rules-config" => {
                if o.rules_config.is_some() {
                    return Err(dup());
                }
                o.rules_config = Some(PathBuf::from(val));
            }
            "--jbc-diagnostics-input" => {
                if o.jbc_diagnostics_input.is_some() {
                    return Err(dup());
                }
                o.jbc_diagnostics_input = Some(PathBuf::from(val));
            }
            "--ctf-input" => {
                if o.ctf_input.is_some() {
                    return Err(dup());
                }
                o.ctf_input = Some(PathBuf::from(val));
            }
            "--gcf-input" => {
                if o.gcf_input.is_some() {
                    return Err(dup());
                }
                o.gcf_input = Some(PathBuf::from(val));
            }
            "--awl-input" => {
                if o.awl_input.is_some() {
                    return Err(dup());
                }
                o.awl_input = Some(PathBuf::from(val));
            }
            "--fgs-input" => {
                if o.fgs_input.is_some() {
                    return Err(dup());
                }
                o.fgs_input = Some(PathBuf::from(val));
            }
            "--wmct-input" => {
                if o.wmct_input.is_some() {
                    return Err(dup());
                }
                o.wmct_input = Some(PathBuf::from(val));
            }
            "--suspend-chain-input" => {
                if o.suspend_chain_input.is_some() {
                    return Err(dup());
                }
                o.suspend_chain_input = Some(PathBuf::from(val));
            }
            "--connectivity-input" => {
                if o.connectivity_input.is_some() {
                    return Err(dup());
                }
                o.connectivity_input = Some(PathBuf::from(val));
            }
            other => return Err(output_usage_error(format!("未知选项 {other:?}"))),
        }
        i += 1;
    }
    Ok(o)
}

fn load_rule_config(
    path: Option<&Path>,
) -> Result<Option<bh_output::rule_config::RuleConfig>, bh_output::OutputError> {
    let Some(path) = path else {
        return Ok(None);
    };
    let text = std::fs::read_to_string(path).map_err(|e| {
        bh_output::OutputError::InputIo(format!("rules config {}: {e}", path.display()))
    })?;
    bh_output::rule_config::RuleConfig::from_json(&text)
        .map(Some)
        .map_err(bh_output::OutputError::Usage)
}

fn require_json_format(format: &Option<String>) -> Result<(), bh_output::OutputError> {
    match format.as_deref() {
        None | Some("json") => Ok(()),
        Some(other) => Err(bh_output::OutputError::UnsupportedFormat(format!(
            "不支持的 --format {other:?}（M1 仅 json）"
        ))),
    }
}

fn print_m19<T: serde::Serialize>(value: &T) -> ExitCode {
    match bh_output::to_json_line(value) {
        Ok(line) => {
            print!("{line}");
            ExitCode::from(0)
        }
        Err(e) => output_error_exit(&e),
    }
}

fn cmd_validate(args: &[String]) -> Result<ExitCode, String> {
    let opts = match parse_m19(args, &["--case", "--format"]) {
        Ok(v) => v,
        Err(e) => return Ok(output_error_exit(&e)),
    };
    let case = match opts.case {
        Some(c) => c,
        None => {
            return Ok(output_error_exit(&output_usage_error(
                "validate 需要 --case",
            )));
        }
    };
    if let Err(e) = require_json_format(&opts.format) {
        return Ok(output_error_exit(&e));
    }
    match bh_output::validate_case(&case) {
        Ok(report) => Ok(print_m19(&report)),
        Err(e) => Ok(output_error_exit(&e)),
    }
}

fn cmd_evidence(args: &[String]) -> Result<ExitCode, String> {
    let opts = match parse_m19(args, &["--case", "--finding", "--limit", "--format"]) {
        Ok(v) => v,
        Err(e) => return Ok(output_error_exit(&e)),
    };
    let case = match opts.case {
        Some(c) => c,
        None => {
            return Ok(output_error_exit(&output_usage_error(
                "evidence 需要 --case",
            )));
        }
    };
    let finding = match opts.finding {
        Some(f) => f,
        None => {
            return Ok(output_error_exit(&output_usage_error(
                "evidence 需要 --finding",
            )));
        }
    };
    if let Err(e) = require_json_format(&opts.format) {
        return Ok(output_error_exit(&e));
    }
    let limit = opts.limit.unwrap_or(bh_output::DEFAULT_EVIDENCE_LIMIT);
    match bh_output::evidence(&case, &finding, limit) {
        Ok(frame) => Ok(print_m19(&frame)),
        Err(e) => Ok(output_error_exit(&e)),
    }
}

fn cmd_diff(args: &[String]) -> Result<ExitCode, String> {
    let opts = match parse_m19(args, &["--older", "--newer", "--out", "--format"]) {
        Ok(v) => v,
        Err(e) => return Ok(output_error_exit(&e)),
    };
    let older = match opts.older {
        Some(p) => p,
        None => return Ok(output_error_exit(&output_usage_error("diff 需要 --older"))),
    };
    let newer = match opts.newer {
        Some(p) => p,
        None => return Ok(output_error_exit(&output_usage_error("diff 需要 --newer"))),
    };
    if let Err(e) = require_json_format(&opts.format) {
        return Ok(output_error_exit(&e));
    }
    let report = match bh_output::diff_cases(&older, &newer) {
        Ok(r) => r,
        Err(e) => return Ok(output_error_exit(&e)),
    };
    if let Some(out) = opts.out {
        let json = match bh_output::to_json_line(&report) {
            Ok(j) => j,
            Err(e) => return Ok(output_error_exit(&e)),
        };
        if let Err(e) = std::fs::write(&out, json) {
            return Ok(output_error_exit(&bh_output::OutputError::InputIo(
                format!("cannot write diff report: {e}"),
            )));
        }
    }
    Ok(print_m19(&report))
}

fn cmd_export(args: &[String]) -> Result<ExitCode, String> {
    cmd_export_with_source_budget(args, &bh_engine::SourceBudget::default(), &mut Vec::new())
}

fn cmd_export_with_source_budget(
    args: &[String],
    source_budget: &bh_engine::SourceBudget,
    export_notes: &mut Vec<String>,
) -> Result<ExitCode, String> {
    let budget_args = match extract_budget_args(args) {
        Ok(value) => value,
        Err(e) => return Ok(output_error_exit(&output_usage_error(e))),
    };
    let source_budget = if budget_args.explicit {
        &budget_args.budget
    } else {
        source_budget
    };
    let args = budget_args.args.as_slice();
    let v2_flags = match extract_v2_export_flags(args) {
        Ok(v) => v,
        Err(e) => return Ok(output_error_exit(&e)),
    };
    let opts = match parse_m19(
        &v2_flags.rest_args,
        &[
            "--case",
            "--format",
            "--out",
            "--job-pairs-input",
            "--history-input",
            "--power-monitor-input",
            "--kernel-trace-input",
            "--kernel-device",
            "--jbc-diagnostics-input",
            "--ctf-input",
            "--gcf-input",
            "--awl-input",
            "--fgs-input",
            "--wmct-input",
            "--suspend-chain-input",
            "--connectivity-input",
        ],
    ) {
        Ok(v) => v,
        Err(e) => return Ok(output_error_exit(&e)),
    };
    let case = match opts.case {
        Some(c) => c,
        None => return Ok(output_error_exit(&output_usage_error("export 需要 --case"))),
    };
    let out = match opts.out {
        Some(p) => p,
        None => return Ok(output_error_exit(&output_usage_error("export 需要 --out"))),
    };
    if v2_flags.open && opts.format.as_deref() != Some("html") {
        return Ok(output_error_exit(&output_usage_error(
            "--open 仅支持 --format html（请显式指定 --format html）",
        )));
    }
    if !v2_flags.ui_v2
        && (v2_flags.insights_input.is_some()
            || !v2_flags.power_snapshots.is_empty()
            || v2_flags.display_timezone.is_some())
    {
        return Ok(output_error_exit(&output_usage_error(
            "--power-snapshot / --insights-input / --display-timezone 需与 --ui-v2 一起使用",
        )));
    }
    if v2_flags.ui_v2 && opts.format.as_deref() != Some("html") {
        return Ok(output_error_exit(&output_usage_error(
            "--ui-v2 仅支持 --format html（请显式指定 --format html）",
        )));
    }
    match opts.format.as_deref() {
        None | Some("ndjson") => {
            if opts.job_pairs_input.is_some() {
                return Ok(output_error_exit(&output_usage_error(
                    "export --format ndjson 不支持 --job-pairs-input（read-time job-pairs 仅 html）",
                )));
            }
            if opts.history_input.is_some() {
                return Ok(output_error_exit(&output_usage_error(
                    "export --format ndjson 不支持 --history-input（read-time B2 呈现仅 html）",
                )));
            }
            if opts.power_monitor_input.is_some()
                || opts.kernel_trace_input.is_some()
                || opts.kernel_device.is_some()
            {
                return Ok(output_error_exit(&output_usage_error(
                    "export --format ndjson 不支持 Power Monitor / Kernel Trace 输入（仅 html）",
                )));
            }
            if opts.jbc_diagnostics_input.is_some() {
                return Ok(output_error_exit(&output_usage_error(
                    "export --format ndjson 不支持 --jbc-diagnostics-input（read-time JBC 呈现仅 html）",
                )));
            }
            if opts.ctf_input.is_some() {
                return Ok(output_error_exit(&output_usage_error(
                    "export --format ndjson 不支持 --ctf-input（read-time ctf 呈现仅 html）",
                )));
            }
            if opts.gcf_input.is_some() {
                return Ok(output_error_exit(&output_usage_error(
                    "export --format ndjson 不支持 --gcf-input（read-time gcf 呈现仅 html）",
                )));
            }
            if opts.awl_input.is_some() {
                return Ok(output_error_exit(&output_usage_error(
                    "export --format ndjson 不支持 --awl-input（read-time awl 呈现仅 html）",
                )));
            }
            if opts.fgs_input.is_some() {
                return Ok(output_error_exit(&output_usage_error(
                    "export --format ndjson 不支持 --fgs-input（read-time fgs 呈现仅 html）",
                )));
            }
            if opts.wmct_input.is_some() {
                return Ok(output_error_exit(&output_usage_error(
                    "export --format ndjson 不支持 --wmct-input（read-time wmct 呈现仅 html）",
                )));
            }
            if opts.suspend_chain_input.is_some() {
                return Ok(output_error_exit(&output_usage_error(
                    "export --format ndjson 不支持 --suspend-chain-input（read-time suspend-chain 呈现仅 html）",
                )));
            }
            if opts.connectivity_input.is_some() {
                return Ok(output_error_exit(&output_usage_error(
                    "export --format ndjson 不支持 --connectivity-input（read-time connectivity 呈现仅 html）",
                )));
            }
            match bh_output::export_ndjson(&case, &out) {
                Ok(manifest) => Ok(print_m19(&manifest)),
                Err(e) => Ok(output_error_exit(&e)),
            }
        }
        Some("html") => {
            if v2_flags.ui_v2 {
                let dedicated = DedicatedExportInputs {
                    job_pairs: opts.job_pairs_input,
                    history: opts.history_input,
                    pm: opts.power_monitor_input,
                    kt: opts.kernel_trace_input,
                    kdev: opts.kernel_device,
                    jbc: opts.jbc_diagnostics_input,
                    ctf: opts.ctf_input,
                    gcf: opts.gcf_input,
                    awl: opts.awl_input,
                    fgs: opts.fgs_input,
                    wmct: opts.wmct_input,
                    suspend_chain: opts.suspend_chain_input,
                    connectivity: opts.connectivity_input,
                };
                let r = run_v2_export_html(case, out.clone(), &v2_flags, dedicated, source_budget);
                if v2_flags.open && matches!(r, Ok(c) if c == ExitCode::from(0)) {
                    pipeline::warn_if_open_failed(&out.join(bh_output::HTML_REPORT_FILE));
                }
                return r;
            }
            if opts.kernel_trace_input.is_some() != opts.kernel_device.is_some() {
                return Ok(output_error_exit(&output_usage_error(
                    "--kernel-trace-input 与 --kernel-device 必须同时提供",
                )));
            }
            if (opts.power_monitor_input.is_some() || opts.kernel_trace_input.is_some())
                && opts.history_input.is_none()
            {
                return Ok(output_error_exit(&output_usage_error(
                    "Power Monitor / Kernel Trace 合并导出需要 --history-input",
                )));
            }
            let presentation = ReportPresentation {
                correct_rate_columns: true,
                display_timezone: v2_flags.display_timezone.clone(),
            };
            let view = match opts.job_pairs_input.as_deref() {
                Some(input) => match prepare_job_pairs_view_with_budget(input, source_budget) {
                    Ok(v) => Some(v),
                    Err(e) => return Ok(job_pairs_prepare_error_exit(&e)),
                },
                None => None,
            };
            let history = match opts.history_input.as_deref() {
                Some(input) => match derive_history_findings_view_with_aux(
                    input,
                    opts.power_monitor_input.as_deref(),
                    opts.kernel_trace_input.as_deref(),
                    opts.kernel_device.as_deref(),
                    true,
                    source_budget,
                    &bh_output::rule_config::HistoryRuleConfig::default(),
                    &presentation,
                    bh_output::MAX_FINDINGS,
                ) {
                    // P102：单次派生同时携带 B2 view 与 Timeline 视图（同一 source_id）。
                    Ok(d) => d.timeline.map(|t| (d.view, t)),
                    Err(e) => return Ok(history_presentation_error_exit(&e)),
                },
                None => None,
            };
            let jbc_diag = match opts.jbc_diagnostics_input.as_deref() {
                Some(input) => match prepare_jbc_diagnostics_with_budget(input, source_budget) {
                    Ok(d) => Some(d),
                    Err(e) => return Ok(job_pairs_prepare_error_exit(&e)),
                },
                None => None,
            };
            let ctf = match opts.ctf_input.as_deref() {
                Some(input) => {
                    match prepare_cpu_frequency_view(input, CpuFrequencyKind::Ctf, source_budget) {
                        Ok(CpuFrequencyLoaded::Ctf(v)) => Some(v),
                        Ok(CpuFrequencyLoaded::Gcf(_)) => unreachable!(),
                        Err(e) => return Ok(job_pairs_prepare_error_exit(&e)),
                    }
                }
                None => None,
            };
            let gcf = match opts.gcf_input.as_deref() {
                Some(input) => {
                    match prepare_cpu_frequency_view(input, CpuFrequencyKind::Gcf, source_budget) {
                        Ok(CpuFrequencyLoaded::Gcf(v)) => Some(v),
                        Ok(CpuFrequencyLoaded::Ctf(_)) => unreachable!(),
                        Err(e) => return Ok(job_pairs_prepare_error_exit(&e)),
                    }
                }
                None => None,
            };
            let awl = match opts.awl_input.as_deref() {
                Some(input) => match prepare_aggregated_wakelock_view(input, source_budget) {
                    Ok(v) => Some(v),
                    Err(e) => return Ok(job_pairs_prepare_error_exit(&e)),
                },
                None => None,
            };
            let fgs = match opts.fgs_input.as_deref() {
                Some(input) => match prepare_fgs_view(input, source_budget) {
                    Ok(v) => Some(v),
                    Err(e) => return Ok(job_pairs_prepare_error_exit(&e)),
                },
                None => None,
            };
            let wmct = match opts.wmct_input.as_deref() {
                Some(input) => match prepare_wmct_view(input, source_budget) {
                    Ok(v) => Some(v),
                    Err(e) => return Ok(job_pairs_prepare_error_exit(&e)),
                },
                None => None,
            };
            let overview_raw = opts.history_input.as_deref().and_then(|p| {
                bh_source::read_main_entry_bytes(p, source_budget)
                    .ok()
                    .map(|m| String::from_utf8_lossy(&m.bytes).into_owned())
            });
            let overview_raw_str = overview_raw.as_deref();
            let res = match bh_output::export_html_with_views_and_timeline_with_notes(
                &case,
                &out,
                view.as_ref(),
                history.as_ref().map(|h| &h.0),
                jbc_diag.as_ref(),
                ctf.as_ref(),
                gcf.as_ref(),
                awl.as_ref(),
                fgs.as_ref(),
                wmct.as_ref(),
                history.as_ref().map(|h| &h.1),
                overview_raw_str,
            ) {
                Ok((manifest, notes)) => {
                    export_notes.extend(notes);
                    Ok(print_m19(&manifest))
                }
                Err(e) => Ok(output_error_exit(&e)),
            };
            if v2_flags.open && matches!(res, Ok(c) if c == ExitCode::from(0)) {
                pipeline::warn_if_open_failed(&out.join(bh_output::HTML_REPORT_FILE));
            }
            res
        }
        Some(other) => Ok(output_error_exit(
            &bh_output::OutputError::UnsupportedFormat(format!(
                "不支持的 --format {other:?}（支持 ndjson|html）"
            )),
        )),
    }
}

/// P27／M2：ai-context（有界·脱敏·确定性；P32 findings 有界摘要升格）。
fn cmd_ai_context(args: &[String]) -> Result<ExitCode, String> {
    let budget_args = match extract_budget_args(args) {
        Ok(value) => value,
        Err(e) => return Ok(output_error_exit(&output_usage_error(e))),
    };
    let source_budget = &budget_args.budget;
    let opts = match parse_m19(
        &budget_args.args,
        &[
            "--case",
            "--format",
            "--max-bytes",
            "--max-job-rows",
            "--job-pairs-input",
            "--history-input",
            "--jbc-diagnostics-input",
            "--ctf-input",
            "--gcf-input",
            "--awl-input",
            "--fgs-input",
            "--wmct-input",
            "--suspend-chain-input",
            "--connectivity-input",
            "--vendor-window-start-us",
            "--vendor-window-end-us",
        ],
    ) {
        Ok(v) => v,
        Err(e) => return Ok(output_error_exit(&e)),
    };
    let case = match opts.case {
        Some(c) => c,
        None => {
            return Ok(output_error_exit(&output_usage_error(
                "ai-context 需要 --case",
            )));
        }
    };
    if let Err(e) = require_json_format(&opts.format) {
        return Ok(output_error_exit(&e));
    }
    let max_bytes = opts.max_bytes.unwrap_or(bh_output::AI_CONTEXT_MAX_BYTES);
    let view = match opts.job_pairs_input.as_deref() {
        Some(input) => match prepare_job_pairs_view(input, source_budget) {
            Ok(v) => Some(v),
            Err(e) => return Ok(job_pairs_prepare_error_exit(&e)),
        },
        None => None,
    };
    let history = match opts.history_input.as_deref() {
        Some(input) => match derive_history_findings_view_for_ai(input, source_budget) {
            Ok(d) => Some(d.view),
            Err(e) => return Ok(history_presentation_error_exit(&e)),
        },
        None => None,
    };
    let jbc_diag = match opts.jbc_diagnostics_input.as_deref() {
        Some(input) => match prepare_jbc_diagnostics_with_budget(input, source_budget) {
            Ok(d) => Some(d),
            Err(e) => return Ok(job_pairs_prepare_error_exit(&e)),
        },
        None => None,
    };
    let ctf = match opts.ctf_input.as_deref() {
        Some(input) => {
            match prepare_cpu_frequency_view(input, CpuFrequencyKind::Ctf, source_budget) {
                Ok(CpuFrequencyLoaded::Ctf(v)) => Some(v),
                Ok(CpuFrequencyLoaded::Gcf(_)) => unreachable!(),
                Err(e) => return Ok(job_pairs_prepare_error_exit(&e)),
            }
        }
        None => None,
    };
    let gcf = match opts.gcf_input.as_deref() {
        Some(input) => {
            match prepare_cpu_frequency_view(input, CpuFrequencyKind::Gcf, source_budget) {
                Ok(CpuFrequencyLoaded::Gcf(v)) => Some(v),
                Ok(CpuFrequencyLoaded::Ctf(_)) => unreachable!(),
                Err(e) => return Ok(job_pairs_prepare_error_exit(&e)),
            }
        }
        None => None,
    };
    let awl = match opts.awl_input.as_deref() {
        Some(input) => match prepare_aggregated_wakelock_view(input, source_budget) {
            Ok(v) => Some(v),
            Err(e) => return Ok(job_pairs_prepare_error_exit(&e)),
        },
        None => None,
    };
    let fgs = match opts.fgs_input.as_deref() {
        Some(input) => match prepare_fgs_view(input, source_budget) {
            Ok(v) => Some(v),
            Err(e) => return Ok(job_pairs_prepare_error_exit(&e)),
        },
        None => None,
    };
    let wmct = match opts.wmct_input.as_deref() {
        Some(input) => match prepare_wmct_view(input, source_budget) {
            Ok(v) => Some(v),
            Err(e) => return Ok(job_pairs_prepare_error_exit(&e)),
        },
        None => None,
    };
    let suspend_chain = match opts.suspend_chain_input.as_deref() {
        Some(input) => match prepare_suspend_chain_view(input, source_budget) {
            Ok(v) => Some(v),
            Err(e) => return Ok(job_pairs_prepare_error_exit(&e)),
        },
        None => None,
    };
    let connectivity = match opts.connectivity_input.as_deref() {
        Some(input) => match prepare_connectivity_view(input, source_budget) {
            Ok(v) => Some(v),
            Err(e) => return Ok(job_pairs_prepare_error_exit(&e)),
        },
        None => None,
    };
    let vendor_window = match (opts.vendor_window_start_us, opts.vendor_window_end_us) {
        (Some(from), Some(to)) if from >= 0 && to > from => Some((from, to)),
        (None, None) => None,
        _ => {
            return Ok(output_error_exit(&output_usage_error(
                "--vendor-window-start-us / --vendor-window-end-us 必须成对给出且 end > start",
            )));
        }
    };
    match bh_output::build_ai_context_with_views_and_job_limit_and_vendor_window(
        &case,
        max_bytes,
        view.as_ref(),
        history.as_ref(),
        jbc_diag.as_ref(),
        ctf.as_ref(),
        gcf.as_ref(),
        awl.as_ref(),
        fgs.as_ref(),
        wmct.as_ref(),
        opts.max_job_rows
            .unwrap_or(bh_output::job_pairs::JOB_PAIRS_AI_LIMIT),
        vendor_window,
    ) {
        Ok(ctx) => {
            // read-time 新数据面有界摘要（top N 跟随既有 selection_rules 风格）；
            // 无旗标时输出字节不变（不新增键）。
            if suspend_chain.is_none() && connectivity.is_none() {
                return Ok(print_m19(&ctx));
            }
            let mut val = match serde_json::to_value(&ctx) {
                Ok(v) => v,
                Err(e) => {
                    return Ok(output_error_exit(&bh_output::OutputError::Internal(format!(
                        "ai-context serialize: {e}"
                    ))))
                }
            };
            if let Some(v) = suspend_chain.as_ref() {
                val["suspend_chain_facts"] = bh_timelines::suspend_chain::ai_summary(v, 10);
            }
            if let Some(v) = connectivity.as_ref() {
                val["connectivity_facts"] = bh_timelines::connectivity_facts::ai_summary(v, 10);
            }
            Ok(print_m19(&val))
        }
        Err(e) => Ok(output_error_exit(&e)),
    }
}

/// P32／价值层最小面：findings/v1（A 类异常信号＋证据引用；读时派生，确定性）。
fn cmd_findings(args: &[String]) -> Result<ExitCode, String> {
    let opts = match parse_m19(
        args,
        &["--case", "--format", "--rules-config", "--max-findings"],
    ) {
        Ok(v) => v,
        Err(e) => return Ok(output_error_exit(&e)),
    };
    let case = match opts.case {
        Some(c) => c,
        None => {
            return Ok(output_error_exit(&output_usage_error(
                "findings 需要 --case",
            )));
        }
    };
    if let Err(e) = require_json_format(&opts.format) {
        return Ok(output_error_exit(&e));
    }
    let result = match load_rule_config(opts.rules_config.as_deref()) {
        Ok(Some(config)) => match config.findings() {
            Ok(config) => bh_output::build_findings_with_config_and_limit(
                &case,
                &config,
                opts.max_findings.unwrap_or(bh_output::MAX_FINDINGS),
            ),
            Err(e) => return Ok(output_error_exit(&bh_output::OutputError::Usage(e))),
        },
        Ok(None) => bh_output::build_findings(&case),
        Err(e) => return Ok(output_error_exit(&e)),
    };
    match result {
        Ok(report) => Ok(print_m19(&report)),
        Err(e) => Ok(output_error_exit(&e)),
    }
}

/// P33／F-01：Top 应用时窗归因（多快照 checkin-delta；attribution/v1）。
/// 编排：extract 排序（dumpstate 时间序）→ 相邻对＋首末 compare_checkin（仅 Delta
/// 合格）→ build_attribution（守恒/Top-N/null 窗）。bh-engine/bh-delta 零改动复用。
fn cmd_attribute(args: &[String]) -> Result<ExitCode, String> {
    let budget_args = extract_budget_args(args)?;
    let args = budget_args.args.as_slice();
    let mut inputs: Vec<PathBuf> = Vec::new();
    let mut top: Option<u32> = None;
    let mut format: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" | "--top" | "--format" => {
                let flag = args[i].as_str();
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("{flag} 缺少值\n{}", usage()))?;
                match flag {
                    "--input" => inputs.push(PathBuf::from(v)),
                    "--top" => {
                        let n: u32 = v.parse().map_err(|_| {
                            format!(
                                "--top 需要 1..={} 的整数\n{}",
                                bh_output::ATTRIBUTION_TOP_MAX,
                                usage()
                            )
                        })?;
                        if !(1..=bh_output::ATTRIBUTION_TOP_MAX).contains(&n) {
                            return Err(format!(
                                "--top 需要 1..={} 的整数\n{}",
                                bh_output::ATTRIBUTION_TOP_MAX,
                                usage()
                            ));
                        }
                        top = Some(n);
                    }
                    _ => format = Some(v.to_string()),
                }
            }
            other => return Err(format!("未知选项 {other:?}\n{}", usage())),
        }
        i += 1;
    }
    if inputs.len() < 2 {
        return Err(format!("attribute 需要至少 2 个 --input\n{}", usage()));
    }
    if format.as_deref() != Some("json") {
        return Ok(output_error_exit(
            &bh_output::OutputError::UnsupportedFormat(format!(
                "不支持的 --format {:?}（支持 json）",
                format
            )),
        ));
    }
    let top = top.unwrap_or(bh_output::ATTRIBUTION_TOP_DEFAULT);
    let budget = budget_args.budget;

    // 逐快照 extract（排序元信息＋身份）。
    let mut extracted = Vec::new();
    for path in &inputs {
        match bh_engine::extract_checkin_records(path, &budget) {
            Ok(out) => extracted.push(out),
            Err(e) => {
                let (exit, obj) = error_object(&e);
                eprintln!("{}", serde_json::to_string(&obj).unwrap());
                return Ok(ExitCode::from(exit));
            }
        }
    }
    // 时间序（dumpstate µs；None→0；tie 按 total_realtime 降序→输入序，确定）。
    let bt_total = |out: &bh_engine::ExtractOutcome| -> Option<i64> {
        out.raw
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.bt")
            .and_then(|r| r.values.get("total_realtime_msec"))
            .and_then(|v| match v {
                bh_record::RecordValue::Int(i) => Some(*i),
                bh_record::RecordValue::Float(f) => Some(*f as i64),
                _ => None,
            })
    };
    let mut order: Vec<usize> = (0..extracted.len()).collect();
    order.sort_by(|&a, &b| {
        let da = extracted[a].dumpstate_utc_us.unwrap_or(0);
        let db = extracted[b].dumpstate_utc_us.unwrap_or(0);
        da.cmp(&db)
            .then_with(|| bt_total(&extracted[b]).cmp(&bt_total(&extracted[a])))
            .then_with(|| a.cmp(&b))
    });
    let sorted: Vec<&bh_engine::ExtractOutcome> = order.iter().map(|&i| &extracted[i]).collect();
    let sorted_paths: Vec<&PathBuf> = order.iter().map(|&i| &inputs[i]).collect();

    // 相邻对＋首末 compare_checkin；仅 Delta 合格。
    let mut window_records: Vec<Vec<bh_record::StandardRecord>> = Vec::new();
    let mut warning_codes: Vec<String> = Vec::new();
    let mut pairs: Vec<(usize, usize)> = (0..sorted.len() - 1).map(|i| (i, i + 1)).collect();
    pairs.push((0, sorted.len() - 1));
    let mut total_records: Option<Vec<bh_record::StandardRecord>> = None;
    for (pi, &(a, b)) in pairs.iter().enumerate() {
        let report = match bh_engine::compare_checkin(sorted_paths[a], sorted_paths[b], &budget) {
            Ok(r) => r,
            Err(e) => {
                let (exit, obj) = compare_error_object(&e);
                eprintln!("{}", serde_json::to_string(&obj).unwrap());
                return Ok(ExitCode::from(exit));
            }
        };
        if report.mode.as_str() != "delta" {
            return Ok(output_error_exit(&bh_output::OutputError::InputCorrupt(
                format!(
                    "attribution requires delta mode (same device and same start anchor); got {}",
                    report.mode.as_str()
                ),
            )));
        }
        for w in &report.warnings {
            warning_codes.push(w.code().to_string());
        }
        let records = report
            .results
            .first()
            .map(|item| item.envelope.records.clone())
            .unwrap_or_default();
        if pi == pairs.len() - 1 {
            total_records = Some(records);
        } else {
            window_records.push(records);
        }
    }
    let total_records = total_records.unwrap_or_default();

    let snapshots: Vec<bh_output::SnapshotInfo> = sorted
        .iter()
        .enumerate()
        .map(|(idx, out)| bh_output::SnapshotInfo {
            index: idx as u32,
            dumpstate_utc_us: out.dumpstate_utc_us.unwrap_or(0),
            total_realtime_msec: bt_total(out),
            envelope_id: out.envelope.envelope_id.clone(),
        })
        .collect();
    let windows: Vec<bh_output::WindowInfo> = (0..sorted.len() - 1)
        .map(|i| bh_output::WindowInfo {
            index: i as u32,
            from_us: sorted[i].dumpstate_utc_us.unwrap_or(0),
            to_us: sorted[i + 1].dumpstate_utc_us.unwrap_or(0),
        })
        .collect();

    match bh_output::build_attribution(
        snapshots,
        windows,
        &window_records,
        &total_records,
        &warning_codes,
        top,
    ) {
        Ok(report) => Ok(print_m19(&report)),
        Err(e) => Ok(output_error_exit(&e)),
    }
}

/// P43a/B4 单快照 per-app 耗电排名（power-use/v1）：extract 车道 raw pwi uid 行
/// 直消（AOSP on-device 估算，DataNature=Estimated；**自本次充电以来累计，非最近
/// 时窗**——时窗归因属 P43b 多快照 delta）。编排：extract_records→build_power_use；
/// 无 compare/case store/投影依赖（单快照不受 11..21 门限）；既有面零改动。
fn cmd_power_use(args: &[String]) -> Result<ExitCode, String> {
    let budget_args = extract_budget_args(args)?;
    let args = budget_args.args.as_slice();
    let budget = budget_args.budget;
    let mut input: Option<PathBuf> = None;
    let mut top: Option<u32> = None;
    let mut format: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" | "--top" | "--format" => {
                let flag = args[i].as_str();
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("{flag} 缺少值\n{}", usage()))?;
                match flag {
                    "--input" => {
                        if input.is_some() {
                            return Err(format!("power-use 仅接受一个 --input\n{}", usage()));
                        }
                        input = Some(PathBuf::from(v));
                    }
                    "--top" => {
                        let n: u32 = v.parse().map_err(|_| {
                            format!(
                                "--top 需要 1..={} 的整数\n{}",
                                bh_output::POWER_USE_TOP_MAX,
                                usage()
                            )
                        })?;
                        if !(1..=bh_output::POWER_USE_TOP_MAX).contains(&n) {
                            return Err(format!(
                                "--top 需要 1..={} 的整数\n{}",
                                bh_output::POWER_USE_TOP_MAX,
                                usage()
                            ));
                        }
                        top = Some(n);
                    }
                    _ => format = Some(v.to_string()),
                }
            }
            other => return Err(format!("未知选项 {other:?}\n{}", usage())),
        }
        i += 1;
    }
    let input = input.ok_or_else(|| format!("power-use 需要 --input\n{}", usage()))?;
    // P50：json|html 双格式（html＝自包含静态面板，extract 车道；其他→3）。
    if !matches!(format.as_deref(), None | Some("json") | Some("html")) {
        return Ok(output_error_exit(
            &bh_output::OutputError::UnsupportedFormat(format!(
                "不支持的 --format {:?}（支持 json|html）",
                format
            )),
        ));
    }
    let top = top.unwrap_or(bh_output::POWER_USE_TOP_DEFAULT);
    let out = match bh_engine::extract_checkin_records(&input, &budget) {
        Ok(out) => out,
        Err(e) => {
            let (exit, obj) = error_object(&e);
            eprintln!("{}", serde_json::to_string(&obj).unwrap());
            return Ok(ExitCode::from(exit));
        }
    };
    let report = bh_output::build_power_use(
        &out.raw.records,
        &out.source_id,
        out.dumpstate_utc_us,
        out.stats.report_version,
        top,
    );
    // P50：html→stdout 仅 HTML（渲染串尾 \n，print! 不另加行）＋stderr 空＋exit 0；
    // json 行为零改动（print_m19 原路径）。
    if format.as_deref() == Some("html") {
        print!("{}", bh_output::render_power_use_html(&report));
        return Ok(ExitCode::from(0));
    }
    Ok(print_m19(&report))
}

/// P43b/B4 时窗 per-app mAh 矩阵（power-window/v1；D6-W 独立车道 raw 直消＋冻结
/// 语义等价对拍，零 golden 漂移）：N≥2 同放电会话快照；相邻窗＋全程，每窗 Top＋
/// 全程 Top 同表；负窗＝估算重分摊注解；PARTIAL_DATA null 不猜 0。
/// 门（P49/D8 扩展）：逐快照 vers **11..=36**（P26 登记上界；冻结 compare 链
/// 11..21 零改动）＋same-start（bt.start_clock_time_msec f64 精确相等，
/// registry:3624）＋身份三态（全 DeviceID 有效精确相等→device_id／全无效且
/// fingerprint 非空精确相等→fingerprint_fallback／混合或证据缺→拒，fail-closed）。
/// 成功 stdout 仅 power-window/v1 JSON、stderr 空；错误出口复用登记码（零新码）：
/// vers 越界→3 UNSUPPORTED_VERSION（compare 先例）/锚点/身份不符→2 INPUT_CORRUPT/
/// 用法→64/format→3/输入→2（error-codes.json exit_codes）。
/// 多快照 `power-window` 门控与报告构建（自 `cmd_power_window` 原逻辑提取；stderr 与退出码与 `cmd_power_window` 完全一致）。
/// 调用方负责传入至少 2 个路径并确认输出目录尚未创建（失败返回 `Err(ExitCode)`，无任何部分产物）。
fn prepare_power_window_report_checked(
    inputs: &[PathBuf],
    top: u32,
    budget: &bh_engine::SourceBudget,
) -> Result<bh_output::PowerWindowReport, ExitCode> {
    let mut extracted = Vec::new();
    for path in inputs {
        match bh_engine::extract_checkin_records(path, budget) {
            Ok(out) => extracted.push(out),
            Err(e) => {
                let (exit, obj) = error_object(&e);
                eprintln!("{}", serde_json::to_string(&obj).unwrap());
                return Err(ExitCode::from(exit));
            }
        }
    }
    for (idx, out) in extracted.iter().enumerate() {
        match out.stats.report_version {
            Some(v) if (11..=36).contains(&v) => {}
            other => {
                let e = bh_engine::CompareError::UnsupportedVersion {
                    detail: format!(
                        "snapshot {idx} ({}): report version {other:?} outside registered 11..36 (power-window/v1)",
                        inputs[idx].display()
                    ),
                };
                let (exit, obj) = compare_error_object(&e);
                eprintln!("{}", serde_json::to_string(&obj).unwrap());
                return Err(ExitCode::from(exit));
            }
        }
    }
    let bt_total = |out: &bh_engine::ExtractOutcome| -> Option<i64> {
        out.raw
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.bt")
            .and_then(|r| r.values.get("total_realtime_msec"))
            .and_then(|v| match v {
                bh_record::RecordValue::Int(i) => Some(*i),
                bh_record::RecordValue::Float(f) => Some(*f as i64),
                _ => None,
            })
    };
    let mut order: Vec<usize> = (0..extracted.len()).collect();
    order.sort_by(|&a, &b| {
        let da = extracted[a].dumpstate_utc_us.unwrap_or(0);
        let db = extracted[b].dumpstate_utc_us.unwrap_or(0);
        da.cmp(&db)
            .then_with(|| bt_total(&extracted[b]).cmp(&bt_total(&extracted[a])))
            .then_with(|| a.cmp(&b))
    });
    let sorted: Vec<&bh_engine::ExtractOutcome> = order.iter().map(|&i| &extracted[i]).collect();

    let device_ok = |d: &Option<String>| {
        d.as_deref()
            .is_some_and(|s| !s.is_empty() && s != "not available")
    };
    let start_clock = |out: &bh_engine::ExtractOutcome| -> Option<f64> {
        out.raw
            .records
            .iter()
            .find(|r| r.order_key.metric_name == "checkin.bt")
            .and_then(|r| r.values.get("start_clock_time_msec"))
            .and_then(|v| match v {
                bh_record::RecordValue::Int(i) => Some(*i as f64),
                bh_record::RecordValue::Float(f) => Some(*f),
                _ => None,
            })
    };
    let first = sorted[0];
    let first_start = start_clock(first);
    let anchor_ok = first_start.is_some() && sorted.iter().all(|o| start_clock(o) == first_start);
    if !anchor_ok {
        return Err(output_error_exit(&bh_output::OutputError::InputCorrupt(
            "power-window requires same start anchor (bt.start_clock_time_msec exact equal, registry:3624); got mismatched or missing anchor"
                .to_string(),
        )));
    }
    let all_dev = sorted.iter().all(|o| device_ok(&o.device_id));
    let no_dev = sorted.iter().all(|o| !device_ok(&o.device_id));
    let fp_ok = |o: &bh_engine::ExtractOutcome| {
        o.build_fingerprint
            .as_deref()
            .is_some_and(|s| !s.is_empty())
    };
    let same_source_content = sorted.iter().all(|o| o.source_id == first.source_id);
    let identity_mode = if all_dev {
        if sorted.iter().all(|o| o.device_id == first.device_id) {
            "device_id"
        } else {
            return Err(output_error_exit(&bh_output::OutputError::InputCorrupt(
                "power-window requires same device (DeviceID exact equal, registry:3624); got mismatched DeviceID"
                    .to_string(),
            )));
        }
    } else if same_source_content {
        "same_source_content"
    } else if no_dev {
        if fp_ok(first)
            && sorted
                .iter()
                .all(|o| fp_ok(o) && o.build_fingerprint == first.build_fingerprint)
        {
            "fingerprint_fallback"
        } else {
            return Err(output_error_exit(&bh_output::OutputError::InputCorrupt(
                "power-window identity fallback requires non-empty Build fingerprint exact equal on all snapshots (DeviceID absent on all); got missing or mismatched fingerprint"
                    .to_string(),
            )));
        }
    } else {
        return Err(output_error_exit(&bh_output::OutputError::InputCorrupt(
            "power-window requires consistent identity evidence (DeviceID present on all or absent on all); got mixed DeviceID presence"
                .to_string(),
        )));
    };

    let win_inputs: Vec<bh_output::PowerWindowInput<'_>> = sorted
        .iter()
        .map(|o| bh_output::PowerWindowInput {
            raw: &o.raw.records,
            source_id: &o.source_id,
            dumpstate_utc_us: o.dumpstate_utc_us,
            report_version: o.stats.report_version,
            device_id: o.device_id.as_deref(),
            build_fingerprint: o.build_fingerprint.as_deref(),
        })
        .collect();
    Ok(bh_output::build_power_window(
        &win_inputs,
        top,
        identity_mode,
    ))
}

fn cmd_power_window(args: &[String]) -> Result<ExitCode, String> {
    let budget_args = extract_budget_args(args)?;
    let args = budget_args.args.as_slice();
    let mut inputs: Vec<PathBuf> = Vec::new();
    let mut top: Option<u32> = None;
    let mut format: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" | "--top" | "--format" => {
                let flag = args[i].as_str();
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("{flag} 缺少值\n{}", usage()))?;
                match flag {
                    "--input" => inputs.push(PathBuf::from(v)),
                    "--top" => {
                        let n: u32 = v.parse().map_err(|_| {
                            format!(
                                "--top 需要 1..={} 的整数\n{}",
                                bh_output::POWER_WINDOW_TOP_MAX,
                                usage()
                            )
                        })?;
                        if !(1..=bh_output::POWER_WINDOW_TOP_MAX).contains(&n) {
                            return Err(format!(
                                "--top 需要 1..={} 的整数\n{}",
                                bh_output::POWER_WINDOW_TOP_MAX,
                                usage()
                            ));
                        }
                        top = Some(n);
                    }
                    _ => format = Some(v.to_string()),
                }
            }
            other => return Err(format!("未知选项 {other:?}\n{}", usage())),
        }
        i += 1;
    }
    if inputs.len() < 2 {
        return Err(format!("power-window 需要至少 2 个 --input\n{}", usage()));
    }
    // P50：json|html 双格式（html 不绕过门：版本/锚点/身份门先于渲染，既有顺序不变）。
    if !matches!(format.as_deref(), None | Some("json") | Some("html")) {
        return Ok(output_error_exit(
            &bh_output::OutputError::UnsupportedFormat(format!(
                "不支持的 --format {:?}（支持 json|html）",
                format
            )),
        ));
    }
    let top = top.unwrap_or(bh_output::POWER_WINDOW_TOP_DEFAULT);
    let report = match prepare_power_window_report_checked(&inputs, top, &budget_args.budget) {
        Ok(r) => r,
        Err(code) => return Ok(code),
    };
    // P50：html→stdout 仅 HTML＋stderr 空＋exit 0；json 行为零改动。
    if format.as_deref() == Some("html") {
        print!("{}", bh_output::render_power_window_html(&report));
        return Ok(ExitCode::from(0));
    }
    Ok(print_m19(&report))
}

/// M1-8 视口查询（PLAN-P22）：成功 stdout 仅 timeline-frame/v1 JSON、stderr 空；
/// 所有错误出口均写既有 ErrorObject 到 stderr，stdout 恒空。
fn cmd_query(args: &[String]) -> Result<ExitCode, String> {
    let (case, request, strategy, rebuild) = match parse_query_opts(args) {
        Ok(v) => v,
        Err(e) => return Ok(query_error_exit(&e)),
    };
    let request_json = match std::fs::read_to_string(&request) {
        Ok(s) => s,
        Err(e) => {
            return Ok(query_error_exit(&bh_query::QueryError::InputIo(format!(
                "cannot read --request {}: {e}",
                request.display()
            ))));
        }
    };
    match bh_query::run_query(&case, &request_json, strategy, rebuild) {
        Ok(frame) => {
            print!("{frame}");
            Ok(ExitCode::from(0))
        }
        Err(e) => Ok(query_error_exit(&e)),
    }
}

fn query_usage_error(message: impl std::fmt::Display) -> bh_query::QueryError {
    bh_query::QueryError::Usage(format!("{message}\n{}", usage()))
}

fn query_next_value(
    args: &[String],
    i: &mut usize,
    flag: &str,
) -> Result<String, bh_query::QueryError> {
    *i += 1;
    args.get(*i)
        .cloned()
        .ok_or_else(|| query_usage_error(format!("{flag} 缺少值")))
}

fn parse_query_opts(
    args: &[String],
) -> Result<(PathBuf, PathBuf, bh_query::QueryStrategy, bool), bh_query::QueryError> {
    let mut case: Option<PathBuf> = None;
    let mut request: Option<PathBuf> = None;
    let mut strategy: Option<bh_query::QueryStrategy> = None;
    let mut rebuild = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--case" => {
                if case.is_some() {
                    return Err(query_usage_error("重复的 --case"));
                }
                case = Some(PathBuf::from(query_next_value(args, &mut i, "--case")?));
            }
            "--request" => {
                if request.is_some() {
                    return Err(query_usage_error("重复的 --request"));
                }
                request = Some(PathBuf::from(query_next_value(args, &mut i, "--request")?));
            }
            "--strategy" => {
                if strategy.is_some() {
                    return Err(query_usage_error("重复的 --strategy"));
                }
                let raw = query_next_value(args, &mut i, "--strategy")?;
                strategy = Some(
                    bh_query::QueryStrategy::parse(&raw)
                        .ok_or_else(|| query_usage_error(format!("未知的 --strategy {raw:?}")))?,
                );
            }
            "--rebuild-tiles" => {
                if rebuild {
                    return Err(query_usage_error("重复的 --rebuild-tiles"));
                }
                rebuild = true;
            }
            other => return Err(query_usage_error(format!("未知选项 {other:?}"))),
        }
        i += 1;
    }
    let case = case.ok_or_else(|| query_usage_error("query 需要 --case"))?;
    let request = request.ok_or_else(|| query_usage_error("query 需要 --request"))?;
    let strategy = strategy.ok_or_else(|| query_usage_error("query 需要 --strategy"))?;
    if rebuild && strategy != bh_query::QueryStrategy::Indexed {
        return Err(query_usage_error(
            "--rebuild-tiles 只可与 --strategy indexed 组合",
        ));
    }
    Ok((case, request, strategy, rebuild))
}

/// QueryError -> (退出码, 既有 ErrorObject)。usage 64、输入/资源 2、内部 5。
fn query_error_exit(e: &bh_query::QueryError) -> ExitCode {
    let obj = bh_engine::ErrorObject {
        code: e.code().to_string(),
        severity: "error".to_string(),
        message: e.message().to_string(),
        source: "bh-query".to_string(),
        locator: None,
        details: None,
    };
    eprintln!("{}", serde_json::to_string(&obj).unwrap());
    ExitCode::from(e.exit_code())
}

fn cmd_summary(args: &[String]) -> Result<ExitCode, String> {
    let opts = parse_opts(args)?;
    let case = opts
        .case
        .ok_or_else(|| format!("summary 需要 --case\n{}", usage()))?;
    if opts.max_entries.is_some() {
        return Err(format!("summary 不支持 --max-entries\n{}", usage()));
    }
    if opts.max_uncompressed_mb.is_some() {
        return Err(format!("summary 不支持 --max-uncompressed-mb\n{}", usage()));
    }
    if opts.format != "json" {
        return Err(format!("不支持的 --format {:?}（M0 仅 json）", opts.format));
    }
    match bh_store::CaseReader::open(&case) {
        Ok(reader) => {
            let records: Vec<_> = reader.scan_range(None, None).unwrap().to_vec();
            let envelope_id = manifest_envelope_id(&case);
            let envelope = bh_record::Envelope::new(envelope_id, records);
            if let Err(e) = envelope.validate() {
                eprintln!("{}", internal_error_object(e));
                return Ok(ExitCode::from(5));
            }
            match envelope.to_json() {
                Ok(json) => {
                    // P27／M2：summary 加顶层观测窗口（from/to/axis；加性兼容——
                    // records/v1 顶层 schema 开放，Envelope 结构与 extract-records 出口不变）。
                    let mut value: serde_json::Value = match serde_json::from_str(&json) {
                        Ok(v) => v,
                        Err(e) => {
                            eprintln!("{}", internal_error_object(e.to_string()));
                            return Ok(ExitCode::from(5));
                        }
                    };
                    let window = bh_output::analysis_window(&envelope.records);
                    let record_time_bounds = bh_output::summary_window(&envelope.records);
                    match serde_json::to_value(&window) {
                        Ok(w) => {
                            value["window"] = w.clone();
                            value["record_time_bounds"] =
                                serde_json::to_value(&record_time_bounds).unwrap();
                            value["window_kind"] = serde_json::Value::String(
                                bh_output::analysis_window_kind(&envelope.records).to_string(),
                            );
                        }
                        Err(e) => {
                            eprintln!("{}", internal_error_object(e.to_string()));
                            return Ok(ExitCode::from(5));
                        }
                    }
                    match serde_json::to_value(bh_output::discharge_window(&envelope.records)) {
                        Ok(window) => value["discharge_window"] = window,
                        Err(e) => {
                            eprintln!("{}", internal_error_object(e.to_string()));
                            return Ok(ExitCode::from(5));
                        }
                    }
                    match serde_json::to_string(&value) {
                        Ok(out) => println!("{out}"),
                        Err(e) => {
                            eprintln!("{}", internal_error_object(e.to_string()));
                            return Ok(ExitCode::from(5));
                        }
                    }
                }
                Err(e) => {
                    eprintln!("{}", internal_error_object(e.to_string()));
                    return Ok(ExitCode::from(5));
                }
            }
            // --fail-on-partial 用封存 capabilities 的整体 parse（与 analyze 一致），
            // 不再仅从记录重算；普通 summary 输出形状不变
            if opts.fail_on_partial
                && reader.capabilities().parse == bh_store::CapabilityStatus::Partial
            {
                return Ok(ExitCode::from(4));
            }
            Ok(ExitCode::from(0))
        }
        Err(e) => {
            let obj = bh_engine::ErrorObject {
                code: "INPUT_CORRUPT".to_string(),
                severity: "error".to_string(),
                message: e.to_string(),
                source: "bh-store".to_string(),
                locator: Some(case.display().to_string()),
                details: None,
            };
            eprintln!("{}", serde_json::to_string(&obj).unwrap());
            Ok(ExitCode::from(2))
        }
    }
}

/// `extract-records`：stdout = envelope JSON；stderr = notice/统计 JSON 摘要。
/// P71：jb/jbc 配对联接走独立 `job-pairs` 面（cmd_job_pairs），不并入本车道。
fn cmd_extract_records(args: &[String]) -> Result<ExitCode, String> {
    let mut input: Option<PathBuf> = None;
    let mut projection: Option<String> = None;
    let mut max_entries: Option<u32> = None;
    let mut max_uncompressed_mb: Option<u64> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--max-entries" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("--max-entries 缺少值\n{}", usage()))?;
                max_entries = Some(parse_max_entries(v)?);
            }
            "--max-uncompressed-mb" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("--max-uncompressed-mb 缺少值\n{}", usage()))?;
                max_uncompressed_mb = Some(parse_max_uncompressed_mb(v)?);
            }
            "--input" => {
                i += 1;
                let v = args.get(i).ok_or_else(|| "--input 缺少值".to_string())?;
                if input.replace(PathBuf::from(v)).is_some() {
                    return Err(format!("extract-records 只接受一个输入\n{}", usage()));
                }
            }
            "--projection" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| "--projection requires a value.".to_string())?;
                projection = Some(v.clone());
            }
            other if !other.starts_with('-') => {
                if input.replace(PathBuf::from(other)).is_some() {
                    return Err(format!("extract-records 只接受一个输入\n{}", usage()));
                }
            }
            other => return Err(format!("未知选项 {other:?}")),
        }
        i += 1;
    }
    match projection.as_deref() {
        None | Some("records/v1") => {}
        Some(p) => return Err(format!("不支持的 --projection {p:?}（仅 records/v1）")),
    }
    let input = input.ok_or_else(|| format!("extract-records 需要输入文件\n{}", usage()))?;

    let budget = budget_with_limits(max_entries, max_uncompressed_mb);
    match bh_engine::extract_records(&input, &budget) {
        Ok(outcome) => {
            // stderr：结构化摘要（notice counts + 有界 samples + omitted + 统计）
            let per_type: serde_json::Map<String, serde_json::Value> = outcome
                .stats
                .per_type
                .iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        serde_json::json!({
                            "lines": v.lines,
                            "records": v.records,
                            "skipped": v.skipped,
                        }),
                    )
                })
                .collect();
            let samples: Vec<serde_json::Value> = outcome
                .notices
                .samples
                .iter()
                .map(|n| n.privacy_projection())
                .collect();
            let summary = serde_json::json!({
                "parse": format!("{:?}", outcome.parse),
                "report_version": outcome.stats.report_version,
                "stats": {
                    "lines_total": outcome.stats.lines_total,
                    "records": outcome.stats.records,
                    "skipped": outcome.stats.skipped,
                    "duplicates": outcome.stats.duplicates,
                    "per_type": per_type,
                },
                "notices": {
                    "counts": outcome.notices.counts,
                    "omitted": outcome.notices.omitted,
                    "samples": samples,
                },
            });
            eprintln!("{}", serde_json::to_string_pretty(&summary).unwrap());
            match outcome.envelope.to_json() {
                Ok(json) => {
                    println!("{json}");
                    Ok(ExitCode::from(0))
                }
                Err(e) => {
                    eprintln!("{}", internal_error_object(e.to_string()));
                    Ok(ExitCode::from(5))
                }
            }
        }
        Err(e) => {
            let (exit, obj) = error_object(&e);
            eprintln!("{}", serde_json::to_string(&obj).unwrap());
            Ok(ExitCode::from(exit))
        }
    }
}

fn internal_error_object(message: impl std::fmt::Display) -> String {
    let obj = bh_engine::ErrorObject {
        code: "INTERNAL".to_string(),
        severity: "error".to_string(),
        message: message.to_string(),
        source: "bhistorian".to_string(),
        locator: None,
        details: None,
    };
    serde_json::to_string(&obj).unwrap()
}

/// `job-pairs`：P71 jb/jbc ScrubPII 等价键全外联接独立面（job-pairs/v1）。
///
/// 复用 extract_records 的输入/source_id/entity_mapping/outcome.raw，调用
/// bh-checkin project_job_pairs；stdout 仅 records/v1 信封（记录仅
/// app.job_pair，envelope_id 沿用原信封），stderr 结构化摘要（face/
/// report_version/records/paired/scheduled_only/completion_only/invalid_only/
/// merged_groups/dropped_completion_groups/per_metric）。版本门 35..=36 外
/// →UNSUPPORTED_VERSION exit 3（stdout 空）；输入错误 exit 2；usage exit 64；
/// 序列化 exit 5。零新错误码；不入默认 extract-records/analyze/golden。
/// P74：read-time job-pairs 共享 loader（单一入口；P71 配对复用，禁复制算法）。
/// 调用 extract_records → 版本门 35..=36 → project_job_pairs，返回原投影＋
/// source_id／report_version／envelope_id。源错误／版本门复用 error_object 映射。
struct JobPairsLoaded {
    proj: bh_checkin::JobPairProjection,
    source_id: String,
    report_version: Option<i64>,
    envelope_id: String,
    /// P76：样本级 K_obs（raw `checkin.jbc` 键扫描；无键 None）。组级只称 I_g。
    k_obs: Option<u64>,
}

/// P76：样本级 K_obs —— raw `checkin.jbc` 全部记录的 `stop_reason_count_<i>`
/// 键最大 i＋1（**含随后被丢弃/无效 raw 组**，V13 靠此区分
/// `index_set_partial` 与 `no_table_for_k`）；无键 → None。
fn jbc_k_obs(raw: &bh_checkin::CheckinParseOutput) -> Option<u64> {
    let mut max: Option<u64> = None;
    for rec in &raw.records {
        if rec.order_key.metric_name != "checkin.jbc" {
            continue;
        }
        for key in rec.values.keys() {
            let Some(suffix) = key.strip_prefix("stop_reason_count_") else {
                continue;
            };
            let Ok(index) = suffix.parse::<u64>() else {
                continue;
            };
            max = Some(max.map_or(index, |m| m.max(index)));
        }
    }
    max.map(|m| m + 1)
}

fn load_job_pairs_with_budget(
    input: &Path,
    budget: &bh_engine::SourceBudget,
) -> Result<JobPairsLoaded, bh_engine::EngineError> {
    if let Some(loaded) = load_job_pairs_json(input, budget)? {
        return Ok(loaded);
    }
    let out = bh_engine::extract_checkin_records_with_package_metadata(input, budget)?;
    load_job_pairs_from_extract(input, &out)
}

fn load_job_pairs_json(
    input: &Path,
    budget: &bh_engine::SourceBudget,
) -> Result<Option<JobPairsLoaded>, bh_engine::EngineError> {
    use std::io::Read as _;
    let io = |e| {
        bh_engine::EngineError::Source(bh_engine::SourceError::Io {
            detail: format!("{}: {e}", input.display()),
        })
    };
    let mut file = std::fs::File::open(input).map_err(|e| bh_engine::SourceError::Io {
        detail: format!("{}: {e}", input.display()),
    })?;
    let mut prefix = [0u8; 256];
    let n = file.read(&mut prefix).map_err(io)?;
    if prefix[..n].iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
        return Ok(None);
    }
    if file.metadata().map_err(io)?.len() > budget.max_total_bytes {
        return Err(bh_engine::SourceError::InputLimit {
            detail: format!("JSON input exceeds budget {}", budget.max_total_bytes),
        }
        .into());
    }
    let mut bytes = prefix[..n].to_vec();
    file.take(budget.max_total_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(io)?;
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|e| bh_engine::SourceError::InputCorrupt {
            detail: format!("job-pairs JSON {}: {e}", input.display()),
        })?;
    let Some(meta) = value.get("read_time") else {
        return Err(bh_engine::SourceError::InputCorrupt {
            detail: "job-pairs JSON lacks read_time metadata; regenerate it with the current job-pairs command".into(),
        }
        .into());
    };
    if meta.get("face").and_then(|v| v.as_str()) != Some("job-pairs/v1") {
        return Err(bh_engine::SourceError::InputCorrupt {
            detail: "job-pairs JSON read_time.face must be job-pairs/v1".into(),
        }
        .into());
    }
    let source_id = meta
        .get("source_id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| bh_engine::SourceError::InputCorrupt {
            detail: "job-pairs JSON read_time.source_id is missing".into(),
        })?
        .to_string();
    let envelope = bh_record::Envelope::from_json(&value.to_string()).map_err(|e| {
        bh_engine::SourceError::InputCorrupt {
            detail: format!("job-pairs JSON envelope: {e}"),
        }
    })?;
    if envelope
        .records
        .iter()
        .any(|r| r.order_key.source_id.to_hex() != source_id)
    {
        return Err(bh_engine::SourceError::InputCorrupt {
            detail: format!(
                "job-pairs JSON record source_id does not match read_time.source_id {source_id}"
            ),
        }
        .into());
    }
    let summary: bh_output::JobPairsSummary = serde_json::from_value(
        meta.get("summary")
            .cloned()
            .unwrap_or(serde_json::Value::Null),
    )
    .map_err(|e| bh_engine::SourceError::InputCorrupt {
        detail: format!("job-pairs JSON summary: {e}"),
    })?;
    let job_paths = serde_json::from_value(
        meta.get("job_paths")
            .cloned()
            .unwrap_or(serde_json::Value::Null),
    )
    .map_err(|e| bh_engine::SourceError::InputCorrupt {
        detail: format!("job-pairs JSON job_paths: {e}"),
    })?;
    let report_version = meta.get("report_version").and_then(|v| v.as_i64());
    let k_obs = envelope
        .records
        .iter()
        .flat_map(|r| r.values.keys())
        .filter_map(|key| key.strip_prefix("stop_reason_count_")?.parse::<u64>().ok())
        .max()
        .map(|v| v + 1);
    let mut per_metric = std::collections::BTreeMap::new();
    per_metric.insert("app.job_pair".to_string(), envelope.records.len());
    let to_usize = |value: u64| {
        usize::try_from(value).map_err(|_| bh_engine::SourceError::InputCorrupt {
            detail: "job-pairs JSON summary count exceeds usize".into(),
        })
    };
    let envelope_id = envelope.envelope_id.clone();
    Ok(Some(JobPairsLoaded {
        proj: bh_checkin::JobPairProjection {
            records: envelope.records,
            paired: to_usize(summary.paired)?,
            scheduled_only: to_usize(summary.scheduled_only)?,
            completion_only: to_usize(summary.completion_only)?,
            invalid_only: to_usize(summary.invalid_only)?,
            merged_groups: to_usize(summary.merged_groups)?,
            dropped_completion_groups: to_usize(summary.dropped_completion_groups)?,
            per_metric,
            job_paths,
        },
        source_id,
        report_version,
        envelope_id,
        k_obs,
    }))
}

/// 从已提取的 `out` 构建 `JobPairsLoaded`（供 v2 单次 extract 编排复用；非 v2 `load_job_pairs` 委托）。
fn load_job_pairs_from_extract(
    input: &Path,
    out: &bh_engine::ExtractOutcome,
) -> Result<JobPairsLoaded, bh_engine::EngineError> {
    // 版本门：35..=36 外（含缺失）→UNSUPPORTED_VERSION exit 3，stdout 空。
    match out.stats.report_version {
        Some(v) if (35..=36).contains(&v) => {}
        other => {
            return Err(bh_engine::SourceError::UnsupportedVersion {
                detail: format!(
                    "{}: report version {other:?} outside registered 35..36 (job-pairs/v1)",
                    input.display()
                ),
            }
            .into());
        }
    }
    let entry_name = bh_source::source_display_name(input);
    let k_obs = jbc_k_obs(&out.raw);
    let labels = &out.entity_mapping.shared_labels;
    let proj = bh_checkin::project_job_pairs(
        &out.raw,
        &bh_checkin::ProjectionContext {
            source_id: &out.source,
            entry_name: &entry_name,
            build_fingerprint: out.build_fingerprint.as_deref(),
            session_sdk_version: None,
            shared_uid_labels: if labels.is_empty() {
                None
            } else {
                Some(labels)
            },
        },
    );
    Ok(JobPairsLoaded {
        proj,
        source_id: out.source.to_hex(),
        report_version: out.stats.report_version,
        envelope_id: out.envelope.envelope_id.clone(),
        k_obs,
    })
}

/// P74：prepare 错误（源/版本门走 error_object；身份/类型走 OutputError）。
enum JobPairsPrepareError {
    Engine(bh_engine::EngineError),
    Output(bh_output::OutputError),
}

/// P74：由 loader 摘要构造只读 view（export html／ai-context／job-pairs 共用；
/// 抽取后三面语义与错误出口不变）。
fn loaded_view(loaded: &JobPairsLoaded) -> Result<bh_output::JobPairsView, bh_output::OutputError> {
    let loader_summary = bh_output::JobPairsSummary {
        paired: loaded.proj.paired as u64,
        scheduled_only: loaded.proj.scheduled_only as u64,
        completion_only: loaded.proj.completion_only as u64,
        invalid_only: loaded.proj.invalid_only as u64,
        merged_groups: loaded.proj.merged_groups as u64,
        dropped_completion_groups: loaded.proj.dropped_completion_groups as u64,
    };
    bh_output::build_job_pairs_view(
        &loaded.proj.records,
        &loaded.proj.job_paths,
        &loaded.source_id,
        loaded.report_version,
        &loader_summary,
    )
}

/// 加载原始输入并构建只读 view（summary 与 loader 计数交叉校验）。
fn prepare_job_pairs_view(
    input: &Path,
    source_budget: &bh_engine::SourceBudget,
) -> Result<bh_output::JobPairsView, JobPairsPrepareError> {
    prepare_job_pairs_view_with_budget(input, source_budget)
}

fn prepare_job_pairs_view_with_budget(
    input: &Path,
    budget: &bh_engine::SourceBudget,
) -> Result<bh_output::JobPairsView, JobPairsPrepareError> {
    if input.is_file() {
        use std::io::Read as _;
        let io = |e| {
            JobPairsPrepareError::Engine(bh_engine::EngineError::Source(
                bh_engine::SourceError::Io {
                    detail: format!("{}: {e}", input.display()),
                },
            ))
        };
        if input.metadata().map_err(io)?.len() <= budget.max_total_bytes {
            let mut bytes = Vec::new();
            std::fs::File::open(input)
                .map_err(io)?
                .take(budget.max_total_bytes + 1)
                .read_to_end(&mut bytes)
                .map_err(io)?;
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                if value.get("face").and_then(|v| v.as_str()) == Some("job-pairs/v1")
                    && value.get("source_mode").and_then(|v| v.as_str()) == Some("case")
                {
                    let view = bh_output::job_pairs::parse_persisted_view(&value.to_string())
                        .map_err(JobPairsPrepareError::Output)?;
                    return Ok(view);
                }
            }
        }
    }
    let loaded = load_job_pairs_with_budget(input, budget).map_err(JobPairsPrepareError::Engine)?;
    loaded_view(&loaded).map_err(JobPairsPrepareError::Output)
}

/// P76：同一 loader/view 之上构建 jbc-diagnostics/v1（纯函数，复用 K_obs 与
/// `view.summary` 配对摘要）。
fn prepare_jbc_diagnostics_with_budget(
    input: &Path,
    budget: &bh_engine::SourceBudget,
) -> Result<bh_output::JbcDiagnostics, JobPairsPrepareError> {
    let loaded = load_job_pairs_with_budget(input, budget).map_err(JobPairsPrepareError::Engine)?;
    let view = loaded_view(&loaded).map_err(JobPairsPrepareError::Output)?;
    bh_output::build_jbc_diagnostics(
        &view.rows,
        &view.summary,
        loaded.k_obs,
        &view.source_id,
        view.report_version,
    )
    .map_err(JobPairsPrepareError::Output)
}

/// P85：ctf／gcf 共享 read-time loader 选择。
#[derive(Clone, Copy)]
enum CpuFrequencyKind {
    Ctf,
    Gcf,
}

/// P85：loader 结果（两 view 形状独立）。
enum CpuFrequencyLoaded {
    Ctf(bh_output::CtfCpuFrequencyView),
    Gcf(bh_output::GcfCpuFrequencyView),
}

/// P85／P86：共享 read-time loader（显式输入 → 既有 `extract_records` records/v1；
/// 复用 35..=36 版本门与错误映射；不做配对/投影/kHz 联接）。
fn prepare_records_view<T, F>(
    input: &Path,
    lane: &str,
    budget: &bh_engine::SourceBudget,
    build: F,
) -> Result<T, JobPairsPrepareError>
where
    F: FnOnce(&[bh_record::StandardRecord], &str, Option<i64>) -> Result<T, bh_output::OutputError>,
{
    let out = bh_engine::extract_checkin_records_with_package_metadata(input, budget)
        .map_err(JobPairsPrepareError::Engine)?;
    match out.stats.report_version {
        Some(v) if (35..=36).contains(&v) => {}
        other => {
            return Err(JobPairsPrepareError::Engine(
                bh_engine::SourceError::UnsupportedVersion {
                    detail: format!(
                        "{}: report version {other:?} outside registered 35..36 ({lane})",
                        input.display()
                    ),
                }
                .into(),
            ));
        }
    }
    let source_id = out.source.to_hex();
    let report_version = out.stats.report_version;
    build(&out.envelope.records, &source_id, report_version).map_err(JobPairsPrepareError::Output)
}

fn prepare_cpu_frequency_view(
    input: &Path,
    kind: CpuFrequencyKind,
    source_budget: &bh_engine::SourceBudget,
) -> Result<CpuFrequencyLoaded, JobPairsPrepareError> {
    prepare_records_view(
        input,
        "cpu-frequency read-time",
        source_budget,
        |records, source_id, rv| match kind {
            CpuFrequencyKind::Ctf => {
                bh_output::build_ctf_view(records, source_id, rv).map(CpuFrequencyLoaded::Ctf)
            }
            CpuFrequencyKind::Gcf => {
                bh_output::build_gcf_view(records, source_id, rv).map(CpuFrequencyLoaded::Gcf)
            }
        },
    )
}

/// P86：awl 只读 view（共享 loader；不调用 project_job_pairs，不重算 raw/projection）。
fn prepare_aggregated_wakelock_view(
    input: &Path,
    source_budget: &bh_engine::SourceBudget,
) -> Result<bh_output::AggregatedWakelockView, JobPairsPrepareError> {
    prepare_records_view(
        input,
        "awl read-time",
        source_budget,
        |records, source_id, rv| bh_output::build_awl_view(records, source_id, rv),
    )
}

/// P87：fgs 只读 view（共享 loader；不调用 project_job_pairs，不重算 raw/projection）。
fn prepare_fgs_view(
    input: &Path,
    source_budget: &bh_engine::SourceBudget,
) -> Result<bh_output::FgsWmctView, JobPairsPrepareError> {
    prepare_records_view(
        input,
        "fgs read-time",
        source_budget,
        |records, source_id, rv| bh_output::build_fgs_view(records, source_id, rv),
    )
}

/// P87：wmct 只读 view（共享 loader；不调用 project_job_pairs，不重算 raw/projection）。
fn prepare_wmct_view(
    input: &Path,
    source_budget: &bh_engine::SourceBudget,
) -> Result<bh_output::FgsWmctView, JobPairsPrepareError> {
    prepare_records_view(
        input,
        "wmct read-time",
        source_budget,
        |records, source_id, rv| bh_output::build_wmct_view(records, source_id, rv),
    )
}

/// read-time 新数据面同源门：source_id 与 history 同口径（CHECKIN 切片内容哈希派生），
/// 供 report.rs 身份谓词校验（case checkin.meta source_id 须恰为 1 且相等）。
fn readtime_face_source_id(
    input: &Path,
    budget: &bh_engine::SourceBudget,
) -> Result<String, JobPairsPrepareError> {
    let entry = bh_source::read_history_entry_bytes(input, budget)
        .map_err(|e| JobPairsPrepareError::Engine(bh_engine::EngineError::Source(e)))?;
    Ok(bh_provenance::source::source_id_from_content(&entry.sha256).to_hex())
}

/// suspend_chain 只读 view（read-time；主 bugreport 原始文本，threadtime 解析器独立于 dmesg 面）。
fn prepare_suspend_chain_view(
    input: &Path,
    budget: &bh_engine::SourceBudget,
) -> Result<bh_timelines::suspend_chain::SuspendChainView, JobPairsPrepareError> {
    let source_id = readtime_face_source_id(input, budget)?;
    let main = bh_source::read_main_entry_bytes(input, budget)
        .map_err(|e| JobPairsPrepareError::Engine(bh_engine::EngineError::Source(e)))?;
    let text = String::from_utf8_lossy(&main.bytes);
    Ok(bh_timelines::suspend_chain::build_view(&text, &source_id))
}

/// 复用 bh-history-events 从 CHECKIN 切片派生 phone_scanning 区间与观测窗口跨度。
/// 解析/版本门失败时降级为空区间（connectivity 其它事实照常展示）。
fn derive_scanning_intervals(
    checkin_text: &str,
    source_id: &str,
) -> (Vec<bh_timelines::connectivity_facts::ScanningInterval>, Option<i64>) {
    let lines = match bh_history_events::build_history_events(checkin_text, source_id) {
        Ok(l) => l,
        Err(_) => return (Vec::new(), None),
    };
    let mut intervals = Vec::new();
    let mut start: Option<i64> = None;
    let mut first_ms: Option<i64> = None;
    let mut last_ms: Option<i64> = None;
    for line in &lines {
        let bh_history_events::HistoryEventsLine::Event(e) = line else {
            continue;
        };
        let Some(t) = e.time_ms else { continue };
        first_ms.get_or_insert(t);
        last_ms = Some(t);
        for tok in &e.tokens {
            if tok.key != "Psc" {
                continue;
            }
            match tok.tr.as_str() {
                "+" => {
                    start.get_or_insert(t);
                }
                "-" => {
                    if let Some(s) = start.take() {
                        intervals.push(bh_timelines::connectivity_facts::ScanningInterval {
                            start_ms: s,
                            end_ms: t.max(s),
                        });
                    }
                }
                _ => {}
            }
        }
    }
    if let (Some(s), Some(end)) = (start, last_ms) {
        intervals.push(bh_timelines::connectivity_facts::ScanningInterval {
            start_ms: s,
            end_ms: end.max(s),
        });
    }
    let span = match (first_ms, last_ms) {
        (Some(a), Some(b)) if b > a => Some(b - a),
        _ => None,
    };
    (intervals, span)
}

/// connectivity_facts 只读 view（read-time；SIM/注册/BT/NETSTATS/USAGESTATS/PROCSTATS＋scanning）。
fn prepare_connectivity_view(
    input: &Path,
    budget: &bh_engine::SourceBudget,
) -> Result<bh_timelines::connectivity_facts::ConnectivityFactsView, JobPairsPrepareError> {
    let entry = bh_source::read_history_entry_bytes(input, budget)
        .map_err(|e| JobPairsPrepareError::Engine(bh_engine::EngineError::Source(e)))?;
    let source_id = bh_provenance::source::source_id_from_content(&entry.sha256).to_hex();
    let checkin_text = String::from_utf8_lossy(&entry.bytes);
    let (scanning, span) = derive_scanning_intervals(&checkin_text, &source_id);
    let main = bh_source::read_main_entry_bytes(input, budget)
        .map_err(|e| JobPairsPrepareError::Engine(bh_engine::EngineError::Source(e)))?;
    let text = String::from_utf8_lossy(&main.bytes);
    Ok(bh_timelines::connectivity_facts::build_view(
        &text,
        &source_id,
        scanning,
        span,
    ))
}

fn job_pairs_prepare_error_exit(e: &JobPairsPrepareError) -> ExitCode {
    match e {
        JobPairsPrepareError::Engine(e) => {
            let (exit, obj) = error_object(e);
            eprintln!("{}", serde_json::to_string(&obj).unwrap());
            ExitCode::from(exit)
        }
        JobPairsPrepareError::Output(e) => output_error_exit(e),
    }
}

fn cmd_job_pairs(args: &[String]) -> Result<ExitCode, String> {
    let budget_args = extract_budget_args(args)?;
    let args = budget_args.args.as_slice();
    let mut input: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("--input 缺少值\n{}", usage()))?;
                if input.replace(PathBuf::from(v)).is_some() {
                    return Err(format!("job-pairs 只接受一个输入\n{}", usage()));
                }
            }
            other if !other.starts_with('-') => {
                if input.replace(PathBuf::from(other)).is_some() {
                    return Err(format!("job-pairs 只接受一个输入\n{}", usage()));
                }
            }
            other => return Err(format!("未知选项 {other:?}\n{}", usage())),
        }
        i += 1;
    }
    let input = input.ok_or_else(|| format!("job-pairs 需要 --input\n{}", usage()))?;
    let loaded = match load_job_pairs_with_budget(&input, &budget_args.budget) {
        Ok(v) => v,
        Err(e) => {
            let (exit, obj) = error_object(&e);
            eprintln!("{}", serde_json::to_string(&obj).unwrap());
            return Ok(ExitCode::from(exit));
        }
    };
    let summary = serde_json::json!({
        "projection": "records/v1",
        "face": "job-pairs/v1",
        "report_version": loaded.report_version,
        "records": loaded.proj.records.len(),
        "paired": loaded.proj.paired,
        "scheduled_only": loaded.proj.scheduled_only,
        "completion_only": loaded.proj.completion_only,
        "invalid_only": loaded.proj.invalid_only,
        "merged_groups": loaded.proj.merged_groups,
        "dropped_completion_groups": loaded.proj.dropped_completion_groups,
        "per_metric": loaded.proj.per_metric,
    });
    eprintln!("{}", serde_json::to_string_pretty(&summary).unwrap());
    let envelope = bh_record::Envelope::new(loaded.envelope_id, loaded.proj.records);
    match envelope.to_json() {
        Ok(json) => {
            let mut value: serde_json::Value =
                serde_json::from_str(&json).map_err(|e| format!("job-pairs envelope JSON: {e}"))?;
            value["read_time"] = serde_json::json!({
                "face": "job-pairs/v1",
                "source_id": loaded.source_id,
                "report_version": loaded.report_version,
                "summary": {
                    "paired": loaded.proj.paired,
                    "scheduled_only": loaded.proj.scheduled_only,
                    "completion_only": loaded.proj.completion_only,
                    "invalid_only": loaded.proj.invalid_only,
                    "merged_groups": loaded.proj.merged_groups,
                    "dropped_completion_groups": loaded.proj.dropped_completion_groups,
                },
                "job_paths": loaded.proj.job_paths,
            });
            println!("{}", serde_json::to_string(&value).unwrap());
            Ok(ExitCode::from(0))
        }
        Err(e) => {
            eprintln!("{}", internal_error_object(e.to_string()));
            Ok(ExitCode::from(5))
        }
    }
}

/// `jbc-diagnostics`：P76 jbc 停止原因语义诊断独立面（jbc-diagnostics/v1）。
///
/// 复用 job-pairs 共享 loader（extract_records → 版本门 35..=36 →
/// project_job_pairs）与 `loaded_view`，再由纯函数 build_jbc_diagnostics 投影；
/// stdout 仅单文档紧凑 JSON＋单个 LF（`to_json_line`），stderr 成功为空。
/// 版本门外 UNSUPPORTED_VERSION exit 3（stdout 空）；输入/身份/类型 exit 2；
/// usage exit 64；序列化 exit 5；零新错误码。
fn cmd_jbc_diagnostics(args: &[String]) -> Result<ExitCode, String> {
    let budget_args = extract_budget_args(args)?;
    let args = budget_args.args.as_slice();
    let mut input: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("--input 缺少值\n{}", usage()))?;
                if input.replace(PathBuf::from(v)).is_some() {
                    return Err(format!("jbc-diagnostics 只接受一个输入\n{}", usage()));
                }
            }
            other if !other.starts_with('-') => {
                if input.replace(PathBuf::from(other)).is_some() {
                    return Err(format!("jbc-diagnostics 只接受一个输入\n{}", usage()));
                }
            }
            other => return Err(format!("未知选项 {other:?}\n{}", usage())),
        }
        i += 1;
    }
    let input = input.ok_or_else(|| format!("jbc-diagnostics 需要 --input\n{}", usage()))?;
    let diag = match prepare_jbc_diagnostics_with_budget(&input, &budget_args.budget) {
        Ok(v) => v,
        Err(e) => return Ok(job_pairs_prepare_error_exit(&e)),
    };
    match bh_output::to_json_line(&diag) {
        Ok(json) => {
            print!("{json}");
            Ok(ExitCode::from(0))
        }
        Err(e) => {
            eprintln!("{}", internal_error_object(e.to_string()));
            Ok(ExitCode::from(5))
        }
    }
}

/// `checkin-compare`：双报告比较闭包（M1-4，checkin-comparison/v1）出口。
///
/// stdout 只输出外层 JSON（contract/mode/results[{role,envelope}]/warnings/
/// delta 另含 timeline_source=later），envelope 为既有 records/v1 JSON（比较器
/// 经 envelope_to_typedkey.py 适配）；错误走既有错误对象（UNSUPPORTED_VERSION/
/// 输入错误）与稳定 `NORMALIZATION_ZERO_DURATION`（rc=2，不写输出）。
fn cmd_checkin_compare(args: &[String]) -> Result<ExitCode, String> {
    let mut first: Option<PathBuf> = None;
    let mut second: Option<PathBuf> = None;
    let mut max_entries: Option<u32> = None;
    let mut max_uncompressed_mb: Option<u64> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--first" | "--second" | "--max-entries" | "--max-uncompressed-mb" => {
                let flag = args[i].as_str();
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("{flag} 缺少值\n{}", usage()))?;
                match flag {
                    "--first" => first = Some(PathBuf::from(v)),
                    "--second" => second = Some(PathBuf::from(v)),
                    "--max-entries" => max_entries = Some(parse_max_entries(v)?),
                    _ => max_uncompressed_mb = Some(parse_max_uncompressed_mb(v)?),
                }
            }
            other => return Err(format!("未知选项 {other:?}\n{}", usage())),
        }
        i += 1;
    }
    let (first, second) = match (first, second) {
        (Some(a), Some(b)) => (a, b),
        _ => {
            return Err(format!(
                "checkin-compare 需要 --first 与 --second\n{}",
                usage()
            ));
        }
    };
    let budget = budget_with_limits(max_entries, max_uncompressed_mb);
    match bh_engine::compare_checkin(&first, &second, &budget) {
        Ok(report) => {
            let mut results = Vec::new();
            for item in &report.results {
                let envelope_json = item
                    .envelope
                    .to_json()
                    .map_err(|e| format!("envelope 序列化失败: {e}"))?;
                let envelope: serde_json::Value =
                    serde_json::from_str(&envelope_json).map_err(|e| format!("{e}"))?;
                results.push(serde_json::json!({
                    "role": item.role.as_str(),
                    "envelope": envelope,
                }));
            }
            let warnings: Vec<serde_json::Value> = report
                .warnings
                .iter()
                .map(|w| match w {
                    bh_engine::ComparisonWarning::CounterRegression {
                        path,
                        entity,
                        later,
                        earlier,
                    } => serde_json::json!({
                        "code": "COUNTER_REGRESSION",
                        "path": path,
                        "entity": entity,
                        "later": later,
                        "earlier": earlier,
                    }),
                    bh_engine::ComparisonWarning::NonNumericOrMissing {
                        path,
                        entity,
                        field,
                    } => {
                        serde_json::json!({
                            "code": "NON_NUMERIC_OR_MISSING",
                            "path": path,
                            "entity": entity,
                            "field": field,
                        })
                    }
                })
                .collect();
            let mut obj = serde_json::json!({
                "contract": report.contract,
                "mode": report.mode.as_str(),
                "results": results,
                "warnings": warnings,
            });
            if let Some(ts) = report.timeline_source {
                obj["timeline_source"] = serde_json::Value::String(ts.to_string());
            }
            // delta 专有：同起点锚点四写（checkin_delta.go:87-95，已应用到输出）。
            if let Some(a) = &report.anchors {
                obj["same_start_anchors"] = serde_json::json!({
                    "start_clock_msec": a.start_clock_msec,
                    "start_time_usec": a.start_time_usec,
                    "end_time_usec": a.end_time_usec,
                    "battery_capacity_mah": a.battery_capacity_mah,
                });
            }
            println!("{}", serde_json::to_string_pretty(&obj).unwrap());
            Ok(ExitCode::from(0))
        }
        Err(e) => {
            let (exit, obj) = compare_error_object(&e);
            eprintln!("{}", serde_json::to_string(&obj).unwrap());
            Ok(ExitCode::from(exit))
        }
    }
}

/// 比较闭包错误 -> (退出码, 统一错误对象)：UNSUPPORTED_VERSION→3（既有映射）、
/// NORMALIZATION_ZERO_DURATION→2（PLAN 口径）、其余按既有输入错误映射。
fn compare_error_object(e: &bh_engine::CompareError) -> (u8, bh_engine::ErrorObject) {
    use bh_engine::CompareError;
    match e {
        CompareError::Engine(inner) => error_object(inner),
        CompareError::UnsupportedVersion { detail } => {
            let eng: bh_engine::EngineError = bh_engine::SourceError::UnsupportedVersion {
                detail: detail.clone(),
            }
            .into();
            error_object(&eng)
        }
        CompareError::NormalizationZeroDuration => (
            2,
            bh_engine::ErrorObject {
                code: "NORMALIZATION_ZERO_DURATION".to_string(),
                severity: "error".to_string(),
                message: e.to_string(),
                source: "bh-delta".to_string(),
                locator: None,
                details: None,
            },
        ),
    }
}

/// `power-monitor`（M1-6）：power monitor 文本 → CSV。
///
/// 成功 stdout 仅输出 CSV（首行固定 `metric,type,start_time,end_time,value,opt`）；
/// 失败 stdout 为空、stderr 为既有结构化错误 JSON（复用 `error_object` 映射：
/// INPUT_CORRUPT/INPUT_IO→2、UNSUPPORTED_FORMAT→3）。缺/重复/未知参数 exit 64。
fn cmd_power_monitor(args: &[String]) -> Result<ExitCode, String> {
    let mut input: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("power-monitor --input 缺少值\n{}", usage()))?;
                if input.replace(PathBuf::from(v)).is_some() {
                    return Err(format!("power-monitor 只接受一个 --input\n{}", usage()));
                }
            }
            other => return Err(format!("未知选项 {other:?}\n{}", usage())),
        }
        i += 1;
    }
    let input = input.ok_or_else(|| format!("power-monitor 需要 --input\n{}", usage()))?;
    let budget = bh_engine::SourceBudget::default();
    match bh_engine::extract_power_monitor(&input, &budget) {
        Ok(outcome) => {
            // stdout 仅 CSV（csv 已含 header 首行与逐行 LF）。
            use std::io::Write as _;
            let stdout = std::io::stdout();
            let mut lock = stdout.lock();
            lock.write_all(outcome.csv.as_bytes())
                .map_err(|e| format!("写 stdout 失败: {e}"))?;
            lock.flush().map_err(|e| format!("刷 stdout 失败: {e}"))?;
            Ok(ExitCode::from(0))
        }
        Err(e) => {
            let (exit, obj) = error_object(&e);
            eprintln!("{}", serde_json::to_string(&obj).unwrap());
            Ok(ExitCode::from(exit))
        }
    }
}

/// `kernel-trace`（M1-5）：bugreport＋trace → canonical CSV（`kernel-trace/v1`）。
///
/// 成功 stdout 仅 CSV（首行固定 `metric,type,start_time,end_time,value,opt`，
/// `kernel_csv_order_key/v1` 升序）；失败 stdout 为空、stderr 为既有结构化错误
/// JSON（复用 `error_object` 映射：INPUT_CORRUPT/INPUT_IO→2、UNSUPPORTED_FORMAT→3）。
/// 未知设备在转换前失败：exit 3、stdout 空、message 含 `device <name> not supported
/// for kernel trace file parsing`。缺/重复/未知参数 exit 64。运行时不调用 Python。
fn cmd_kernel_trace(args: &[String]) -> Result<ExitCode, String> {
    let mut bugreport: Option<PathBuf> = None;
    let mut trace: Option<PathBuf> = None;
    let mut device: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let take_value = |flag: &str, i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| format!("kernel-trace {flag} 缺少值\n{}", usage()))
        };
        match args[i].as_str() {
            "--bugreport" => {
                let v = take_value("--bugreport", &mut i)?;
                if bugreport.replace(PathBuf::from(v)).is_some() {
                    return Err(format!("kernel-trace 只接受一个 --bugreport\n{}", usage()));
                }
            }
            "--trace" => {
                let v = take_value("--trace", &mut i)?;
                if trace.replace(PathBuf::from(v)).is_some() {
                    return Err(format!("kernel-trace 只接受一个 --trace\n{}", usage()));
                }
            }
            "--device" => {
                let v = take_value("--device", &mut i)?;
                if device.replace(v).is_some() {
                    return Err(format!("kernel-trace 只接受一个 --device\n{}", usage()));
                }
            }
            other => return Err(format!("未知选项 {other:?}\n{}", usage())),
        }
        i += 1;
    }
    let bugreport =
        bugreport.ok_or_else(|| format!("kernel-trace 需要 --bugreport\n{}", usage()))?;
    let trace = trace.ok_or_else(|| format!("kernel-trace 需要 --trace\n{}", usage()))?;
    let device = device.ok_or_else(|| format!("kernel-trace 需要 --device\n{}", usage()))?;
    let budget = bh_engine::SourceBudget::default();
    match bh_engine::extract_kernel_trace(&bugreport, &trace, &device, &budget) {
        Ok(outcome) => {
            // stdout 仅 CSV（已含 header 首行与逐行 LF）。
            use std::io::Write as _;
            let stdout = std::io::stdout();
            let mut lock = stdout.lock();
            lock.write_all(outcome.csv.as_bytes())
                .map_err(|e| format!("写 stdout 失败: {e}"))?;
            lock.flush().map_err(|e| format!("刷 stdout 失败: {e}"))?;
            Ok(ExitCode::from(0))
        }
        Err(e) => {
            let (exit, obj) = error_object(&e);
            eprintln!("{}", serde_json::to_string(&obj).unwrap());
            Ok(ExitCode::from(exit))
        }
    }
}

/// `wakeup-reason`（P21c／M1-7）：raw `checkin.wr` → `wakeupreason-csv/v1`。
///
/// 成功 stdout 仅 canonical CSV（首行固定 `position,name,title,time_msec,count`），
/// unknown warnings 以 JSON 数组写 stderr。任一解码 error → INPUT_CORRUPT exit 2、
/// stdout 空、stderr 既有结构化错误 JSON（复用 `error_object` 映射：INPUT_CORRUPT/
/// INPUT_IO→2）。缺/重复/未知参数 exit 64。不支持设备与冻结 presenter 一致：
/// 原样输出、warnings 空、rc=0（不套用 kernel 的未知设备 exit 3）。
fn cmd_wakeup_reason(args: &[String]) -> Result<ExitCode, String> {
    let budget_args = extract_budget_args(args)?;
    let args = budget_args.args.as_slice();
    let mut input: Option<PathBuf> = None;
    let mut device: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("wakeup-reason --input 缺少值\n{}", usage()))?;
                if input.replace(PathBuf::from(v)).is_some() {
                    return Err(format!("wakeup-reason 只接受一个 --input\n{}", usage()));
                }
            }
            "--device" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("wakeup-reason --device 缺少值\n{}", usage()))?;
                if device.replace(v.to_string()).is_some() {
                    return Err(format!("wakeup-reason 只接受一个 --device\n{}", usage()));
                }
            }
            other => return Err(format!("未知选项 {other:?}\n{}", usage())),
        }
        i += 1;
    }
    let input = input.ok_or_else(|| format!("wakeup-reason 需要 --input\n{}", usage()))?;
    let device = device.ok_or_else(|| format!("wakeup-reason 需要 --device\n{}", usage()))?;
    let budget = budget_args.budget;
    match bh_engine::extract_wakeup_reasons(&input, &device, &budget) {
        Ok(outcome) => {
            use std::io::Write as _;
            let stdout = std::io::stdout();
            let mut lock = stdout.lock();
            lock.write_all(outcome.csv.as_bytes())
                .map_err(|e| format!("写 stdout 失败: {e}"))?;
            lock.flush().map_err(|e| format!("刷 stdout 失败: {e}"))?;
            // warnings 单独走 stderr（JSON 数组，与 oracle 桥 -warnings 文件同格式）。
            eprintln!("{}", serde_json::to_string(&outcome.warnings).unwrap());
            Ok(ExitCode::from(0))
        }
        Err(e) => {
            let (exit, obj) = error_object(&e);
            eprintln!("{}", serde_json::to_string(&obj).unwrap());
            Ok(ExitCode::from(exit))
        }
    }
}

/// `broadcasts`／`dmesg`／`wearable`（M1-7 时间线三合一）：bugreport 文本 → CSV。
///
/// 成功 stdout 仅输出 CSV（首行固定 `metric,type,start_time,end_time,value,opt`）；
/// 失败 stdout 为空、stderr 为既有结构化错误 JSON（复用 `error_object` 映射：
/// INPUT_CORRUPT/INPUT_IO→2、UNSUPPORTED_FORMAT→3）。缺/重复/未知参数 exit 64。
fn cmd_timeline(
    args: &[String],
    name: &str,
    extract: fn(
        &Path,
        &bh_engine::SourceBudget,
    ) -> Result<bh_engine::TimelinesOutcome, bh_engine::EngineError>,
) -> Result<ExitCode, String> {
    let mut input: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("{name} --input 缺少值\n{}", usage()))?;
                if input.replace(PathBuf::from(v)).is_some() {
                    return Err(format!("{name} 只接受一个 --input\n{}", usage()));
                }
            }
            other => return Err(format!("未知选项 {other:?}\n{}", usage())),
        }
        i += 1;
    }
    let input = input.ok_or_else(|| format!("{name} 需要 --input\n{}", usage()))?;
    let budget = bh_engine::SourceBudget::default();
    match extract(&input, &budget) {
        Ok(outcome) => {
            // stdout 仅 CSV（csv 已含 header 首行与逐行 LF）。
            use std::io::Write as _;
            let stdout = std::io::stdout();
            let mut lock = stdout.lock();
            lock.write_all(outcome.csv.as_bytes())
                .map_err(|e| format!("写 stdout 失败: {e}"))?;
            lock.flush().map_err(|e| format!("刷 stdout 失败: {e}"))?;
            Ok(ExitCode::from(0))
        }
        Err(e) => {
            let (exit, obj) = error_object(&e);
            eprintln!("{}", serde_json::to_string(&obj).unwrap());
            Ok(ExitCode::from(exit))
        }
    }
}

fn cmd_broadcasts(args: &[String]) -> Result<ExitCode, String> {
    cmd_timeline(args, "broadcasts", bh_engine::extract_broadcasts)
}

fn cmd_dmesg(args: &[String]) -> Result<ExitCode, String> {
    cmd_timeline(args, "dmesg", bh_engine::extract_dmesg)
}

fn cmd_wearable(args: &[String]) -> Result<ExitCode, String> {
    cmd_timeline(args, "wearable", bh_engine::extract_wearable)
}

/// `activity`（M1-7 activity 时间线）：`--input <bugreport> --packages <packages.json>`。
///
/// 成功 stdout 仅 canonical CSV（`activity_csv_order_key/v1` 升序、单 header）；
/// warnings 非空时以 JSON 数组写 stderr（不升级为错误）；任一 Parse errors →
/// INPUT_CORRUPT exit 2 且 stdout 空；I/O → INPUT_IO exit 2；
/// 缺/重复/未知参数 exit 64。
fn cmd_activity(args: &[String]) -> Result<ExitCode, String> {
    let mut input: Option<PathBuf> = None;
    let mut packages: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("activity --input 缺少值\n{}", usage()))?;
                if input.replace(PathBuf::from(v)).is_some() {
                    return Err(format!("activity 只接受一个 --input\n{}", usage()));
                }
            }
            "--packages" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("activity --packages 缺少值\n{}", usage()))?;
                if packages.replace(PathBuf::from(v)).is_some() {
                    return Err(format!("activity 只接受一个 --packages\n{}", usage()));
                }
            }
            other => return Err(format!("未知选项 {other:?}\n{}", usage())),
        }
        i += 1;
    }
    let input = input.ok_or_else(|| format!("activity 需要 --input\n{}", usage()))?;
    let packages = packages.ok_or_else(|| format!("activity 需要 --packages\n{}", usage()))?;
    let budget = bh_engine::SourceBudget::default();
    match bh_engine::extract_activity(&input, &packages, &budget) {
        Ok(outcome) => {
            use std::io::Write as _;
            let stdout = std::io::stdout();
            let mut lock = stdout.lock();
            lock.write_all(outcome.csv.as_bytes())
                .map_err(|e| format!("写 stdout 失败: {e}"))?;
            lock.flush().map_err(|e| format!("刷 stdout 失败: {e}"))?;
            if !outcome.warnings.is_empty() {
                eprintln!("{}", serde_json::to_string(&outcome.warnings).unwrap());
            }
            Ok(ExitCode::from(0))
        }
        Err(e) => {
            let (exit, obj) = error_object(&e);
            eprintln!("{}", serde_json::to_string(&obj).unwrap());
            Ok(ExitCode::from(exit))
        }
    }
}

/// `history-parse`：flag 面镜像冻结 `cmd/history-parse/local_history_parse.go:31-37`
/// （`--input`／`--summary batteryLevel|totalTime`／`--csv`／`--scrub|--no-scrub`／
/// `--multiple`，Go `-scrub` 默认 true、`-multiple` 默认 false）。
///
/// 流程对齐 `processFile`（LP:61-117）＋`main`（LP:119-151）：报告全文作为 history 传
/// `ExtractAppsFromBugReport`＋`UIDAndPackageNameMapping`＋`AnalyzeHistory`（LP:78-86）；
/// summary 过滤 `InitialBatteryLevel != FinalBatteryLevel`（LP:88-94）；
/// `batteryLevel` 时 `AnalyzeHistory` 的 CSV 写入丢弃（Go `ioutil.Discard`，LP:73-76）、
/// 电平摘要 CSV 经 `BatteryLevelSummariesToCSV` 另写（LP:111-114，维度 header 仅
/// `isFirstFile` 为 true 时写；walk 每处理一个条目后重赋值 false，LP:134-146）；
/// `totalTime` 时事件 CSV 直写 `--csv`（LP:74-76）。
///
/// stdout 对齐 Go：`Parsing <fname>`（LP:71，fname＝传入路径原文，Go `Contents` 以路径
/// 原文为 map key）；`\nNumber of summaries  N \n\n`（LP:105 `fmt.Println` 操作数间距：
/// 数量前两空格、后一空格）；逐 summary `Print`（PP:1354-1555）汇入缓冲后
/// `fmt.Println(result)`（LP:106-108/143/149）；`-multiple` 每条目前置
/// `Processing  <path> ...`（LP:141 `fmt.Println`），walk 序＝`filepath.Walk` 目录名
/// 排序递归（stdlib path.go，非根条目不过滤目录/扩展、忽略 walk 错误）。
/// usage／输入错误 rc=64（PLAN 口径，Go 为 log.Fatal/usage rc=1 的登记偏差；
/// `--multiple` 输入非目录 Go 静默空跑 rc=0，此处按 PLAN 报错 rc=64）。
fn history_parse_diagnostic(
    severity: &str,
    message: String,
    diagnostics: &[String],
) -> bh_engine::ErrorObject {
    bh_engine::ErrorObject {
        code: "INPUT_CORRUPT".to_string(),
        severity: severity.to_string(),
        message,
        source: "bh-history".to_string(),
        locator: None,
        details: serde_json::to_string(&diagnostics.iter().take(32).collect::<Vec<_>>()).ok(),
    }
}

/// history-parse 失败分类：用法错误走 ErrorObject JSON（USAGE exit 64）、
/// 预算超限走 INPUT_LIMIT exit 2、默认路径输入/IO 错误保留冻结 Go 兼容纯文本 rc=64。
enum HistoryParseFail {
    Usage(String),
    InputLimit(String),
    Plain(String),
}

/// 预算超限出口：单行 ErrorObject JSON（INPUT_LIMIT，exit 2，stdout 空）。
fn history_parse_limit_exit(detail: String) -> ExitCode {
    let obj = bh_engine::ErrorObject {
        code: "INPUT_LIMIT".to_string(),
        severity: "error".to_string(),
        message: format!("input limit exceeded: {detail}"),
        source: "bh-source".to_string(),
        locator: None,
        details: None,
    };
    eprintln!("{}", serde_json::to_string(&obj).unwrap());
    ExitCode::from(2)
}

fn cmd_history_parse(args: &[String]) -> Result<ExitCode, String> {
    match cmd_history_parse_inner(args) {
        Ok(code) => Ok(code),
        Err(HistoryParseFail::Usage(m)) => Ok(output_error_exit(&output_usage_error(m))),
        Err(HistoryParseFail::InputLimit(m)) => Ok(history_parse_limit_exit(m)),
        Err(HistoryParseFail::Plain(m)) => Err(m),
    }
}

fn cmd_history_parse_inner(args: &[String]) -> Result<ExitCode, HistoryParseFail> {
    let usage_fail = |m: String| HistoryParseFail::Usage(m);
    let hint = "（用 bhistorian history-parse --help 查看用法）";
    let mut input: Option<PathBuf> = None;
    // Go flag 默认 `parseutils.FormatBatteryLevel`（LP:32）。
    let mut summary: Option<String> = None;
    let mut csv: Option<PathBuf> = None;
    // Go `-scrub` 默认 true（LP:35）。
    let mut scrub = true;
    // Go `-multiple` 默认 false（LP:36）。
    let mut multiple = false;
    let mut strict = false;
    let mut max_uncompressed_mb: Option<u64> = None;
    let mut strict_errors = Vec::new();
    let mut strict_warnings = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let take_value = |i: &mut usize, flag: &str| -> Result<String, HistoryParseFail> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| usage_fail(format!("history-parse {flag} 缺少值{hint}")))
        };
        match args[i].as_str() {
            "--input" => {
                let v = take_value(&mut i, "--input")?;
                if input.replace(PathBuf::from(v)).is_some() {
                    return Err(usage_fail(format!("history-parse 重复的 --input{hint}")));
                }
            }
            "--summary" => {
                let v = take_value(&mut i, "--summary")?;
                if summary.replace(v).is_some() {
                    return Err(usage_fail(format!("history-parse 重复的 --summary{hint}")));
                }
            }
            "--csv" => {
                let v = take_value(&mut i, "--csv")?;
                if csv.replace(PathBuf::from(v)).is_some() {
                    return Err(usage_fail(format!("history-parse 重复的 --csv{hint}")));
                }
            }
            "--max-uncompressed-mb" => {
                let v = take_value(&mut i, "--max-uncompressed-mb")?;
                let n = parse_max_uncompressed_mb_bare(&v)
                    .map_err(|e| usage_fail(format!("history-parse {e}{hint}")))?;
                if max_uncompressed_mb.replace(n).is_some() {
                    return Err(usage_fail(format!(
                        "history-parse 重复的 --max-uncompressed-mb{hint}"
                    )));
                }
            }
            "--scrub" => scrub = true,
            "--no-scrub" => scrub = false,
            "--multiple" => multiple = true,
            "--strict" => strict = true,
            other => {
                return Err(usage_fail(format!(
                    "history-parse 未知选项 {other:?}{hint}"
                )));
            }
        }
        i += 1;
    }
    let format = match summary.as_deref().unwrap_or("batteryLevel") {
        "batteryLevel" => bh_history::FORMAT_BATTERY_LEVEL,
        "totalTime" => bh_history::FORMAT_TOTAL_TIME,
        other => {
            return Err(usage_fail(format!(
                "history-parse 不支持的 --summary {other:?}{hint}"
            )));
        }
    };
    let input = input.ok_or_else(|| usage_fail(format!("history-parse 需要 --input{hint}")))?;
    if multiple && !input.is_dir() {
        // Go LP:39-57 未校验目录（Walk 非目录静默空跑）；PLAN 错误路径 rc=64 登记偏差。
        return Err(usage_fail(format!(
            "history-parse multiple 输入非目录: {}{hint}",
            input.display()
        )));
    }
    let budget = budget_with_limits(None, max_uncompressed_mb);

    let mut csv_out = String::new();
    let mut process = |fname: &str, path: &Path, is_first_file: bool| -> Result<(), HistoryParseFail> {
        // 输入打开口径与 extract-records 一致（TXT/ZIP；open_path 校验 bugreport 头）。
        let br = read_report_text(path, &budget)?;
        println!("Parsing {fname}");
        let (pkgs, pkg_errs) = bh_history::extract_apps_from_bug_report(&br);
        if strict {
            strict_warnings.extend(pkg_errs.iter().map(|e| format!("package list: {e}")));
        } else {
            for e in &pkg_errs {
                eprintln!("package list: {e}");
            }
        }
        let (upm, map_errs) = bh_history::uid_and_package_name_mapping(&br, &pkgs);
        if strict {
            strict_warnings.extend(map_errs.iter().map(|e| format!("package mapping: {e}")));
        } else {
            for e in &map_errs {
                eprintln!("package mapping: {e}");
            }
        }
        // batteryLevel 时 Go 侧 AnalyzeHistory 接 Discard（LP:73-76），此处同样只落中转缓冲。
        let mut csv_buf = String::new();
        let rep = bh_history::analyze_history(&mut csv_buf, &br, format, &upm, scrub);
        let filtered: Vec<bh_history::ActivitySummary> = rep
            .summaries
            .iter()
            .filter(|s| s.initial_battery_level != s.final_battery_level)
            .cloned()
            .collect();
        if rep.timestamps_altered {
            println!("Some timestamps were changed while processing the log.");
        }
        if !rep.errs.is_empty() {
            strict_errors.extend(rep.errs.iter().cloned());
            if !strict {
                println!("Errors encountered:");
                for e in &rep.errs {
                    println!("{e}");
                }
            }
        }
        // LP:105 `fmt.Println("\nNumber of summaries ", len(a), "\n")`：数量前两空格、后一空格。
        println!("\nNumber of summaries  {} \n", filtered.len());
        let mut buf = String::new();
        for s in &filtered {
            summary_print(&mut buf, s);
        }
        // LP:143/149 `fmt.Println(result)`：缓冲原文＋尾换行。
        println!("{buf}");
        if format == bh_history::FORMAT_BATTERY_LEVEL {
            bh_history::battery_level_summaries_to_csv(&mut csv_out, &filtered, is_first_file);
        } else {
            csv_out.push_str(&csv_buf);
        }
        Ok(())
    };

    if multiple {
        let mut is_first_file = true;
        history_walk(
            &input,
            &input.to_string_lossy(),
            &mut process,
            &mut is_first_file,
        )?;
    } else {
        // 单文件：fname＝`--input` 原文（Go Contents 以路径原文为 map key，LP:71）。
        process(&input.to_string_lossy(), &input, true)?;
    }
    if let Some(csv_path) = csv {
        std::fs::write(&csv_path, csv_out).map_err(|e| {
            HistoryParseFail::Plain(format!("写 CSV 失败 {}: {e}", csv_path.display()))
        })?;
    }
    if strict && !strict_warnings.is_empty() {
        let obj = history_parse_diagnostic(
            "warning",
            format!(
                "history parse completed with {} package warnings",
                strict_warnings.len()
            ),
            &strict_warnings,
        );
        eprintln!("{}", serde_json::to_string(&obj).unwrap());
    }
    if !strict_errors.is_empty() {
        let obj = history_parse_diagnostic(
            "error",
            format!(
                "history parse completed with {} errors",
                strict_errors.len()
            ),
            &strict_errors,
        );
        eprintln!("{}", serde_json::to_string(&obj).unwrap());
        return Ok(ExitCode::from(2));
    }
    Ok(ExitCode::from(0))
}

/// `filepath.Walk`（stdlib path.go）语义：目录名排序、递归、非根条目全部交 `process`
/// （Go 未过滤目录/扩展，`isFirstFile` 每条目后置 false）。`read_dir` 打开失败
/// （根列举失败）＝Go Walk 忽略（LP:137-146）；条目逐项检查，条目错误＝Go
/// `log.Fatal` 路径，此处按 history-parse 登记口径返回 Err（rc=64）。
/// 展示路径＝`filepath.Join`＋`Clean` 在 Windows 的 `\` 连接口径。
fn history_walk(
    dir: &Path,
    display: &str,
    process: &mut dyn FnMut(&str, &Path, bool) -> Result<(), HistoryParseFail>,
    is_first_file: &mut bool,
) -> Result<(), HistoryParseFail> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        // Go Walk 根列举失败＝walkFn(root, err) 后终止，忽略返回值（LP:137-146）。
        return Ok(());
    };
    let mut names: Vec<std::ffi::OsString> = Vec::new();
    for res in rd {
        // 条目错误＝Go `log.Fatal` 路径，按 history-parse 登记口径返回 Err（rc=64）。
        let ent = res.map_err(|e| {
            HistoryParseFail::Plain(format!("读目录条目失败 {}: {e}", dir.display()))
        })?;
        names.push(ent.file_name());
    }
    names.sort();
    for name in names {
        let path = dir.join(&name);
        let disp = format!(
            "{}\\{}",
            display.replace('/', "\\").trim_end_matches('\\'),
            name.to_string_lossy()
        );
        println!("Processing  {} ...", disp);
        process(&disp, &path, *is_first_file)?;
        *is_first_file = false;
        if path.is_dir() {
            history_walk(&path, &disp, process, is_first_file)?;
        }
    }
    Ok(())
}

/// 复用 `bh_source::open_path`（TXT/ZIP 与 extract-records 同口径）取报告全文。
///
/// Go `bugreportutils.ExtractBugReport`（BU:274-292）对 ZIP 以 map 迭代挑首个
/// IsBugReport 条目（序不定）；Rust 侧按 `read_zip_main_entry` 主条目规则取一
/// （登记偏差，报错文本不逐字一致）。
fn read_report_text(input: &Path, budget: &bh_source::SourceBudget) -> Result<String, HistoryParseFail> {
    // 预算超限（总解压/单条目/纯文本上限）→ INPUT_LIMIT exit 2 JSON；其余输入/IO
    // 错误保留冻结 Go 兼容纯文本 rc=64（文本与改动前逐字一致）。
    let map_source_err = |e: bh_source::SourceError| match e {
        bh_source::SourceError::InputLimit { detail } => HistoryParseFail::InputLimit(detail),
        e => HistoryParseFail::Plain(format!("输入错误：{e}")),
    };
    let opened = bh_source::open_path(input, budget).map_err(map_source_err)?;
    let bytes = match opened.container_kind {
        bh_source::ContainerKind::Text => std::fs::read(input).map_err(|e| {
            HistoryParseFail::Plain(format!("读文件失败 {}: {e}", input.display()))
        })?,
        bh_source::ContainerKind::Zip => {
            let f = std::fs::File::open(input).map_err(|e| {
                HistoryParseFail::Plain(format!("读文件失败 {}: {e}", input.display()))
            })?;
            bh_source::read_zip_main_entry(f, &opened.display_name, budget)
                .map_err(map_source_err)?
                .bytes
        }
    };
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// `history-events`：P61/B2 history-events/v1 独立加性面（NDJSON）。
///
/// 成功 stdout 仅 NDJSON（header/pool_entry/event/summary 四行型）、stderr 空
/// （P50 html 先例）；错误出口复用登记码（零新码）：版本门 35..=36 外→
/// UNSUPPORTED_VERSION exit 3（power-window 先例）；输入损坏→INPUT_CORRUPT exit 2；
/// 序列化失败→INTERNAL exit 5。冻结 history-parse 面语义零改动。
fn cmd_history_events(args: &[String]) -> Result<ExitCode, String> {
    let budget_args = extract_budget_args(args)?;
    let args = budget_args.args.as_slice();
    let mut input: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("--input 缺少值\n{}", usage()))?;
                if input.replace(PathBuf::from(v)).is_some() {
                    return Err(format!("history-events 只接受一个输入\n{}", usage()));
                }
            }
            other if !other.starts_with('-') => {
                if input.replace(PathBuf::from(other)).is_some() {
                    return Err(format!("history-events 只接受一个输入\n{}", usage()));
                }
            }
            other => return Err(format!("未知选项 {other:?}\n{}", usage())),
        }
        i += 1;
    }
    let input = input.ok_or_else(|| format!("history-events 需要 --input\n{}", usage()))?;
    let (text, source_id, _, _) = match read_history_input_with_budget(&input, &budget_args.budget)
    {
        Ok(v) => v,
        Err(e) => {
            let (exit, obj) = error_object(&e);
            eprintln!("{}", serde_json::to_string(&obj).unwrap());
            return Ok(ExitCode::from(exit));
        }
    };
    match bh_history_events::build_history_events(&text, &source_id) {
        Ok(lines) => match bh_history_events::to_ndjson(&lines) {
            Ok(ndjson) => {
                print!("{ndjson}");
                Ok(ExitCode::from(0))
            }
            Err(e) => {
                eprintln!("{}", internal_error_object(e.detail));
                Ok(ExitCode::from(5))
            }
        },
        Err(e) => match e.kind {
            bh_history_events::ErrorKind::UnsupportedVersion => {
                let ce = bh_engine::CompareError::UnsupportedVersion { detail: e.detail };
                let (exit, obj) = compare_error_object(&ce);
                eprintln!("{}", serde_json::to_string(&obj).unwrap());
                Ok(ExitCode::from(exit))
            }
            bh_history_events::ErrorKind::InputCorrupt => Ok(output_error_exit(
                &bh_output::OutputError::InputCorrupt(e.detail),
            )),
        },
    }
}

/// `history-records`：P62/B2 records/v1 history 投影（独立信封车道）。
///
/// stdout 仅 records/v1 信封 JSON（仅 history 记录；不并入 extract-records，
/// cheetah 既有真实 golden 车道零漂移）；stderr＝结构化摘要（extract-records
/// 先例，区别于 history-events 空 stderr）。错误出口复用登记码（零新码）：
/// 版本门 35..=36 外→UNSUPPORTED_VERSION exit 3；输入损坏→exit 2；序列化→5。
fn cmd_history_records(args: &[String]) -> Result<ExitCode, String> {
    let budget_args = extract_budget_args(args)?;
    let args = budget_args.args.as_slice();
    let mut input: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("--input 缺少值\n{}", usage()))?;
                if input.replace(PathBuf::from(v)).is_some() {
                    return Err(format!("history-records 只接受一个输入\n{}", usage()));
                }
            }
            other if !other.starts_with('-') => {
                if input.replace(PathBuf::from(other)).is_some() {
                    return Err(format!("history-records 只接受一个输入\n{}", usage()));
                }
            }
            other => return Err(format!("未知选项 {other:?}\n{}", usage())),
        }
        i += 1;
    }
    let input = input.ok_or_else(|| format!("history-records 需要 --input\n{}", usage()))?;
    let (text, source_id, content_sha, _) =
        match read_history_input_with_budget(&input, &budget_args.budget) {
            Ok(v) => v,
            Err(e) => {
                let (exit, obj) = error_object(&e);
                eprintln!("{}", serde_json::to_string(&obj).unwrap());
                return Ok(ExitCode::from(exit));
            }
        };
    let lines = match bh_history_events::build_history_events(&text, &source_id) {
        Ok(v) => v,
        Err(e) => return Ok(history_error_exit(&e)),
    };
    let entry_name = bh_source::source_display_name(&input);
    let proj = match bh_history_events::project_history_events(&lines, &entry_name) {
        Ok(v) => v,
        Err(e) => return Ok(history_error_exit(&e)),
    };
    // stderr 摘要（计数/.metric 分布/notice 汇总取自 P61 summary 行）。
    let (counts, notices, report_version) = match lines.last() {
        Some(bh_history_events::HistoryEventsLine::Summary(s)) => {
            let rv = match lines.first() {
                Some(bh_history_events::HistoryEventsLine::Header(h)) => h.report_version,
                _ => 0,
            };
            (
                serde_json::to_value(&s.counts).unwrap(),
                serde_json::to_value(&s.notices).unwrap(),
                rv,
            )
        }
        _ => (serde_json::Value::Null, serde_json::Value::Null, 0),
    };
    let summary = serde_json::json!({
        "projection": "records/v1",
        "history_face": "history-events/v1",
        "report_version": report_version,
        "records": proj.records.len(),
        "per_metric": proj.per_metric,
        "records_with_warnings": proj.records_with_warnings,
        "duplicates": proj.duplicates,
        "history_counts": counts,
        "history_notices": notices,
    });
    eprintln!("{}", serde_json::to_string_pretty(&summary).unwrap());
    let envelope = bh_record::Envelope::new(content_sha.clone(), proj.records);
    match envelope.to_json() {
        Ok(json) => {
            println!("{json}");
            Ok(ExitCode::from(0))
        }
        Err(e) => {
            eprintln!("{}", internal_error_object(e.to_string()));
            Ok(ExitCode::from(5))
        }
    }
}

/// `history-window`：从 history-events/v1 事件流重放状态，输出指定窗口（或自动
/// 最高放电窗）的客观行为/电量事实摘要；不做因果结论。
fn cmd_history_window(args: &[String]) -> Result<ExitCode, String> {
    let budget_args = extract_budget_args(args)?;
    let args = budget_args.args.as_slice();
    let mut input: Option<PathBuf> = None;
    let mut from_ms: Option<i64> = None;
    let mut to_ms: Option<i64> = None;
    let mut top_apps: usize = 10;
    let mut top_windows: usize = 3;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("--input 缺少值\n{}", usage()))?;
                if input.replace(PathBuf::from(v)).is_some() {
                    return Err(format!("history-window 只接受一个输入\n{}", usage()));
                }
            }
            "--from-ms" | "--to-ms" => {
                let flag = args[i].clone();
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("{flag} 缺少值\n{}", usage()))?;
                let n: i64 = v.parse().map_err(|_| {
                    format!("{flag} 需要 epoch 毫秒整数，收到 {v:?}\n{}", usage())
                })?;
                let slot = if flag == "--from-ms" {
                    &mut from_ms
                } else {
                    &mut to_ms
                };
                if slot.replace(n).is_some() {
                    return Err(format!("重复的 {flag}\n{}", usage()));
                }
            }
            "--top-apps" | "--top-windows" => {
                let flag = args[i].clone();
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("{flag} 缺少值\n{}", usage()))?;
                let max = if flag == "--top-apps" { 50 } else { 20 };
                let n: usize = v.parse().map_err(|_| {
                    format!("{flag} 需要 1..={max} 的整数，收到 {v:?}\n{}", usage())
                })?;
                if !(1..=max).contains(&n) {
                    return Err(format!(
                        "{flag} 需要 1..={max} 的整数，收到 {v:?}\n{}",
                        usage()
                    ));
                }
                if flag == "--top-apps" {
                    top_apps = n;
                } else {
                    top_windows = n;
                }
            }
            other if !other.starts_with('-') => {
                if input.replace(PathBuf::from(other)).is_some() {
                    return Err(format!("history-window 只接受一个输入\n{}", usage()));
                }
            }
            other => return Err(format!("未知选项 {other:?}\n{}", usage())),
        }
        i += 1;
    }
    if from_ms.is_some() != to_ms.is_some() {
        return Err(format!("--from-ms 与 --to-ms 必须同时给出\n{}", usage()));
    }
    if let (Some(a), Some(b)) = (from_ms, to_ms) {
        if a >= b {
            return Err(format!("--from-ms 必须小于 --to-ms\n{}", usage()));
        }
    }
    let input = input.ok_or_else(|| format!("history-window 需要 --input\n{}", usage()))?;
    let (text, source_id, _, _) = match read_history_input_with_budget(&input, &budget_args.budget)
    {
        Ok(v) => v,
        Err(e) => {
            let (exit, obj) = error_object(&e);
            eprintln!("{}", serde_json::to_string(&obj).unwrap());
            return Ok(ExitCode::from(exit));
        }
    };
    let lines = match bh_history_events::build_history_events(&text, &source_id) {
        Ok(v) => v,
        Err(e) => return Ok(history_error_exit(&e)),
    };
    let view = history_window::derive_history_window(
        &lines,
        &source_id,
        &history_window::HistoryWindowOptions {
            from_ms,
            to_ms,
            top_apps,
            top_windows,
        },
    );
    match serde_json::to_string_pretty(&view) {
        Ok(json) => {
            println!("{json}");
            Ok(ExitCode::from(0))
        }
        Err(e) => {
            eprintln!("{}", internal_error_object(e.to_string()));
            Ok(ExitCode::from(5))
        }
    }
}

/// P78：B2 read-time 派生错误（history-findings 与呈现面共用同一 helper）。
enum HistoryFindingsError {
    Engine(bh_engine::EngineError),
    Events(bh_history_events::HistoryEventsError),
    Serialize(String),
    TimelineCorrupt(String),
}

/// P78：B2 read-time 派生结果（唯一 helper：同一输入只派生一次，view 供两面呈现）。
/// P102：同一 `lines` 单次派生 Timeline 视图（与 B2 共用 read_history_input→
/// build_history_events 链，不另建身份）。
struct HistoryFindingsDerived {
    report: bh_output::FindingsReport,
    view: bh_output::HistoryFindingsView,
    timeline: Option<bh_output::history_timeline::HistoryTimelineView>,
    skipped_lines: u64,
    clear_boundaries: usize,
    overflow_stopped: bool,
    // v2 复用内存字段（本就已算出，移入返回结构避免二次解析/重读；非 v2 调用方忽略不影响输出字节）
    history_records: Vec<bh_record::StandardRecord>,
    clear_times_us: Vec<i64>,
    overflow_time_us: Option<i64>,
    lock_facts: bh_output::history_lock_facts::HistoryLockFacts,
    raw_text: String,
    report_version: i64,
}

fn timeline_warn(warnings: &mut Vec<String>, total: &mut u64, msg: String) {
    *total += 1;
    if warnings.len() < 8 {
        let flat = msg.replace(['\n', '\r'], " ");
        warnings.push(flat.chars().take(160).collect());
    }
}

fn append_timeline_csv_events(
    out: &mut Vec<bh_output::history_timeline::TimelineSourceEvent>,
    source: &str,
    csv_text: &str,
    strict: bool,
    warnings: &mut Vec<String>,
    warnings_total: &mut u64,
) -> Result<(), String> {
    if csv_text.trim().is_empty() {
        return Ok(());
    }
    let (mut map, errs) = bh_history::extract_events(csv_text, None);
    if !errs.is_empty() {
        if strict {
            return Err(format!("totalTime CSV 回读失败: {}", errs[0]));
        }
        for e in errs.iter().take(8) {
            timeline_warn(warnings, warnings_total, format!("{source}: {e}"));
        }
        return Ok(());
    }
    let mut keys: Vec<String> = map.keys().cloned().collect();
    keys.sort();
    let mut wire: u64 = 0;
    for key in keys {
        let mut evs = map.remove(&key).unwrap_or_default();
        evs.sort_by(|a, b| {
            (a.start, a.end, &a.event_type, &a.value, &a.opt).cmp(&(
                b.start,
                b.end,
                &b.event_type,
                &b.value,
                &b.opt,
            ))
        });
        for e in evs {
            if e.end < e.start {
                timeline_warn(
                    warnings,
                    warnings_total,
                    format!("{source}/{key}: end<start skipped ({},{})", e.start, e.end),
                );
                continue;
            }
            out.push(bh_output::history_timeline::TimelineSourceEvent {
                source: source.to_string(),
                metric: key.clone(),
                event_type: e.event_type,
                start_ms: e.start,
                end_ms: e.end,
                value: e.value,
                opt: e.opt,
                wire_index: wire,
            });
            wire += 1;
        }
    }
    Ok(())
}

fn input_is_zip(path: &Path) -> bool {
    use std::io::Read as _;
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut h = [0u8; 4];
    let Ok(n) = f.read(&mut h) else {
        return false;
    };
    matches!(
        bh_source::sniff_kind(&h[..n]),
        Ok(bh_source::ContainerKind::Zip)
    )
}

/// 选择性读取 ZIP 高价值补充条目（dumpstate_board.txt 电源 uevent 快照 + 文本 tombstone 头），
/// 并对全量索引做互斥组统计；proto/.pb 等只计数索引，不冒充已解析。
fn collect_timeline_supplemental(
    input: &Path,
    ctx: &mut bh_output::history_timeline::TimelineContext,
    warnings: &mut Vec<String>,
    warnings_total: &mut u64,
    source_budget: &bh_source::SourceBudget,
) {
    use bh_output::history_timeline::{ArchiveGroupStat, PowerSnapshotItem, TombstoneSummaryItem};
    if !input_is_zip(input) {
        ctx.supplemental.power_snapshot_note =
            "非 ZIP 文本输入：无 dumpstate_board.txt 电源 uevent 快照（不补 0）。".to_string();
        ctx.supplemental.tombstones_note = "非 ZIP 文本输入：无归档 tombstones 目录。".to_string();
        return;
    }
    let selector = |name: &str, size: u64| -> bool {
        if name == "dumpstate_board.txt" || name.ends_with("/dumpstate_board.txt") {
            return size <= 32 * 1024 * 1024;
        }
        bh_timelines::supplemental::is_text_tombstone_entry(name) && size <= 16 * 1024 * 1024
    };
    match bh_source::read_zip_selected_matching(
        input,
        selector,
        33,
        source_budget,
        64 * 1024 * 1024,
    ) {
        Ok(sel) => {
            let main_name = sel
                .index
                .iter()
                .find(|e| e.role == bh_source::EntryRole::Main)
                .map(|e| e.name.as_str())
                .unwrap_or("");
            let group_order = ["main", "tombstones", "FS", "proto", "lshal-debug", "other"];
            for g in group_order {
                let mut count = 0u64;
                let mut bytes = 0u64;
                for e in &sel.index {
                    if bh_timelines::supplemental::archive_group_for_entry(&e.name, main_name) == g
                    {
                        count += 1;
                        bytes = bytes.saturating_add(e.uncompressed_size);
                    }
                }
                let note = match g {
                    "main" => "主 bugreport 条目（已解析）",
                    "tombstones" => {
                        "tombstones 目录全部非目录条目计数（含 .pb；仅选择性读取文本头，不解析 .pb）"
                    }
                    "FS" => {
                        "已索引（不含单列 tombstones 目录）；未全量解析其余 FS 内容，不伪造能力"
                    }
                    "proto" => "已索引，未做二进制解析",
                    "lshal-debug" => "已索引，未做结构解析",
                    _ => {
                        "其余条目（含 main_entry.txt / version.txt / dumpstate_board.txt 等；board 电源快照已单列提取）"
                    }
                };
                ctx.supplemental.archive_groups.push(ArchiveGroupStat {
                    group: g.to_string(),
                    entry_count: count,
                    uncompressed_bytes: bytes,
                    note: note.to_string(),
                });
            }
            let mut board_found = false;
            let mut t_seen = 0usize;
            for ent in &sel.entries {
                if ent.name == "dumpstate_board.txt" || ent.name.ends_with("/dumpstate_board.txt") {
                    board_found = true;
                    let text = String::from_utf8_lossy(&ent.bytes);
                    for r in bh_timelines::supplemental::parse_power_supply_board(&text) {
                        ctx.supplemental.power_snapshot.push(PowerSnapshotItem {
                            supply: r.supply,
                            key: r.key,
                            value: r.value,
                            unit: r.unit,
                        });
                    }
                } else if bh_timelines::supplemental::is_text_tombstone_entry(&ent.name) {
                    t_seen += 1;
                    let text = String::from_utf8_lossy(&ent.bytes);
                    if let Some(rec) =
                        bh_timelines::supplemental::parse_tombstone_text(&ent.name, &text)
                    {
                        ctx.supplemental.tombstones.push(TombstoneSummaryItem {
                            entry_name: rec.entry_name,
                            timestamp_text: rec.timestamp_text,
                            timestamp_ms: rec.timestamp_ms,
                            pid: rec.pid,
                            name: rec.name,
                            process: rec.process,
                            signal: rec.signal,
                            abort_message: rec.abort_message,
                        });
                    }
                }
            }
            ctx.supplemental.tombstones.sort_by(|a, b| {
                (a.timestamp_ms.unwrap_or(i64::MIN), &a.entry_name)
                    .cmp(&(b.timestamp_ms.unwrap_or(i64::MIN), &b.entry_name))
            });
            ctx.supplemental.power_snapshot_note = if board_found {
                format!(
                    "抓取时快照（dumpstate_board.txt 内 /sys/class/power_supply/ uevent KEY=VALUE），非 PM 时间序列；保留内核原始单位（uA/uV/uAh/0.1°C/%）。共 {} 项属性。",
                    ctx.supplemental.power_snapshot.len()
                )
            } else {
                "未在 ZIP 中找到 dumpstate_board.txt，无电源 uevent 快照（不补 0、不伪造时间序列）。".to_string()
            };
            ctx.supplemental.tombstones_note = format!(
                "选择性读取文本 tombstone_* {t_seen} 个（.pb 已排除，不解析），解析出 {} 条头部摘要；Tombstones lane 使用摘要 UTC 时间戳。",
                ctx.supplemental.tombstones.len()
            );
        }
        Err(e) => {
            ctx.supplemental.power_snapshot_note =
                format!("ZIP 补充条目受控读取失败（不阻塞主 Timeline）：{e}");
            ctx.supplemental.tombstones_note =
                "ZIP 补充条目受控读取失败，tombstone 摘要未提取。".to_string();
            timeline_warn(
                warnings,
                warnings_total,
                format!("Supplemental ZIP entries unavailable: {e}"),
            );
        }
    }
}

fn local_report_timezone() -> Option<String> {
    fn valid(name: &str) -> Option<String> {
        name.parse::<chrono_tz::Tz>().ok().map(|_| name.to_string())
    }
    if let Some(name) = std::env::var("TZ").ok().and_then(|tz| valid(&tz)) {
        return Some(name);
    }
    for path in ["/etc/localtime", "/var/db/timezone/zoneinfo"] {
        let Ok(target) = std::fs::read_link(path) else {
            continue;
        };
        let target = target.to_string_lossy();
        let Some(index) = target.find("zoneinfo/") else {
            continue;
        };
        if let Some(name) = valid(&target[index + "zoneinfo/".len()..]) {
            return Some(name);
        }
    }
    #[cfg(target_os = "linux")]
    if let Ok(name) = std::fs::read_to_string("/etc/timezone") {
        if let Some(name) = valid(name.trim()) {
            return Some(name);
        }
    }
    None
}

#[derive(Debug, Clone, Default)]
struct ReportPresentation {
    correct_rate_columns: bool,
    display_timezone: Option<String>,
}

fn build_timeline_context(
    input: &Path,
    text: &str,
    full_text: Option<&str>,
    power_monitor_input: Option<&Path>,
    kernel_trace_input: Option<&Path>,
    kernel_device: Option<&str>,
    source_budget: &bh_source::SourceBudget,
    presentation: &ReportPresentation,
    report_timezone: Option<&str>,
) -> Result<bh_output::history_timeline::TimelineContext, String> {
    build_timeline_context_with_raw(
        input,
        text,
        full_text,
        power_monitor_input,
        kernel_trace_input,
        kernel_device,
        None,
        source_budget,
        presentation,
        report_timezone,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_timeline_context_with_raw(
    input: &Path,
    text: &str,
    full_text: Option<&str>,
    power_monitor_input: Option<&Path>,
    kernel_trace_input: Option<&Path>,
    kernel_device: Option<&str>,
    pre_raw_records: Option<Vec<bh_record::StandardRecord>>,
    source_budget: &bh_source::SourceBudget,
    presentation: &ReportPresentation,
    report_timezone: Option<&str>,
) -> Result<bh_output::history_timeline::TimelineContext, String> {
    let mut ctx = bh_output::history_timeline::TimelineContext::default();
    let mut warnings = Vec::new();
    let mut warnings_total = 0u64;

    // 设备时区优先；缺失使用已识别的本机时区，无法识别才回退 UTC。
    ctx.report_timezone = report_timezone.map(str::to_owned);
    if ctx.report_timezone.is_none() {
        if let Ok(scan) = bh_source::scan_reader(text.as_bytes(), source_budget) {
            ctx.report_timezone = scan.meta.timezone.clone();
        }
    }
    if ctx.report_timezone.is_none() {
        ctx.report_timezone = local_report_timezone();
    }
    if presentation.correct_rate_columns && presentation.display_timezone.is_some() {
        ctx.report_timezone = presentation.display_timezone.clone();
    }

    let (pkgs, pkg_errs) = bh_history::extract_apps_from_bug_report(text);
    for e in pkg_errs.iter().take(4) {
        timeline_warn(&mut warnings, &mut warnings_total, format!("packages: {e}"));
    }
    let (upm, map_errs) = bh_history::uid_and_package_name_mapping(text, &pkgs);
    for e in map_errs.iter().take(4) {
        timeline_warn(&mut warnings, &mut warnings_total, format!("uid-map: {e}"));
    }

    // totalTime CSV：同一 text、scrub=true。
    let mut csv = String::new();
    let rep =
        bh_history::analyze_history(&mut csv, text, bh_history::FORMAT_TOTAL_TIME, &upm, true);
    // P2-1：冻结 Go 兼容解析器对 v36 已登记 token（Chtp/Eds/Sd/Ud/Mrc/Wrc 等）报
    // unknown key，属投影面已识别的误报；在报告警告呈现路径豁免（history-parse 的
    // strict_errors Go 兼容面不动）。过滤先于 timeline_warn，warnings 与 warnings_total
    // 同源同步减少（原则1）；真正未登记 token 仍保留告警。
    for e in rep
        .errs
        .iter()
        .filter(|e| !bh_history_events::is_known_token_only_error(e))
        .take(8)
    {
        timeline_warn(&mut warnings, &mut warnings_total, format!("history: {e}"));
    }
    append_timeline_csv_events(
        &mut ctx.source_events,
        "Battery History",
        &csv,
        true,
        &mut warnings,
        &mut warnings_total,
    )?;

    // Event log（仅成功且 errors 为空时消费）。
    let tl_pkgs: Vec<bh_timelines::packages::PackageInfo> = pkgs
        .iter()
        .map(|p| bh_timelines::packages::PackageInfo {
            pkg_name: p.pkg_name.clone(),
            uid: p.uid,
        })
        .collect();
    // UI-7：text 可能只是 CHECKIN 切片，EVENT LOG/Broadcast 段只存在于完整主报告；
    // 有全文时仅 Event/Broadcast 两处解析改用全文，其余解析维持原 text（输出零漂移）。
    let event_text = full_text.unwrap_or(text);
    let act = bh_timelines::parse_activity_sections(event_text, &tl_pkgs, Some(&["EVENT LOG"]));
    let ev_before = ctx.source_events.len();
    if let Some(log) = act.logs.get("EVENT LOG") {
        if log.csv.lines().count() > 1 {
            ctx.event_log_start_ms = Some(log.start_ms);
            append_timeline_csv_events(
                &mut ctx.source_events,
                "Event",
                &log.csv,
                false,
                &mut warnings,
                &mut warnings_total,
            )?;
        }
    }
    let ev_added = ctx.source_events.len() - ev_before;
    if ev_added == 0 {
        ctx.unavailable_sources.push("Event".to_string());
        timeline_warn(
            &mut warnings,
            &mut warnings_total,
            format!(
                "Event unavailable: {}",
                act.errors
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "no EVENT LOG rows".to_string())
            ),
        );
    } else if !act.errors.is_empty() {
        // 非致命段级问题（如真机双 SYSTEM LOG 重复段）降级为 warning，不升级为 Event unavailable。
        timeline_warn(
            &mut warnings,
            &mut warnings_total,
            format!(
                "Event log parser notes ({} total; EVENT LOG kept with {} rows): {}",
                act.errors.len(),
                ev_added,
                act.errors[0]
            ),
        );
    }
    for w in act.warnings.iter().take(4) {
        timeline_warn(&mut warnings, &mut warnings_total, format!("activity: {w}"));
    }

    // Broadcasts 直接基于已读出的主报告 text 调 bh_timelines（不重新走 ZIP 路径读取）；
    // 现代 report summary 的负偏移/1970 哨兵由 bh_timelines 累计 skipped，不升级为整源错误。
    let bdet = bh_timelines::parse_broadcasts_detailed(event_text);
    ctx.broadcast_summary_skipped = bdet.skipped_summary;
    if bdet.skipped_summary > 0 {
        timeline_warn(
            &mut warnings,
            &mut warnings_total,
            format!(
                "Broadcast report summary skipped {} invalid/undispatched records",
                bdet.skipped_summary
            ),
        );
    }
    let b_before = ctx.source_events.len();
    append_timeline_csv_events(
        &mut ctx.source_events,
        "Broadcasts",
        &bdet.csv,
        false,
        &mut warnings,
        &mut warnings_total,
    )?;
    let b_added = ctx.source_events.len() - b_before;
    if b_added == 0 && !bdet.errors.is_empty() {
        ctx.unavailable_sources.push("Broadcasts".to_string());
        timeline_warn(
            &mut warnings,
            &mut warnings_total,
            format!("Broadcasts unavailable: {}", bdet.errors[0]),
        );
    } else if !bdet.errors.is_empty() {
        timeline_warn(
            &mut warnings,
            &mut warnings_total,
            format!(
                "Broadcasts partial parse errors ({} total; {} rows kept): {}",
                bdet.errors.len(),
                b_added,
                bdet.errors[0]
            ),
        );
    }

    collect_timeline_supplemental(
        input,
        &mut ctx,
        &mut warnings,
        &mut warnings_total,
        source_budget,
    );

    if let Some(pm_input) = power_monitor_input {
        let out = bh_engine::extract_power_monitor(pm_input, source_budget)
            .map_err(|e| format!("Power Monitor: {e}"))?;
        if out.records.is_empty() {
            return Err("Power Monitor: no samples".to_string());
        }
        append_timeline_csv_events(
            &mut ctx.source_events,
            "Power Monitor",
            &out.csv,
            false,
            &mut warnings,
            &mut warnings_total,
        )?;
        ctx.pm_present = true;
    }
    if let Some(trace_input) = kernel_trace_input {
        let device = kernel_device.ok_or_else(|| "Kernel Trace: missing device".to_string())?;
        let out = bh_engine::extract_kernel_trace(input, trace_input, device, source_budget)
            .map_err(|e| format!("Kernel Trace: {e}"))?;
        append_timeline_csv_events(
            &mut ctx.source_events,
            "Kernel Trace",
            &out.csv,
            false,
            &mut warnings,
            &mut warnings_total,
        )?;
    }

    if let Some(raw) = pre_raw_records {
        ctx.raw_records = raw;
    } else {
        match bh_engine::extract_records(input, source_budget) {
            Ok(out) => ctx.raw_records = out.raw.records,
            Err(e) => timeline_warn(
                &mut warnings,
                &mut warnings_total,
                format!("App Stats unavailable: {e}"),
            ),
        }
    }

    let mut by_uid: std::collections::BTreeMap<i64, std::collections::BTreeSet<String>> =
        std::collections::BTreeMap::new();
    for pkg in &upm.pkg_list {
        if pkg.uid == 0 {
            continue;
        }
        by_uid
            .entry(pkg.uid as i64)
            .or_default()
            .insert(pkg.pkg_name.clone());
    }
    for (uid, name) in &upm.uid_to_package {
        if *uid == 0 {
            continue;
        }
        let set = by_uid.entry(*uid as i64).or_default();
        for part in name.split(';') {
            let p = part.trim();
            if !p.is_empty() {
                set.insert(p.to_string());
            }
        }
    }
    let mut declared: std::collections::BTreeMap<i64, std::collections::BTreeSet<String>> =
        Default::default();
    for rec in &ctx.raw_records {
        if rec.order_key.metric_name != "checkin.uid" {
            continue;
        }
        let uid = match rec.values.get("app_id") {
            Some(bh_record::RecordValue::Int(uid)) if *uid != 0 => *uid,
            _ => continue,
        };
        if let Some(bh_record::RecordValue::Str(package)) = rec.values.get("package") {
            declared.entry(uid).or_default().insert(package.clone());
        }
    }
    for (uid, names) in declared {
        by_uid.insert(uid, names);
    }
    let mut all_uids: std::collections::BTreeSet<i64> = by_uid.keys().copied().collect();
    for rec in &ctx.raw_records {
        let mut parts = rec.order_key.entity_key.0.split('|');
        if parts.next() == Some("uid") {
            if let Some(u) = parts.next().and_then(|s| s.parse::<i64>().ok()) {
                if u >= 0 {
                    all_uids.insert(u);
                }
            }
        }
    }
    for uid in all_uids {
        let empty_names = std::collections::BTreeSet::new();
        let names = by_uid.get(&uid).unwrap_or(&empty_names);
        let list: Vec<String> = names.iter().cloned().collect();
        let mapped = if (i32::MIN as i64..=i32::MAX as i64).contains(&uid) {
            bh_history::package_name(&upm, uid as i32)
        } else {
            String::new()
        };
        let pretty_map = |s: &str| {
            if s == "ANDROID_SYSTEM" {
                "android".to_string()
            } else {
                s.to_string()
            }
        };
        let name = if uid == 0 {
            "ROOT".to_string()
        } else {
            let first_mapped = mapped.split(';').next().unwrap_or("").trim();
            if !first_mapped.is_empty() {
                pretty_map(first_mapped)
            } else if let Some(first_pkg) = list.first() {
                first_pkg.clone()
            } else {
                format!("UNKNOWN_{uid}")
            }
        };
        let primary_pkg = list.first().cloned().unwrap_or_default();
        let mut search_names: Vec<String> = list.clone();
        search_names.push(name.clone());
        let extra = search_names.join(" ").to_ascii_lowercase();
        let package_info = upm
            .pkg_list
            .iter()
            .find(|p| p.uid as i64 == uid && p.pkg_name == primary_pkg);
        ctx.apps.push(bh_output::history_timeline::TimelineApp {
            uid,
            name,
            package: primary_pkg,
            extra_names: extra,
            version_code: package_info.and_then(|p| p.version_code),
            version_name: package_info.and_then(|p| p.version_name.clone()),
        });
    }
    ctx.bh_report_data = Some(crate::bh_report_feed::build_bh_report_data(
        text,
        &pkgs,
        &upm,
        ctx.report_timezone.as_deref(),
        presentation.correct_rate_columns.then_some(presentation),
    ));
    ctx.warnings = warnings;
    ctx.warnings_total = warnings_total;
    Ok(ctx)
}

/// P78／D1：唯一 read-time 派生 helper —— `read_history_input` → `build_history_events`
/// → `project_history_events` → Envelope/records_sha256 → `derive_history_findings`。
/// `history-findings`／HTML／AI 三条路径都只经此链；report/ai_context 不解析
/// history、不计算规则、不排序 findings。`report_version` 保留 header i64，
/// 缺 header／末行非 summary 回退 0（既有源码语义，本批不伪造缺 header 样本）。
fn derive_history_findings_view_with_limit(
    input: &Path,
    config: &bh_output::rule_config::HistoryRuleConfig,
    budget: &bh_engine::SourceBudget,
    max_findings: usize,
) -> Result<HistoryFindingsDerived, HistoryFindingsError> {
    derive_history_findings_view_with_aux(
        input,
        None,
        None,
        None,
        true,
        budget,
        config,
        &ReportPresentation::default(),
        max_findings,
    )
}

fn derive_history_findings_view_for_ai(
    input: &Path,
    source_budget: &bh_engine::SourceBudget,
) -> Result<HistoryFindingsDerived, HistoryFindingsError> {
    // 为 AI 的有界 history.summaries 复用同一 Timeline 派生；原始事件与表格不嵌入 AI 输出。
    derive_history_findings_view_with_aux(
        input,
        None,
        None,
        None,
        true,
        source_budget,
        &bh_output::rule_config::HistoryRuleConfig::default(),
        &ReportPresentation {
            correct_rate_columns: true,
            display_timezone: None,
        },
        bh_output::MAX_FINDINGS,
    )
}

fn derive_history_findings_view_with_aux(
    input: &Path,
    power_monitor_input: Option<&Path>,
    kernel_trace_input: Option<&Path>,
    kernel_device: Option<&str>,
    need_timeline: bool,
    source_budget: &bh_engine::SourceBudget,
    rule_config: &bh_output::rule_config::HistoryRuleConfig,
    presentation: &ReportPresentation,
    max_findings: usize,
) -> Result<HistoryFindingsDerived, HistoryFindingsError> {
    derive_history_findings_with_pre(
        input,
        power_monitor_input,
        kernel_trace_input,
        kernel_device,
        need_timeline,
        None,
        source_budget,
        rule_config,
        presentation,
        max_findings,
    )
}

#[allow(clippy::too_many_arguments)]
fn derive_history_findings_with_pre(
    input: &Path,
    power_monitor_input: Option<&Path>,
    kernel_trace_input: Option<&Path>,
    kernel_device: Option<&str>,
    need_timeline: bool,
    pre_raw_records: Option<Vec<bh_record::StandardRecord>>,
    source_budget: &bh_engine::SourceBudget,
    rule_config: &bh_output::rule_config::HistoryRuleConfig,
    presentation: &ReportPresentation,
    max_findings: usize,
) -> Result<HistoryFindingsDerived, HistoryFindingsError> {
    let (text, source_id, content_sha, report_timezone) =
        read_history_input_with_budget(input, source_budget)
            .map_err(HistoryFindingsError::Engine)?;
    let lines = bh_history_events::build_history_events(&text, &source_id)
        .map_err(HistoryFindingsError::Events)?;
    let entry_name = bh_source::source_display_name(input);
    let proj = bh_history_events::project_history_events(&lines, &entry_name)
        .map_err(HistoryFindingsError::Events)?;
    let (skipped_lines, report_version) = match lines.last() {
        Some(bh_history_events::HistoryEventsLine::Summary(s)) => {
            let rv = match lines.first() {
                Some(bh_history_events::HistoryEventsLine::Header(h)) => h.report_version,
                _ => 0,
            };
            (s.counts.skipped_history_lines, rv)
        }
        _ => (0, 0),
    };
    // P63 边界：RESET/START 清态时刻＋首个 OVERFLOW 停止点（冻结分析口径；
    // 投影无锚点记录，自 P61 事件流提取）。
    let mut clear_times_us: Vec<i64> = Vec::new();
    let mut overflow_time_us: Option<i64> = None;
    for l in &lines {
        if let bh_history_events::HistoryEventsLine::Event(e) = l {
            match e.kind {
                bh_history_events::model::EventKind::ResetTime
                | bh_history_events::model::EventKind::Start => {
                    if let Some(t) = e.time_ms {
                        clear_times_us.push(t * 1000);
                    }
                }
                bh_history_events::model::EventKind::Overflow if overflow_time_us.is_none() => {
                    overflow_time_us = e.time_ms.map(|t| t * 1000);
                }
                _ => {}
            }
        }
    }
    let envelope = bh_record::Envelope::new(content_sha.clone(), proj.records);
    let envelope_json = envelope
        .to_json()
        .map_err(|e| HistoryFindingsError::Serialize(e.to_string()))?;
    // records_sha256＝信封 JSON SHA-256（确定性身份；registry 登记口径）。
    use sha2::{Digest, Sha256};
    let records_sha: String = Sha256::digest(envelope_json.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let canonical_source_id = bh_domain::ids::Id32::from_hex(&content_sha).ok_or_else(|| {
        HistoryFindingsError::Serialize("invalid history content SHA-256".to_string())
    })?;
    let canonical = {
        let parsed = bh_checkin::parse_checkin_text(
            &text,
            &bh_checkin::CheckinParseContext {
                source_id: &canonical_source_id,
                entry_name: &entry_name,
            },
        );
        bh_checkin::project_records(
            &parsed,
            &bh_checkin::ProjectionContext {
                source_id: &canonical_source_id,
                entry_name: &entry_name,
                build_fingerprint: None,
                session_sdk_version: None,
                shared_uid_labels: None,
            },
        )
    };
    let power_facts = bh_output::ai_context::derive_power_facts(
        &canonical,
        &bh_output::analysis_window(&canonical),
    );
    let lock_facts = bh_output::history_lock_facts::build_history_lock_facts(
        &envelope.records,
        &canonical,
        skipped_lines,
        &clear_times_us,
        overflow_time_us,
    );
    let report = bh_output::history_findings::derive_history_findings_with_lock_facts(
        &envelope.records,
        &records_sha,
        skipped_lines,
        &clear_times_us,
        overflow_time_us,
        rule_config,
        max_findings,
        Some(&power_facts),
        Some(&lock_facts),
    );
    let mut view = bh_output::build_history_findings_view(&report, &source_id, report_version);
    // P103：同一 text 另派生 totalTime CSV/Event/Broadcast/app/timezone，构建 BH 对齐
    // history-timeline/v1 视图（解析/投影/白名单/上限/统计选择仍在既有层）。
    let timeline = if need_timeline {
        // UI-7：text 为 CHECKIN 切片；同一预算另读完整主报告供 Event/Broadcast 段解析。
        // 读取失败（如无主条目的分节 ZIP）回退原 text，保留既有 unavailable 警告。
        let full_text = bh_source::read_main_entry_bytes(input, source_budget)
            .ok()
            .map(|m| String::from_utf8_lossy(&m.bytes).into_owned());
        let timeline_ctx = match pre_raw_records {
            Some(pre_raw) => build_timeline_context_with_raw(
                input,
                &text,
                full_text.as_deref(),
                power_monitor_input,
                kernel_trace_input,
                kernel_device,
                Some(pre_raw),
                source_budget,
                presentation,
                report_timezone.as_deref(),
            ),
            None => build_timeline_context(
                input,
                &text,
                full_text.as_deref(),
                power_monitor_input,
                kernel_trace_input,
                kernel_device,
                source_budget,
                presentation,
                report_timezone.as_deref(),
            ),
        }
        .map_err(HistoryFindingsError::TimelineCorrupt)?;
        Some(
            bh_output::history_timeline::build_history_timeline_view_with_context(
                &lines,
                &source_id,
                report_version,
                &timeline_ctx,
            ),
        )
    } else {
        None
    };
    if let Some(data) = timeline.as_ref().and_then(|t| t.bh_report_data.as_ref()) {
        view.history_summaries = Some(
            data.history
                .summaries
                .iter()
                .map(|summary| summary.overview.clone())
                .collect(),
        );
    }
    Ok(HistoryFindingsDerived {
        report,
        view,
        timeline,
        skipped_lines,
        clear_boundaries: clear_times_us.len(),
        overflow_stopped: overflow_time_us.is_some(),
        history_records: envelope.records,
        clear_times_us,
        overflow_time_us,
        lock_facts,
        raw_text: text,
        report_version,
    })
}

/// P78／D3：呈现面（export html／ai-context）派生／身份失败统一出口 —— 固定 stderr
/// 行＋登记码（输入/身份 2、版本门 3、序列化 5），stdout 恒空、零部分产物。
fn history_presentation_error_exit(e: &HistoryFindingsError) -> ExitCode {
    let code = match e {
        HistoryFindingsError::Engine(e) => error_object(e).0,
        HistoryFindingsError::Events(e) => match e.kind {
            bh_history_events::ErrorKind::UnsupportedVersion => 3,
            bh_history_events::ErrorKind::InputCorrupt => 2,
        },
        HistoryFindingsError::Serialize(_) => 5,
        HistoryFindingsError::TimelineCorrupt(_) => 2,
    };
    eprintln!("{}", bh_output::B2_STATE_ERROR);
    ExitCode::from(code)
}

/// P78：B2 呈现身份失败识别（view 层 InputCorrupt 前缀；job-pairs 身份错误不受影响）。
fn is_history_identity_error(e: &bh_output::OutputError) -> bool {
    bh_output::is_history_findings_identity_error(e)
}

/// `history-findings`：P63/B2 findings 规则消费 history 投影（独立加性车道）。
///
/// stdout 仅 findings/v1 JSON（schema 复用零改动；Bl 时序两规则＋B2 四规则，D2=B AOSP 语义
/// 重建＋证据门）；不入共享 derive_findings/seal（既有 findings 车道零漂移）；
/// stderr＝结构化摘要（history-records 先例）。错误出口复用登记码（零新码）：
/// 版本门 35..=36 外→UNSUPPORTED_VERSION exit 3；输入损坏→exit 2；序列化→5。
fn cmd_history_findings(args: &[String]) -> Result<ExitCode, String> {
    let budget_args = extract_budget_args(args)?;
    let args = budget_args.args.as_slice();
    let mut input: Option<PathBuf> = None;
    let mut rules_config: Option<PathBuf> = None;
    let mut max_findings = bh_output::MAX_FINDINGS;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("--input 缺少值\n{}", usage()))?;
                if input.replace(PathBuf::from(v)).is_some() {
                    return Err(format!("history-findings 只接受一个输入\n{}", usage()));
                }
            }
            "--rules-config" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("--rules-config 缺少值\n{}", usage()))?;
                if rules_config.replace(PathBuf::from(v)).is_some() {
                    return Err(format!("重复的 --rules-config\n{}", usage()));
                }
            }
            "--max-findings" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("--max-findings 缺少值\n{}", usage()))?;
                max_findings = match v
                    .parse::<usize>()
                    .ok()
                    .filter(|n| (1..=bh_output::MAX_FINDINGS_LIMIT).contains(n))
                {
                    Some(n) => n,
                    None => {
                        return Ok(output_error_exit(&output_usage_error(format!(
                            "--max-findings 需要 1..={} 的整数",
                            bh_output::MAX_FINDINGS_LIMIT
                        ))));
                    }
                };
            }
            other if !other.starts_with('-') => {
                if input.replace(PathBuf::from(other)).is_some() {
                    return Err(format!("history-findings 只接受一个输入\n{}", usage()));
                }
            }
            other => return Err(format!("未知选项 {other:?}\n{}", usage())),
        }
        i += 1;
    }
    let input = input.ok_or_else(|| format!("history-findings 需要 --input\n{}", usage()))?;
    let config = match load_rule_config(rules_config.as_deref()) {
        Ok(config) => config.unwrap_or_default(),
        Err(e) => return Ok(output_error_exit(&e)),
    };
    let config = match config.history() {
        Ok(config) => config,
        Err(e) => return Ok(output_error_exit(&bh_output::OutputError::Usage(e))),
    };
    let derived = match derive_history_findings_view_with_limit(
        &input,
        &config,
        &budget_args.budget,
        max_findings,
    ) {
        Ok(v) => v,
        Err(e) => return Ok(history_findings_error_exit(&e)),
    };
    let report = &derived.report;
    let mut per_rule: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    for f in &report.findings {
        *per_rule.entry(f.rule_id.as_str()).or_insert(0) += 1;
    }
    let summary = serde_json::json!({
        "findings_face": "findings/v1",
        "history_face": "history-events/v1",
        "max_findings": max_findings,
        "report_version": derived.view.report_version,
        "records": report.case.record_count,
        "matched": report.matched_count,
        "emitted": report.emitted_count,
        "findings": report.findings.len(),
        "skipped": report.skipped.len(),
        "truncated": report.truncated,
        // P2-6① 加性别名：区分「输出条数截断」与「扫描因 OVERFLOW 中止」。
        "output_truncated": report.truncated,
        "evidence_gate_skipped_history_lines": derived.skipped_lines,
        "clear_boundaries": derived.clear_boundaries,
        "overflow_stopped": derived.overflow_stopped,
        "scan_stopped": derived.overflow_time_us.is_some(),
        "per_rule": per_rule,
    });
    eprintln!("{}", serde_json::to_string_pretty(&summary).unwrap());
    match serde_json::to_string_pretty(report) {
        Ok(json) => {
            println!("{json}");
            Ok(ExitCode::from(0))
        }
        Err(e) => {
            eprintln!("{}", internal_error_object(e.to_string()));
            Ok(ExitCode::from(5))
        }
    }
}

/// history-findings 车道错误出口（既有 JSON 错误对象口径；零新码）。
fn history_findings_error_exit(e: &HistoryFindingsError) -> ExitCode {
    match e {
        HistoryFindingsError::Engine(e) => {
            let (exit, obj) = error_object(e);
            eprintln!("{}", serde_json::to_string(&obj).unwrap());
            ExitCode::from(exit)
        }
        HistoryFindingsError::Events(e) => history_error_exit(e),
        HistoryFindingsError::Serialize(detail) => {
            eprintln!("{}", internal_error_object(detail));
            ExitCode::from(5)
        }
        HistoryFindingsError::TimelineCorrupt(detail) => {
            eprintln!("{detail}");
            ExitCode::from(2)
        }
    }
}

/// history 面错误→既有注册出口（零新码；P61/P62 共用）。
fn history_error_exit(e: &bh_history_events::HistoryEventsError) -> ExitCode {
    match e.kind {
        bh_history_events::ErrorKind::UnsupportedVersion => {
            let ce = bh_engine::CompareError::UnsupportedVersion {
                detail: e.detail.clone(),
            };
            let (exit, obj) = compare_error_object(&ce);
            eprintln!("{}", serde_json::to_string(&obj).unwrap());
            ExitCode::from(exit)
        }
        bh_history_events::ErrorKind::InputCorrupt => {
            output_error_exit(&bh_output::OutputError::InputCorrupt(e.detail.clone()))
        }
    }
}

/// 输入读取（TXT/ZIP/裸 checkin；extract-records 同口径：ZIP 取主条目内容，
/// source_id＝主报告内容域分离哈希，不取容器哈希）。裸 checkin 回退＝
/// extract_from_text 先例（无 dumpstate 头整文件按 history 段消费）。
/// 返回 (报告文本, source_id 域分离哈希, 内容 SHA-256 hex＝envelope_id 口径)。
fn read_history_input_with_budget(
    input: &Path,
    budget: &bh_source::SourceBudget,
) -> Result<(String, String, String, Option<String>), bh_engine::EngineError> {
    let main = bh_source::read_history_entry_bytes(input, budget)
        .map_err(bh_engine::EngineError::Source)?;
    let body = main.bytes;
    let sha = main.sha256;
    let source_id = bh_provenance::source::source_id_from_content(&sha).to_hex();
    let content_sha: String = sha.iter().map(|b| format!("{b:02x}")).collect();
    Ok((
        String::from_utf8_lossy(&body).into_owned(),
        source_id,
        content_sha,
        main.meta.timezone,
    ))
}

fn manifest_envelope_id(case: &std::path::Path) -> String {
    let manifest: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(case.join("manifest.json")).unwrap_or_default(),
    )
    .unwrap_or(serde_json::Value::Null);
    manifest["records_sha256"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

// ─────────────────────────────────────────────────────────────────────────────
// Go `(*ActivitySummary).Print` 移植（冻结树 parseutils.go:1354-1555）。
// 逐行对照 Go：`fmt.Fprintln` 在操作数间加单空格再换行（stdlib fmt/print.go），
// `fmt.Fprintf` 按格式串原样输出。时长字段 Rust 侧为毫秒（Go 为纳秒
// `time.Duration`），按 `Duration.String()`（time.go `format`）与
// `Seconds()/Hours()` 的 sec/nsec 拆分语义换算；时刻按 `time.Time.String()`
// （"2006-01-02 15:04:05.999999999 -0700 MST"）本地时区语义输出。
// `printDuration` 的 map 迭代序不定，golden 归一化会排序该块（compare-history.py）。
// ─────────────────────────────────────────────────────────────────────────────

fn summary_print(out: &mut String, s: &bh_history::ActivitySummary) {
    use std::fmt::Write as _;

    let dur_ms = s.end_time_ms - s.start_time_ms;
    if dur_ms == 0 {
        eprintln!("Error! Invalid duration equals 0 !");
    }
    let hours = duration_hours_ms(dur_ms);
    let _ = writeln!(
        out,
        "Summary Period: ( {} - {} )  : {}  -  {}",
        s.start_time_ms,
        s.end_time_ms,
        go_time_string_ms(s.start_time_ms),
        go_time_string_ms(s.end_time_ms)
    );
    // PP:1307-1308 `Date`＝StartTimeMs 的本地日期（fmt %d-%02d-%02d）。
    let _ = writeln!(out, "Date:  {}", go_local_date_ms(s.start_time_ms));
    let _ = writeln!(out, "Reason: {}", s.reason);
    let _ = writeln!(
        out,
        "Total Summary Duration  {}",
        duration_string_ms(dur_ms)
    );
    let _ = writeln!(
        out,
        "BatteryLevel Drop  {} -> {} = {}",
        s.initial_battery_level,
        s.final_battery_level,
        s.initial_battery_level - s.final_battery_level
    );
    let level_drop_per_hour = (s.initial_battery_level - s.final_battery_level) as f64 / hours;
    let _ = writeln!(
        out,
        "Drop rate per hour : {:.2} pct/hr",
        level_drop_per_hour
    );
    let _ = writeln!(out);

    dist_line(out, "ScreenOn: ", &s.screen_on_summary, hours);
    dist_line(out, "CPURunning: ", &s.cpu_running_summary, hours);
    dist_line(out, "RadioOn: ", &s.mobile_radio_on_summary, hours);
    dist_line(out, "PhoneCall", &s.phone_call_summary, hours);
    dist_line(out, "GpsOn", &s.gps_on_summary, hours);
    dist_line(out, "WifiFullLock", &s.wifi_full_lock_summary, hours);
    dist_line(out, "WifiScan", &s.wifi_scan_summary, hours);
    dist_line(out, "WifiMulticastOn", &s.wifi_multicast_on_summary, hours);
    dist_line(out, "WifiOn: ", &s.wifi_on_summary, hours);
    dist_line(out, "WifiRadio", &s.wifi_radio_summary, hours);
    dist_line(out, "WifiRunning", &s.wifi_running_summary, hours);
    dist_line(out, "PhoneScan", &s.phone_scan_summary, hours);
    dist_line(out, "BLEScan", &s.ble_scan_summary, hours);
    dist_line(out, "SensorOn", &s.sensor_on_summary, hours);
    dist_line(out, "PluggedIn:", &s.plugged_in_summary, hours);
    dist_line(out, "AudioOn:", &s.audio_on_summary, hours);
    dist_line(out, "CameraOn:", &s.camera_on_summary, hours);
    dist_line(out, "FlashlightOn:", &s.flashlight_on_summary, hours);
    dist_line(out, "VideoOn:", &s.video_on_summary, hours);
    dist_line(out, "ChargingOn:", &s.charging_on_summary, hours);

    print_map(out, "IdleMode", &s.idle_mode_summary, hours);
    print_map(
        out,
        "DataConnectionSummary",
        &s.data_connection_summary,
        hours,
    );
    print_map(out, "ConnectivitySummary", &s.connectivity_summary, hours);
    print_map(out, "WakeLockSummary", &s.wake_lock_summary, hours);
    print_map(
        out,
        "WakeLockDetailedSummary",
        &s.wake_lock_detailed_summary,
        hours,
    );
    print_map(
        out,
        "TopApplicationSummary",
        &s.top_application_summary,
        hours,
    );
    print_map(out, "PerAppSyncSummary", &s.per_app_sync_summary, hours);
    let _ = writeln!(
        out,
        "TotalSyncTime: {}, TotalSyncNum: {}",
        duration_string_ms(s.total_sync_summary.total_duration),
        s.total_sync_summary.num
    );
    print_map(out, "WakeupReasonSummary", &s.wakeup_reason_summary, hours);
    print_map(
        out,
        "ForegroundProcessSummary",
        &s.foreground_process_summary,
        hours,
    );
    print_map(out, "HealthSummary", &s.health_summary, hours);
    print_map(out, "PlugTypeSummary", &s.plug_type_summary, hours);
    print_map(
        out,
        "ChargingStatusSummary",
        &s.charging_status_summary,
        hours,
    );
    print_map(out, "PhoneStateSummary", &s.phone_state_summary, hours);
    print_map(
        out,
        "ActiveProcessSummary",
        &s.active_process_summary,
        hours,
    );
    print_map(out, "LongWakelockSummary", &s.long_wakelock_summary, hours);
    print_map(out, "ScheduledJobSummary", &s.scheduled_job_summary, hours);
    print_map(out, "TmpWhiteListSummary", &s.tmp_whitelist_summary, hours);
    print_map(out, "WifiSupplSummary", &s.wifi_suppl_summary, hours);
    print_map(
        out,
        "PhoneSignalStrengthSummary",
        &s.phone_signal_strength_summary,
        hours,
    );
    print_map(
        out,
        "WifiSignalStrengthSummary",
        &s.wifi_signal_strength_summary,
        hours,
    );
    print_map(out, "AlarmSummary", &s.alarm_summary, hours);

    print_dcpu_slice(out, "DcpuStatsSummary", &s.dcpu_stats_summary);
    print_duration(out, "DcpuOverallSummary", &s.dcpu_overall_summary);
    print_dpst_slice(out, "DpstStatsSummary", &s.dpst_stats_summary);
    print_duration(out, "DpstOverallSummary", &s.dpst_overall_summary);
    print_power_states(out, &s.power_state_summary);

    let _ = writeln!(out);
}

/// Go `Dist.print`（PP:1472-1474）＋`%30s` 标签行（PP:1377-1435）。
fn dist_line(out: &mut String, label: &str, d: &bh_history::Dist, hours: f64) {
    use std::fmt::Write as _;
    let _ = write!(out, "{label:>30}");
    dist_print(out, d, hours);
}

fn dist_print(out: &mut String, d: &bh_history::Dist, hours: f64) {
    use std::fmt::Write as _;
    let rate1 = f64::from(d.num) / hours;
    let rate2 = duration_seconds_ms(d.total_duration) / hours;
    let _ = writeln!(
        out,
        "=> Rate (per hr): ({:5.2} , {:10.2} secs)\t Total: ({:5}, {:>20}, {:>20})",
        rate1,
        rate2,
        d.num,
        duration_string_ms(d.total_duration),
        duration_string_ms(d.max_duration)
    );
}

/// Go `printMap`（PP:1476-1496）：`sort.Reverse(SortByTimeAndCount)`＝(TotalDuration,
/// Num) 降序（PP:1119-1130；Go sort 不稳定，平局随 map 序，本批 golden 无平局）。
fn print_map(
    out: &mut String,
    name: &str,
    m: &std::collections::HashMap<String, bh_history::Dist>,
    hours: f64,
) {
    use std::fmt::Write as _;
    if m.is_empty() {
        return;
    }
    let mut stats: Vec<(&String, &bh_history::Dist)> = m.iter().collect();
    stats.sort_by(|a, b| {
        b.1.total_duration
            .cmp(&a.1.total_duration)
            .then_with(|| b.1.num.cmp(&a.1.num))
    });
    let _ = write!(out, "{name} \n---------------------\n");
    for (key, st) in stats {
        if st.total_duration > 0 {
            let rate1 = f64::from(st.num) / hours;
            let rate2 = duration_seconds_ms(st.total_duration) / hours;
            let _ = writeln!(
                out,
                "{key:>85} => Rate (per hr): ({:5.2} , {:10.2} secs)\tTotal: ({:5}, {:>20}, {:>20})",
                rate1,
                rate2,
                st.num,
                duration_string_ms(st.total_duration),
                duration_string_ms(st.max_duration)
            );
        }
    }
    let _ = writeln!(out);
}

/// Go `printDuration`（PP:1525-1535）：map 迭代序不定，golden 归一化排序该块。
fn print_duration(out: &mut String, name: &str, m: &std::collections::HashMap<String, i64>) {
    use std::fmt::Write as _;
    if m.is_empty() {
        return;
    }
    let _ = write!(out, "{name} \n--------------------------\n");
    for (key, v) in m {
        let _ = writeln!(
            out,
            "\t Name: {key:>10}\t Duration: {:>20}\t",
            duration_string_ms(*v)
        );
    }
    let _ = writeln!(out);
}

/// Go `printDcpuSlice`（PP:1498-1511）。
fn print_dcpu_slice(out: &mut String, name: &str, slice: &[bh_history::Dcpu]) {
    use std::fmt::Write as _;
    if slice.is_empty() {
        return;
    }
    let _ = write!(out, "{name} \n--------------------------\n");
    for s in slice {
        let _ = writeln!(
            out,
            "=> BatteryLevel: {}\t Duration: {:>20}\t UserTime: {:>10}\t SystemTime: {:>10}",
            s.battery_level,
            duration_string_ms(s.duration),
            duration_string_ms(s.user_time),
            duration_string_ms(s.system_time)
        );
        for (i, c) in s.cpu_utilizers.iter().enumerate() {
            let _ = writeln!(
                out,
                "\t App:{}\t AppCpuUID:{:>20}\t AppCpuUserTime:{:>10}\t AppCpuSystemTime: {:>10}",
                i + 1,
                c.uid,
                duration_string_ms(c.user_time),
                duration_string_ms(c.system_time)
            );
        }
    }
    let _ = writeln!(out);
}

/// Go `printDpstSlice`（PP:1513-1523）。
fn print_dpst_slice(out: &mut String, name: &str, slice: &[bh_history::Dpst]) {
    use std::fmt::Write as _;
    if slice.is_empty() {
        return;
    }
    let _ = write!(out, "{name} \n--------------------------\n");
    for s in slice {
        let _ = writeln!(
            out,
            "=> BatteryLevel: {}\t Duration: {:>20}\t StatUserTime: {:>10}\t StatSystemTime: {:>10}\t StatIOWaitTime: {:>10}\t StatIrqTime: {:>10}\t StatSoftIrqTime: {:>10}\t StatIdlTime: {:>10}",
            s.battery_level,
            duration_string_ms(s.duration),
            duration_string_ms(s.stat_user_time),
            duration_string_ms(s.stat_system_time),
            duration_string_ms(s.stat_io_wait_time),
            duration_string_ms(s.stat_irq_time),
            duration_string_ms(s.stat_soft_irq_time),
            duration_string_ms(s.stat_idl_time)
        );
    }
    let _ = writeln!(out);
}

/// Go `printPowerStates`（PP:1537-1555）。
fn print_power_states(out: &mut String, states: &[bh_history::PowerState]) {
    use std::fmt::Write as _;
    if states.is_empty() {
        return;
    }
    let _ = write!(out, "Low power states \n--------------------------\n");
    let mut bl: i64 = -1;
    for ps in states {
        if bl != ps.battery_level {
            bl = ps.battery_level;
            let _ = writeln!(out, "=> Battery level: {bl}");
        }
        let _ = writeln!(
            out,
            "    ({}) {:<15} ==>\tDuration: {:>20}\t Count: {}",
            ps.level,
            ps.name,
            duration_string_ms(ps.time),
            ps.count
        );
        for v in &ps.voters {
            let _ = writeln!(
                out,
                "          {:<13} -->\tDuration: {:>20}\t Count: {}",
                v.name,
                duration_string_ms(v.time),
                v.count
            );
        }
    }
    let _ = writeln!(out);
}

// ─────────────────────────────────────────────────────────────────────────────
// Go `time.Duration.String()`／`Seconds()`／`Hours()` 移植（Go time/time.go）。
// Rust 输入为毫秒；Go 侧 ns＝ms×1e6 后同一十进制算法。
// ─────────────────────────────────────────────────────────────────────────────

fn duration_string_ms(ms: i64) -> String {
    if ms == 0 {
        return "0s".to_string();
    }
    let neg = ms < 0;
    let u = ms.unsigned_abs() * 1_000_000u64;
    let mut s = if u < 1_000_000_000 {
        let (prec, unit) = if u < 1_000 {
            (0u32, "n")
        } else if u < 1_000_000 {
            (3, "µ")
        } else {
            (6, "m")
        };
        let (frac, int_part) = fmt_frac(u, prec);
        format!("{int_part}{frac}{unit}s")
    } else {
        let (frac, mut v) = fmt_frac(u, 9);
        let secs = v % 60;
        v /= 60;
        let mut head = String::new();
        if v > 0 {
            let mins = v % 60;
            v /= 60;
            if v > 0 {
                head.push_str(&v.to_string());
                head.push('h');
            }
            head.push_str(&mins.to_string());
            head.push('m');
        }
        head.push_str(&secs.to_string());
        head.push_str(&frac);
        head.push('s');
        head
    };
    if neg {
        s.insert(0, '-');
    }
    s
}

/// Go `fmtFrac`（time.go:1034-1054）：取 v 的低 prec 位为小数、去尾零；返回 v/10^prec。
fn fmt_frac(v: u64, prec: u32) -> (String, u64) {
    let mut digs = Vec::with_capacity(prec as usize);
    let mut x = v;
    for _ in 0..prec {
        digs.push(b'0' + (x % 10) as u8);
        x /= 10;
    }
    digs.reverse();
    while digs.last() == Some(&b'0') {
        digs.pop();
    }
    let frac = if digs.is_empty() {
        String::new()
    } else {
        format!(".{}", String::from_utf8(digs).unwrap())
    };
    (frac, x)
}

/// Go `Duration.Seconds`（time.go）：sec＋nsec/1e9。
fn duration_seconds_ms(ms: i64) -> f64 {
    let sec = ms / 1_000;
    let nsec = (ms % 1_000) * 1_000_000;
    sec as f64 + nsec as f64 / 1e9
}

/// Go `Duration.Hours`（time.go）：hour＋nsec/(3600e9)。
fn duration_hours_ms(ms: i64) -> f64 {
    let hour = ms / 3_600_000;
    let nsec = (ms % 3_600_000) * 1_000_000;
    hour as f64 + nsec as f64 / (60.0 * 60.0 * 1e9)
}

// ─────────────────────────────────────────────────────────────────────────────
// Go `time.Time.String()` 本地时区语义移植（Go time/zoneinfo_windows.go：
// `initLocalFromTZI` 由 GetTimeZoneInformation 建区表，`abbrev` 取
// extractCAPS(区名) 的兜底路径）。tzdata abbrs 表未移植：对
// "China Standard Time" 等英文区名 extractCAPS 与 Go 结果一致（CST），
// 数字缩写区名（如 "-05"）属登记偏差。
// ─────────────────────────────────────────────────────────────────────────────

#[repr(C)]
#[derive(Default)]
struct TzSystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[repr(C)]
struct TzInformation {
    bias: i32,
    standard_name: [u16; 32],
    standard_date: TzSystemTime,
    standard_bias: i32,
    daylight_name: [u16; 32],
    daylight_date: TzSystemTime,
    daylight_bias: i32,
    /// `GetDynamicTimeZoneInformation` 追加字段：注册表时区键名（英文、不随 UI 语言变化）。
    time_zone_key_name: [u16; 128],
    dynamic_daylight_time_disabled: i32,
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetDynamicTimeZoneInformation(tzi: *mut TzInformation) -> u32;
}

struct LocalZone {
    /// (offset 秒（本地−UTC），缩写)；nzone==2 时第二槽为夏令时区。
    zones: [(i32, String); 2],
    nzone: usize,
    /// (UTC 秒, 区索引) 升序；仅 nzone==2 时非空。
    trans: Vec<(i64, usize)>,
}

fn local_zone() -> &'static LocalZone {
    static Z: std::sync::OnceLock<LocalZone> = std::sync::OnceLock::new();
    Z.get_or_init(build_local_zone)
}

#[cfg(windows)]
fn build_local_zone() -> LocalZone {
    let mut tzi = TzInformation {
        bias: 0,
        standard_name: [0; 32],
        standard_date: TzSystemTime::default(),
        standard_bias: 0,
        daylight_name: [0; 32],
        daylight_date: TzSystemTime::default(),
        daylight_bias: 0,
        time_zone_key_name: [0; 128],
        dynamic_daylight_time_disabled: 0,
    };
    let rc = unsafe { GetDynamicTimeZoneInformation(&mut tzi) };
    if rc == 0xFFFF_FFFF {
        return LocalZone {
            zones: [(0, "UTC".to_string()), (0, String::new())],
            nzone: 1,
            trans: Vec::new(),
        };
    }
    // Go abbrev：abbrs 表（键＝英文区名）→ toEnglishName → extractCAPS 兜底
    // （zoneinfo_windows.go:88-106）。此处用 extractCAPS(Windows 区名)；
    // UI 语言本地化导致区名无大写字母时退到注册表键名（英文稳定，
    // 等价 toEnglishName 的命中面）。数字缩写区名（如 "-05"）属登记偏差。
    let key_name = u16_str(&tzi.time_zone_key_name);
    let std_abbrev = non_empty_caps(&u16_str(&tzi.standard_name), &key_name);
    let dst_abbrev = non_empty_caps(&u16_str(&tzi.daylight_name), &key_name);
    if tzi.standard_date.month == 0 {
        // Go initLocalFromTZI 无夏令时分支：std.offset = -Bias*60。
        return LocalZone {
            zones: [(-tzi.bias * 60, std_abbrev), (0, String::new())],
            nzone: 1,
            trans: Vec::new(),
        };
    }
    // Go initLocalFromTZI 两区分支：std.offset = -(Bias+StandardBias)*60，
    // dst.offset = -(Bias+DaylightBias)*60；pseudoUnix 建 200 年过渡表。
    let std_offset = -((tzi.bias + tzi.standard_bias) * 60);
    let dst_offset = -((tzi.bias + tzi.daylight_bias) * 60);
    let (mut d0, mut d1) = (tzi.standard_date, tzi.daylight_date);
    let (mut i0, mut i1) = (0usize, 1usize);
    if d0.month > d1.month {
        std::mem::swap(&mut d0, &mut d1);
        std::mem::swap(&mut i0, &mut i1);
    }
    let year = {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        civil_from_unix_secs(now).0
    };
    let mut trans = Vec::with_capacity(400);
    for y in year - 100..year + 100 {
        trans.push((
            pseudo_unix(y, &d0) - i64::from(zones_offset_of(std_offset, dst_offset, i1)),
            i0,
        ));
        trans.push((
            pseudo_unix(y, &d1) - i64::from(zones_offset_of(std_offset, dst_offset, i0)),
            i1,
        ));
    }
    LocalZone {
        zones: [(std_offset, std_abbrev), (dst_offset, dst_abbrev)],
        nzone: 2,
        trans,
    }
}

#[cfg(not(windows))]
fn build_local_zone() -> LocalZone {
    LocalZone {
        zones: [(0, "UTC".to_string()), (0, String::new())],
        nzone: 1,
        trans: Vec::new(),
    }
}

fn zones_offset_of(std_offset: i32, dst_offset: i32, idx: usize) -> i32 {
    if idx == 0 {
        std_offset
    } else {
        dst_offset
    }
}

/// Go `pseudoUnix`（zoneinfo_windows.go:110-135）：月内第 n 个周几（5=最后一个）
/// 的本地墙钟对应的 UTC 秒。
fn pseudo_unix(year: i64, d: &TzSystemTime) -> i64 {
    let base = days_from_civil(year, d.month as u32, 1) * 86_400
        + i64::from(d.hour) * 3_600
        + i64::from(d.minute) * 60
        + i64::from(d.second);
    let weekday = (days_from_civil(year, d.month as u32, 1) + 4).rem_euclid(7);
    let mut i = i64::from(d.day_of_week) - weekday;
    if i < 0 {
        i += 7;
    }
    let mut day = 1 + i;
    if d.day <= 4 {
        day += i64::from(d.day - 1) * 7;
    } else {
        day += 4 * 7;
        if day > i64::from(days_in_month(year, d.month as u32)) {
            day -= 7;
        }
    }
    base + (day - 1) * 86_400
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        _ => 30,
    }
}

fn extract_caps(desc: &str) -> String {
    desc.chars().filter(|c| c.is_ascii_uppercase()).collect()
}

fn u16_str(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

/// extractCAPS(区名) 为空（本地化名）时退用注册表键名的 extractCAPS。
fn non_empty_caps(primary: &str, fallback_name: &str) -> String {
    let a = extract_caps(primary);
    if a.is_empty() {
        extract_caps(fallback_name)
    } else {
        a
    }
}

fn local_zone_at(ms: i64) -> (i32, &'static str) {
    let z = local_zone();
    if z.nzone == 1 {
        return (z.zones[0].0, &z.zones[0].1);
    }
    let t = ms / 1_000;
    let mut idx = 0usize;
    for (when, i) in &z.trans {
        if *when <= t {
            idx = *i;
        } else {
            break;
        }
    }
    (z.zones[idx].0, &z.zones[idx].1)
}

/// Go `time.Time.String()`（"2006-01-02 15:04:05.999999999 -0700 MST"）。
fn go_time_string_ms(ms: i64) -> String {
    let (offset, abbrev) = local_zone_at(ms);
    let (y, mo, d, h, mi, s) = civil_from_unix_secs(ms / 1_000 + i64::from(offset));
    let mut frac = String::new();
    let milli = ms.rem_euclid(1_000);
    if milli != 0 {
        let mut digs = format!("{milli:03}");
        while digs.ends_with('0') {
            digs.pop();
        }
        frac.push('.');
        frac.push_str(&digs);
    }
    let sign = if offset < 0 { '-' } else { '+' };
    let a = offset.abs();
    format!(
        "{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}{frac} {sign}{:02}{:02} {abbrev}",
        a / 3_600,
        (a % 3_600) / 60
    )
}

/// PP:1307-1308 `Date`＝`%d-%02d-%02d` 的本地日期。
fn go_local_date_ms(ms: i64) -> String {
    let (offset, _) = local_zone_at(ms);
    let (y, mo, d, _, _, _) = civil_from_unix_secs(ms / 1_000 + i64::from(offset));
    format!("{y:04}-{mo:02}-{d:02}")
}

fn civil_from_unix_secs(secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, mo, d) = civil_from_days(days);
    (
        y,
        mo,
        d,
        (rem / 3_600) as u32,
        ((rem % 3_600) / 60) as u32,
        (rem % 60) as u32,
    )
}

/// 1970-01-01 起天数 → 公历（Howard Hinnant 算法）。
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 公历 → 1970-01-01 起天数。
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if m > 2 { m - 3 } else { m + 9 } as u64;
    let doy = (153 * mp + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

// ---------------------------------------------------------------------------
// v2 增强报告 CLI 编排（--ui-v2 / --insights-input / 可重复 --power-snapshot）
// ---------------------------------------------------------------------------

struct V2ExportFlags {
    ui_v2: bool,
    open: bool,
    insights_input: Option<PathBuf>,
    power_snapshots: Vec<PathBuf>,
    display_timezone: Option<String>,
    rest_args: Vec<String>,
}

struct DedicatedExportInputs {
    job_pairs: Option<PathBuf>,
    history: Option<PathBuf>,
    pm: Option<PathBuf>,
    kt: Option<PathBuf>,
    kdev: Option<String>,
    jbc: Option<PathBuf>,
    ctf: Option<PathBuf>,
    gcf: Option<PathBuf>,
    awl: Option<PathBuf>,
    fgs: Option<PathBuf>,
    wmct: Option<PathBuf>,
    suspend_chain: Option<PathBuf>,
    connectivity: Option<PathBuf>,
}

fn extract_v2_export_flags(args: &[String]) -> Result<V2ExportFlags, bh_output::OutputError> {
    let mut ui_v2 = false;
    let mut open = false;
    let mut insights_input: Option<PathBuf> = None;
    let mut power_snapshots: Vec<PathBuf> = Vec::new();
    let mut display_timezone: Option<String> = None;
    let mut rest = Vec::with_capacity(args.len());
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--ui-v2" => {
                if ui_v2 {
                    return Err(output_usage_error("重复的 --ui-v2"));
                }
                ui_v2 = true;
                i += 1;
            }
            "--open" => {
                if open {
                    return Err(output_usage_error("重复的 --open"));
                }
                open = true;
                i += 1;
            }
            "--insights-input" => {
                if insights_input.is_some() {
                    return Err(output_usage_error("重复的 --insights-input"));
                }
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| output_usage_error("--insights-input 缺少值"))?;
                if v.is_empty() {
                    return Err(output_usage_error("--insights-input 不得为空"));
                }
                insights_input = Some(PathBuf::from(v));
                i += 2;
            }
            "--power-snapshot" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| output_usage_error("--power-snapshot 缺少值"))?;
                if v.is_empty() {
                    return Err(output_usage_error("--power-snapshot 不得为空"));
                }
                power_snapshots.push(PathBuf::from(v));
                i += 2;
            }
            "--display-timezone" => {
                if display_timezone.is_some() {
                    return Err(output_usage_error("重复的 --display-timezone"));
                }
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| output_usage_error("--display-timezone 缺少值"))?;
                v.parse::<chrono_tz::Tz>()
                    .map_err(|_| output_usage_error(format!("未知 IANA 展示时区 {v:?}")))?;
                display_timezone = Some(v.clone());
                i += 2;
            }
            _ => {
                rest.push(args[i].clone());
                i += 1;
            }
        }
    }
    Ok(V2ExportFlags {
        ui_v2,
        open,
        insights_input,
        power_snapshots,
        display_timezone,
        rest_args: rest,
    })
}

fn pick_auto_panel<T, F>(
    label: &str,
    res: Result<T, bh_output::OutputError>,
    record_total: F,
    notes: &mut Vec<(String, String)>,
) -> Option<T>
where
    F: Fn(&T) -> u64,
{
    match res {
        Ok(v) => {
            if record_total(&v) == 0 {
                notes.push((
                    label.to_string(),
                    "输入中无该类记录（record_total=0），v2 自动模式隐藏空页签".to_string(),
                ));
                None
            } else {
                Some(v)
            }
        }
        Err(e) => {
            notes.push((
                label.to_string(),
                format!(
                    "自动模式面板构建跳过（{}），不影响报告其它部分",
                    e.message()
                ),
            ));
            None
        }
    }
}

fn checkin_meta_source_hex(records: &[bh_record::StandardRecord]) -> Option<String> {
    records
        .iter()
        .find(|r| r.order_key.metric_name == "checkin.meta")
        .map(|r| r.order_key.source_id.to_hex())
}

enum V2ExportFailure {
    Output(bh_output::OutputError),
    History(HistoryFindingsError),
    Reported(ExitCode),
    HistoryIdentity(bh_output::OutputError),
}

fn run_v2_export_html(
    case: PathBuf,
    out_dir: PathBuf,
    v2f: &V2ExportFlags,
    d: DedicatedExportInputs,
    source_budget: &bh_engine::SourceBudget,
) -> Result<ExitCode, String> {
    match run_v2_export_html_inner(&case, &out_dir, v2f, &d, source_budget, &mut Vec::new()) {
        Ok(manifest) => Ok(print_m19(&manifest)),
        Err(V2ExportFailure::Output(e)) => Ok(output_error_exit(&e)),
        Err(V2ExportFailure::History(e)) => Ok(history_presentation_error_exit(&e)),
        Err(V2ExportFailure::Reported(code)) => Ok(code),
        Err(V2ExportFailure::HistoryIdentity(e)) => Ok(output_error_exit(&e)),
    }
}

#[allow(clippy::too_many_lines)]
fn run_v2_export_html_inner(
    case: &Path,
    out_dir: &Path,
    v2f: &V2ExportFlags,
    d: &DedicatedExportInputs,
    source_budget: &bh_engine::SourceBudget,
    export_notes: &mut Vec<String>,
) -> Result<bh_output::ExportManifest, V2ExportFailure> {
    if d.kt.is_some() != d.kdev.is_some() {
        return Err(V2ExportFailure::Output(output_usage_error(
            "--kernel-trace-input 与 --kernel-device 必须同时提供",
        )));
    }
    if (d.pm.is_some() || d.kt.is_some()) && d.history.is_none() {
        return Err(V2ExportFailure::Output(output_usage_error(
            "Power Monitor / Kernel Trace 合并导出需要 --history-input",
        )));
    }

    // 多快照显式 --power-snapshot 先验门（写盘前、创建目录前 fail-closed）
    if !v2f.power_snapshots.is_empty() && v2f.power_snapshots.len() < 2 {
        return Err(V2ExportFailure::Output(bh_output::OutputError::InputCorrupt(
            "export --power-snapshot requires at least 2 snapshots (N>=2) for multi-snapshot mAh delta".to_string(),
        )));
    }
    let power_window_report: Option<bh_output::PowerWindowReport> =
        if !v2f.power_snapshots.is_empty() {
            match prepare_power_window_report_checked(
                &v2f.power_snapshots,
                bh_output::POWER_WINDOW_TOP_DEFAULT,
                source_budget,
            ) {
                Ok(r) => Some(r),
                Err(code) => return Err(V2ExportFailure::Reported(code)),
            }
        } else {
            None
        };

    let pure_auto = d.jbc.is_none()
        && d.ctf.is_none()
        && d.gcf.is_none()
        && d.awl.is_none()
        && d.fgs.is_none()
        && d.wmct.is_none()
        && (d.job_pairs.is_none() || (d.history.is_none() && v2f.insights_input.is_none()));

    let main_in: Option<PathBuf> = v2f
        .insights_input
        .clone()
        .or_else(|| d.history.clone())
        .or_else(|| d.job_pairs.clone())
        .or_else(|| v2f.power_snapshots.first().cloned());

    let mut panel_notes: Vec<(String, String)> = Vec::new();
    let mut job_pairs_view: Option<bh_output::JobPairsView> = None;
    let mut jbc_diag: Option<bh_output::JbcDiagnostics> = None;
    let mut ctf_view: Option<bh_output::CtfCpuFrequencyView> = None;
    let mut gcf_view: Option<bh_output::GcfCpuFrequencyView> = None;
    let mut awl_view: Option<bh_output::AggregatedWakelockView> = None;
    let mut fgs_view: Option<bh_output::FgsWmctView> = None;
    let mut wmct_view: Option<bh_output::FgsWmctView> = None;
    let mut main_extract: Option<bh_engine::ExtractOutcome> = None;

    // 主输入单次 extract_records（纯自动聚合模式整个主输入仅此 1 次 extract）
    if let Some(mp) = main_in.as_deref() {
        match bh_engine::extract_records(mp, source_budget) {
            Ok(out) => {
                if pure_auto {
                    let rv = out.stats.report_version;
                    match rv {
                        Some(v) if (35..=36).contains(&v) => {
                            let source_id = out.source.to_hex();
                            let recs = &out.envelope.records;
                            ctf_view = pick_auto_panel(
                                "CTF",
                                bh_output::build_ctf_view(recs, &source_id, rv),
                                |v: &bh_output::CtfCpuFrequencyView| v.record_total,
                                &mut panel_notes,
                            );
                            gcf_view = pick_auto_panel(
                                "GCF",
                                bh_output::build_gcf_view(recs, &source_id, rv),
                                |v: &bh_output::GcfCpuFrequencyView| v.record_total,
                                &mut panel_notes,
                            );
                            awl_view = pick_auto_panel(
                                "AWL",
                                bh_output::build_awl_view(recs, &source_id, rv),
                                |v: &bh_output::AggregatedWakelockView| v.record_total,
                                &mut panel_notes,
                            );
                            fgs_view = pick_auto_panel(
                                "FGS",
                                bh_output::build_fgs_view(recs, &source_id, rv),
                                |v: &bh_output::FgsWmctView| v.record_total,
                                &mut panel_notes,
                            );
                            wmct_view = pick_auto_panel(
                                "WMCT",
                                bh_output::build_wmct_view(recs, &source_id, rv),
                                |v: &bh_output::FgsWmctView| v.record_total,
                                &mut panel_notes,
                            );
                            match load_job_pairs_from_extract(mp, &out) {
                                Ok(loaded) => match loaded_view(&loaded) {
                                    Ok(jv) => {
                                        match bh_output::build_jbc_diagnostics(
                                            &jv.rows,
                                            &jv.summary,
                                            loaded.k_obs,
                                            &jv.source_id,
                                            jv.report_version,
                                        ) {
                                            Ok(jd) => jbc_diag = Some(jd),
                                            Err(e) => panel_notes.push((
                                                "JBC Diagnostics".to_string(),
                                                format!("自动跳过：{}", e.message()),
                                            )),
                                        }
                                        job_pairs_view = Some(jv);
                                    }
                                    Err(e) => panel_notes.push((
                                        "Job Pairs".to_string(),
                                        format!("自动跳过：{}", e.message()),
                                    )),
                                },
                                Err(e) => {
                                    let (_, eo) = error_object(&e);
                                    panel_notes.push((
                                        "Job Pairs / JBC Diagnostics".to_string(),
                                        format!("自动跳过：{}", eo.message),
                                    ));
                                }
                            }
                        }
                        other => {
                            panel_notes.push((
                                "CTF / GCF / AWL / FGS / WMCT / Job Pairs / JBC".to_string(),
                                format!(
                                    "report_version={other:?} 不在 35..=36 范围，自动隐藏这些 read-time 页签（power-use pwi 无版本门，照常尝试）"
                                ),
                            ));
                        }
                    }
                }
                main_extract = Some(out);
            }
            Err(e) => {
                let (_, eo) = error_object(&e);
                panel_notes.push((
                    "主输入 checkin extract".to_string(),
                    format!("extract_records 失败已降级：{}", eo.message),
                ));
            }
        }
    }

    // History / B2 / Timeline 派生（need_timeline=true；复用 main_extract.raw.records 避免二次 extract）
    let hist_path: Option<PathBuf> = if d.history.is_some() {
        d.history.clone()
    } else if pure_auto {
        v2f.insights_input.clone().or_else(|| d.job_pairs.clone())
    } else {
        None
    };
    let explicit_hist = d.history.is_some();

    let mut timeline_view: Option<bh_output::history_timeline::HistoryTimelineView> = None;
    let mut hist_view: Option<bh_output::HistoryFindingsView> = None;
    let mut power_history_records: Vec<bh_record::StandardRecord> = Vec::new();
    let mut power_lock_facts: Option<bh_output::history_lock_facts::HistoryLockFacts> = None;
    let mut power_clear_times: Vec<i64> = Vec::new();
    let mut power_overflow_us: Option<i64> = None;
    let mut power_raw_text: Option<String> = None;
    let mut power_report_version: Option<i64> = None;
    let presentation = ReportPresentation {
        correct_rate_columns: true,
        display_timezone: v2f.display_timezone.clone(),
    };
    let mut power_timezone: Option<String> = None;
    let mut extra_pkgs: Vec<(i64, String)> = Vec::new();

    if let Some(hp) = hist_path.as_deref() {
        let same_main = main_in.as_ref().is_some_and(|mi| mi.as_path() == hp);
        let pre_raw = if same_main {
            main_extract.as_ref().map(|o| o.raw.records.clone())
        } else {
            None
        };
        match derive_history_findings_with_pre(
            hp,
            d.pm.as_deref(),
            d.kt.as_deref(),
            d.kdev.as_deref(),
            true,
            pre_raw,
            source_budget,
            &bh_output::rule_config::HistoryRuleConfig::default(),
            &presentation,
            bh_output::MAX_FINDINGS,
        ) {
            Ok(dv) => {
                timeline_view = dv.timeline;
                power_timezone = timeline_view
                    .as_ref()
                    .and_then(|t| t.report_timezone.clone());
                if let Some(t) = timeline_view.as_ref() {
                    extra_pkgs = t
                        .apps
                        .iter()
                        .map(|a| {
                            let nm = if a.package.is_empty() {
                                a.name.clone()
                            } else {
                                a.package.clone()
                            };
                            (a.uid, nm)
                        })
                        .collect();
                }
                hist_view = Some(dv.view);
                power_history_records = dv.history_records;
                power_lock_facts = Some(dv.lock_facts);
                power_clear_times = dv.clear_times_us;
                power_overflow_us = dv.overflow_time_us;
                power_raw_text = Some(dv.raw_text);
                power_report_version = Some(dv.report_version);
            }
            Err(e) => {
                if explicit_hist {
                    return Err(V2ExportFailure::History(e));
                }
                panel_notes.push((
                    "Timeline / B2 History".to_string(),
                    "history 版本或解析门未通过，自动跳过互动 Timeline 与 B2 面板（其它面板照常展示）".to_string(),
                ));
                // 降级分支也尝试读取主入口文本供 Estimated power / C1 解析
                if power_raw_text.is_none() {
                    if let Ok(m) = bh_source::read_main_entry_bytes(hp, source_budget) {
                        power_raw_text = Some(String::from_utf8_lossy(&m.bytes).into_owned());
                    }
                }
            }
        }
    }

    // 非纯自动模式：显式专用旗标按各自指定路径走原严格 prepare_* 语义（身份/版本 fail-closed 不变）
    if !pure_auto {
        if let Some(p) = d.job_pairs.as_deref() {
            match prepare_job_pairs_view(p, source_budget) {
                Ok(v) => job_pairs_view = Some(v),
                Err(e) => return Err(V2ExportFailure::Reported(job_pairs_prepare_error_exit(&e))),
            }
        }
        if let Some(p) = d.jbc.as_deref() {
            match prepare_jbc_diagnostics_with_budget(p, source_budget) {
                Ok(v) => jbc_diag = Some(v),
                Err(e) => return Err(V2ExportFailure::Reported(job_pairs_prepare_error_exit(&e))),
            }
        }
        if let Some(p) = d.ctf.as_deref() {
            match prepare_cpu_frequency_view(p, CpuFrequencyKind::Ctf, source_budget) {
                Ok(CpuFrequencyLoaded::Ctf(v)) => ctf_view = Some(v),
                Ok(CpuFrequencyLoaded::Gcf(_)) => unreachable!(),
                Err(e) => return Err(V2ExportFailure::Reported(job_pairs_prepare_error_exit(&e))),
            }
        }
        if let Some(p) = d.gcf.as_deref() {
            match prepare_cpu_frequency_view(p, CpuFrequencyKind::Gcf, source_budget) {
                Ok(CpuFrequencyLoaded::Gcf(v)) => gcf_view = Some(v),
                Ok(CpuFrequencyLoaded::Ctf(_)) => unreachable!(),
                Err(e) => return Err(V2ExportFailure::Reported(job_pairs_prepare_error_exit(&e))),
            }
        }
        if let Some(p) = d.awl.as_deref() {
            match prepare_aggregated_wakelock_view(p, source_budget) {
                Ok(v) => awl_view = Some(v),
                Err(e) => return Err(V2ExportFailure::Reported(job_pairs_prepare_error_exit(&e))),
            }
        }
        if let Some(p) = d.fgs.as_deref() {
            match prepare_fgs_view(p, source_budget) {
                Ok(v) => fgs_view = Some(v),
                Err(e) => return Err(V2ExportFailure::Reported(job_pairs_prepare_error_exit(&e))),
            }
        }
        if let Some(p) = d.wmct.as_deref() {
            match prepare_wmct_view(p, source_budget) {
                Ok(v) => wmct_view = Some(v),
                Err(e) => return Err(V2ExportFailure::Reported(job_pairs_prepare_error_exit(&e))),
            }
        }
    }

    // read-time 新数据面（suspend_chain / connectivity_facts）：v2-only，自动降级。
    // 不参与 pure_auto 判定（不影响既有 ctf/gcf/awl/fgs/wmct 自动聚合）；prepare 失败仅记
    // panel_notes 跳过，身份门仍由 report.rs 写盘前 fail-closed。report/serve 流水线以主输入
    // 自动派生（与 history 同模式），export 显式旗标走同一路径。
    let mut suspend_chain_view: Option<bh_timelines::suspend_chain::SuspendChainView> = None;
    let mut connectivity_view: Option<bh_timelines::connectivity_facts::ConnectivityFactsView> = None;
    if let Some(p) = d.suspend_chain.as_deref() {
        match prepare_suspend_chain_view(p, source_budget) {
            Ok(v) => suspend_chain_view = Some(v),
            Err(e) => {
                let msg = match &e {
                    JobPairsPrepareError::Engine(ee) => error_object(ee).1.message,
                    JobPairsPrepareError::Output(oe) => oe.message().to_string(),
                };
                panel_notes.push((
                    "Suspend Chain".to_string(),
                    format!("自动模式面板构建跳过（{msg}），不影响报告其它部分"),
                ));
            }
        }
    }
    if let Some(p) = d.connectivity.as_deref() {
        match prepare_connectivity_view(p, source_budget) {
            Ok(v) => connectivity_view = Some(v),
            Err(e) => {
                let msg = match &e {
                    JobPairsPrepareError::Engine(ee) => error_object(ee).1.message,
                    JobPairsPrepareError::Output(oe) => oe.message().to_string(),
                };
                panel_notes.push((
                    "Connectivity Facts".to_string(),
                    format!("自动模式面板构建跳过（{msg}），不影响报告其它部分"),
                ));
            }
        }
    }

    // 身份防混算：power_insights 内组合 raw pwi、history 事件、case vendor sidecar 前核来源一致性
    let case_reader_opt = bh_store::CaseReader::open(case).ok();
    let case_source_hex = case_reader_opt
        .as_ref()
        .and_then(|r| checkin_meta_source_hex(r.records()));
    let raw_source_hex = main_extract
        .as_ref()
        .and_then(|o| checkin_meta_source_hex(&o.raw.records));
    let hist_source_hex = power_history_records
        .first()
        .map(|r| r.order_key.source_id.to_hex());

    let raw_ok_for_power = match (raw_source_hex.as_ref(), hist_source_hex.as_ref()) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    };
    let raw_identity_unverified = raw_ok_for_power
        && (raw_source_hex.is_none() || hist_source_hex.is_none())
        && !power_history_records.is_empty()
        && main_extract
            .as_ref()
            .map(|o| !o.raw.records.is_empty())
            .unwrap_or(false);
    if !raw_ok_for_power {
        panel_notes.push((
            "raw pwi / history 跨源一致性".to_string(),
            "raw 输入与 history 输入 source_id 不一致，耗电洞察已拒绝混合来源（未将两份不同输入拼成同一口径）".to_string(),
        ));
    } else if raw_identity_unverified {
        panel_notes.push((
            "raw pwi / history 跨源身份未核验".to_string(),
            "raw 与 history 两侧均有记录但一侧缺少 checkin.meta source_id，未触发身份拒绝且已同用；跨源一致性未核验（未核验不等于已一致，请确认两份输入同源）".to_string(),
        ));
    }
    let expected_src_for_vendor = hist_source_hex.as_ref().or(raw_source_hex.as_ref());
    let vendor_ok_for_power = match (case_source_hex.as_ref(), expected_src_for_vendor) {
        (Some(c), Some(e)) => c == e,
        _ => true,
    };
    let vendor_identity_unverified = vendor_ok_for_power
        && (case_source_hex.is_none() || expected_src_for_vendor.is_none())
        && case_reader_opt
            .as_ref()
            .and_then(|r| r.vendor_extension())
            .map(|v| !v.document.series.is_empty())
            .unwrap_or(false);
    if !vendor_ok_for_power {
        panel_notes.push((
            "耗电洞察内厂商曲线对照".to_string(),
            "case vendor sidecar 与耗电主输入身份不同，已在耗电洞察页隔离不混画（Vendor 独立页签仍按原 sidecar 展示）".to_string(),
        ));
    } else if vendor_identity_unverified {
        panel_notes.push((
            "厂商 sidecar 与耗电主输入身份未核验".to_string(),
            "case 缺少 checkin.meta source_id 或耗电主输入身份缺失，vendor sidecar 已保留展示，但与耗电主输入的身份一致性未核验（未核验不等于已一致）".to_string(),
        ));
    }

    let raw_for_power: &[bh_record::StandardRecord] = if raw_ok_for_power {
        main_extract
            .as_ref()
            .map(|o| o.raw.records.as_slice())
            .unwrap_or(&[])
    } else {
        &[]
    };
    let vendor_for_power = if vendor_ok_for_power {
        case_reader_opt.as_ref().and_then(|r| r.vendor_extension())
    } else {
        None
    };
    let src_for_power = main_extract
        .as_ref()
        .map(|o| o.source.to_hex())
        .unwrap_or_else(|| "v2-export".to_string());
    let finding_windows: Vec<(String, i64, i64)> = Vec::new();

    // 总览信息（设备/ROM/配置/内存/存储/循环）需要完整主文本片段，而不能只用
    // CHECKIN BATTERYSTATS 切片；同时从完整主文本抽取 Estimated power use 文本段。
    let (overview_excerpt, estimated_section) = match main_in.as_deref() {
        Some(mp) => match bh_source::read_main_entry_bytes(mp, source_budget) {
            Ok(m) => {
                let full = String::from_utf8_lossy(&m.bytes);
                (
                    Some(bh_output::report_overview::build_overview_excerpt(&full)),
                    Some(bh_output::report_overview::extract_estimated_power_sections(&full)),
                )
            }
            Err(_) => (None, None),
        },
        None => (None, None),
    };
    if let Some(est) = estimated_section {
        if !est.is_empty() {
            match power_raw_text.as_mut() {
                Some(pt) => {
                    pt.push('\n');
                    pt.push_str(&est);
                }
                None => power_raw_text = Some(est),
            }
        }
    }
    let overview_raw: Option<&str> = overview_excerpt
        .as_deref()
        .filter(|s| !s.is_empty())
        .or(power_raw_text.as_deref());
    let power_view = bh_output::build_power_insights(
        &bh_output::PowerInsightsInput {
            raw_records: raw_for_power,
            history_records: &power_history_records,
            lock_facts: power_lock_facts.as_ref(),
            clear_times_us: &power_clear_times,
            overflow_time_us: power_overflow_us,
            report_version: power_report_version,
            raw_text: power_raw_text.as_deref(),
            vendor: vendor_for_power,
            power_window: power_window_report.as_ref(),
            report_timezone: power_timezone.as_deref(),
            extra_packages: &extra_pkgs,
            finding_windows: &finding_windows,
            evidence_gate: true,
            source_id: &src_for_power,
        },
        &bh_output::PowerInsightsConfig::default(),
    );

    match bh_output::export_html_v2_with_notes(
        case,
        out_dir,
        job_pairs_view.as_ref(),
        hist_view.as_ref(),
        jbc_diag.as_ref(),
        ctf_view.as_ref(),
        gcf_view.as_ref(),
        awl_view.as_ref(),
        fgs_view.as_ref(),
        wmct_view.as_ref(),
        timeline_view.as_ref(),
        overview_raw,
        bh_output::HtmlV2Extra {
            power: &power_view,
            panel_notes,
            default_first_tab: Some("power".to_string()),
            timeline_job_pairs: if d.job_pairs.is_some() {
                job_pairs_view.as_ref()
            } else {
                None
            },
            suspend_chain: suspend_chain_view.as_ref(),
            connectivity: connectivity_view.as_ref(),
        },
    ) {
        Ok((manifest, notes)) => {
            export_notes.extend(notes);
            Ok(manifest)
        }
        Err(e) if is_history_identity_error(&e) => Err(V2ExportFailure::HistoryIdentity(e)),
        Err(e) => Err(V2ExportFailure::Output(e)),
    }
}

#[cfg(test)]
mod cli_help_tests {
    use super::{subcommand_usage, usage, CMD_HELPS};
    use std::collections::BTreeSet;

    fn flags_in(text: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let bytes = text.as_bytes();
        let mut i = 0;
        while i + 2 <= bytes.len() {
            if bytes[i] == b'-' && bytes[i + 1] == b'-' {
                let start = i;
                i += 2;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-') {
                    i += 1;
                }
                out.insert(text[start..i].to_string());
            } else {
                i += 1;
            }
        }
        out
    }

    fn expected_flags(name: &str) -> &'static [&'static str] {
        match name {
            "analyze" => &[
                "--input",
                "--output",
                "--max-entries",
                "--max-uncompressed-mb",
                "--vendor-extension",
                "--fail-on-partial",
            ],
            "summary" => &["--case", "--format", "--fail-on-partial"],
            "query" => &["--case", "--request", "--strategy", "--rebuild-tiles"],
            "validate" => &["--case", "--format"],
            "evidence" => &["--case", "--finding", "--limit", "--format"],
            "diff" => &["--older", "--newer", "--out", "--format"],
            "export" => &[
                "--case",
                "--out",
                "--format",
                "--open",
                "--job-pairs-input",
                "--history-input",
                "--jbc-diagnostics-input",
                "--ctf-input",
                "--gcf-input",
                "--awl-input",
                "--fgs-input",
                "--wmct-input",
                "--suspend-chain-input",
                "--connectivity-input",
                "--power-monitor-input",
                "--kernel-trace-input",
                "--kernel-device",
                "--ui-v2",
                "--insights-input",
                "--power-snapshot",
                "--display-timezone",
                "--max-uncompressed-mb",
            ],
            "report" => &[
                "--input",
                "--out",
                "--open",
                "--timezone",
                "--display-timezone",
                "--power-monitor-input",
                "--kernel-trace-input",
                "--kernel-device",
                "--power-snapshot",
                "--no-vendor",
                "--max-entries",
                "--max-uncompressed-mb",
            ],
            "serve" => &["--port", "--bind"],
            "ai-context" => &[
                "--case",
                "--format",
                "--max-bytes",
                "--max-job-rows",
                "--max-uncompressed-mb",
                "--vendor-window-start-us",
                "--vendor-window-end-us",
                "--job-pairs-input",
                "--history-input",
                "--jbc-diagnostics-input",
                "--ctf-input",
                "--gcf-input",
                "--awl-input",
                "--fgs-input",
                "--wmct-input",
                "--suspend-chain-input",
                "--connectivity-input",
            ],
            "findings" => &["--case", "--format", "--rules-config", "--max-findings"],
            "attribute" => &["--input", "--top", "--format", "--max-uncompressed-mb"],
            "power-use" => &["--input", "--top", "--format", "--max-uncompressed-mb"],
            "power-window" => &["--input", "--top", "--format", "--max-uncompressed-mb"],
            "extract-records" => &[
                "--input",
                "--projection",
                "--max-entries",
                "--max-uncompressed-mb",
            ],
            "job-pairs" | "jbc-diagnostics" | "history-events" | "history-records" => {
                &["--input", "--max-uncompressed-mb"]
            }
            "history-findings" => &[
                "--input",
                "--rules-config",
                "--max-uncompressed-mb",
                "--max-findings",
            ],
            "history-window" => &[
                "--input",
                "--from-ms",
                "--to-ms",
                "--top-apps",
                "--top-windows",
                "--max-uncompressed-mb",
            ],
            "power-monitor" | "broadcasts" | "dmesg" | "wearable" => &["--input"],
            "history-parse" => &[
                "--input",
                "--summary",
                "--csv",
                "--scrub",
                "--no-scrub",
                "--multiple",
                "--strict",
                "--max-uncompressed-mb",
            ],
            "checkin-compare" => &[
                "--first",
                "--second",
                "--max-entries",
                "--max-uncompressed-mb",
            ],
            "kernel-trace" => &["--bugreport", "--trace", "--device"],
            "wakeup-reason" => &["--input", "--device", "--max-uncompressed-mb"],
            "activity" => &["--input", "--packages"],
            _ => &[],
        }
    }

    #[test]
    fn source_budget_override_is_explicit_and_bounded() {
        let default = bh_engine::SourceBudget::default();
        let unchanged = super::budget_with_limits(None, None);
        assert_eq!(unchanged.max_entries, default.max_entries);
        assert_eq!(
            unchanged.max_entry_uncompressed,
            default.max_entry_uncompressed
        );
        assert_eq!(
            unchanged.max_total_uncompressed,
            default.max_total_uncompressed
        );
        assert_eq!(unchanged.max_total_bytes, default.max_total_bytes);
        assert_eq!(unchanged.max_compression_ratio, 200);

        let custom = super::budget_with_limits(Some(42), Some(8192));
        assert_eq!(custom.max_entries, 42);
        assert_eq!(custom.max_entry_uncompressed, 8192 * 1024 * 1024);
        assert_eq!(custom.max_total_uncompressed, 8192 * 1024 * 1024);
        assert_eq!(custom.max_total_bytes, 8192 * 1024 * 1024);
        assert_eq!(custom.max_compression_ratio, 200);
        assert_eq!(super::parse_max_uncompressed_mb("8192").unwrap(), 8192);
        for bad in ["0", "8193", "-1", "abc"] {
            assert!(super::parse_max_uncompressed_mb(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn strict_history_diagnostics_are_bounded_error_objects() {
        let diagnostics = (0..40)
            .map(|i| format!("diagnostic {i}"))
            .collect::<Vec<_>>();
        let obj = super::history_parse_diagnostic("warning", "40 warnings".into(), &diagnostics);
        assert_eq!(obj.code, "INPUT_CORRUPT");
        assert_eq!(obj.severity, "warning");
        let details: Vec<String> = serde_json::from_str(obj.details.as_deref().unwrap()).unwrap();
        assert_eq!(details.len(), 32);
        assert_eq!(details[0], "diagnostic 0");
        assert_eq!(details[31], "diagnostic 31");
    }

    #[test]
    fn help_table_matches_dispatch_and_parser_flag_whitelists() {
        let src = include_str!("main.rs");
        let run_start = src.find("fn run(args: &[String])").expect("run fn");
        let run_end = src.find("struct CmdHelp").expect("struct after run");
        let run_body = &src[run_start..run_end];
        let mut dispatch_names = BTreeSet::new();
        for line in run_body.lines() {
            let l = line.trim();
            if let Some((lhs, rhs)) = l.split_once("=>") {
                if rhs.trim_start().starts_with("cmd_") && lhs.trim().starts_with('"') {
                    let name = lhs.trim().trim_matches('"');
                    dispatch_names.insert(name.to_string());
                }
            }
        }
        assert_eq!(
            dispatch_names.len(),
            30,
            "expected 30 subcommands: {dispatch_names:?}"
        );

        let mut table_names = BTreeSet::new();
        let top_usage = usage();
        for c in CMD_HELPS {
            assert!(
                table_names.insert(c.name.to_string()),
                "duplicate {}",
                c.name
            );
            assert!(
                dispatch_names.contains(c.name),
                "table has non-dispatch {}",
                c.name
            );
            let top_line = format!("  {}", c.usage);
            assert!(
                top_usage.contains(&top_line),
                "top usage missing line for {}",
                c.name
            );
            let sub = subcommand_usage(c.name).expect("sub help");
            assert!(
                sub.contains(&top_line),
                "sub help synopsis differs for {}",
                c.name
            );

            let actual: BTreeSet<String> = flags_in(c.usage);
            let expected: BTreeSet<String> = expected_flags(c.name)
                .iter()
                .map(|s| s.to_string())
                .collect();
            assert_eq!(actual, expected, "help flags mismatch for {}", c.name);
        }
        assert_eq!(
            table_names, dispatch_names,
            "every dispatched subcommand must have help"
        );
        assert!(subcommand_usage("no-such-cmd").is_none());
    }
}

#[cfg(test)]
mod timeline_full_text_tests {
    use super::{build_timeline_context_with_raw, ReportPresentation};

    const CHECKIN_SLICE: &str = "\
------ CHECKIN BATTERYSTATS (2026-11-04 22:06:26) ------
9,h,0,+r
9,h,1000,-r
";

    const EVENT_AND_BROADCAST: &str = "\
------ EVENT LOG (logcat -b events -v threadtime -v printable -v uid -d *:v) ------
11-04 22:06:20.100  1000  1234  1256 I am_proc_start: [0,1234,10101,com.example.app,broadcast,com.example.app/.R]
11-04 22:06:21.200  1000  1234  1256 I am_proc_died: [0,1234,10101]
11-04 22:06:22.300  1000  1234  1256 I art     : Background partial concurrent mark sweep GC freed 100(1KB) AllocSpace objects, 0(0B) LOS objects, 10% free, 1MB/2MB, paused 1.5ms total 20ms
------ BROADCAST STATS ------
    Historical broadcasts summary:
    #1: act=android.intent.action.SCREEN_ON flg=0x10
      +1ms dispatch +4ms finish
      enq=2026-11-04 22:06:20.000 disp=2026-11-04 22:06:20.001 fin=2026-11-04 22:06:20.005
";

    fn full_report(with_event: bool) -> String {
        let mut s = String::from(
            "== dumpstate: 2026-11-04 22:06:26\n[persist.sys.timezone]: [Asia/Shanghai]\n",
        );
        s.push_str(CHECKIN_SLICE);
        if with_event {
            s.push_str(EVENT_AND_BROADCAST);
        }
        s
    }

    fn build_ctx(
        tag: &str,
        full: &str,
        text: &str,
        full_text: Option<&str>,
    ) -> bh_output::history_timeline::TimelineContext {
        let path = std::env::temp_dir().join(format!("bh-ui7-{tag}-{}.txt", std::process::id()));
        std::fs::write(&path, full).unwrap();
        let budget = bh_source::SourceBudget::default();
        let presentation = ReportPresentation::default();
        let result = build_timeline_context_with_raw(
            &path,
            text,
            full_text,
            None,
            None,
            None,
            Some(Vec::new()),
            &budget,
            &presentation,
            Some("Asia/Shanghai"),
        );
        let _ = std::fs::remove_file(&path);
        result.unwrap()
    }

    #[test]
    fn full_text_restores_event_and_broadcast_lanes() {
        let full = full_report(true);
        let ctx = build_ctx("pos", &full, CHECKIN_SLICE, Some(&full));
        assert!(
            !ctx.unavailable_sources.iter().any(|s| s == "Event"),
            "Event 不应进 unavailable: {:?}",
            ctx.unavailable_sources
        );
        assert!(ctx.event_log_start_ms.is_some());
        let events: Vec<_> = ctx
            .source_events
            .iter()
            .filter(|e| e.source == "Event")
            .collect();
        assert!(events.len() >= 2, "Event 事件数不足: {}", events.len());
        assert!(events.iter().any(|e| e.metric == "Activity Manager Proc"));
        assert!(events.iter().any(|e| e.metric.starts_with("GC Pause")));
        let bcasts = ctx
            .source_events
            .iter()
            .filter(|e| e.source == "Broadcasts")
            .count();
        assert!(bcasts >= 1, "Broadcasts 泳道为空");
    }

    #[test]
    fn checkin_only_text_keeps_event_unavailable() {
        let full = full_report(true);
        let ctx = build_ctx("neg-slice", &full, CHECKIN_SLICE, None);
        assert!(ctx.unavailable_sources.iter().any(|s| s == "Event"));
        assert!(ctx.event_log_start_ms.is_none());
        assert!(!ctx.source_events.iter().any(|e| e.source == "Event"));
    }

    #[test]
    fn full_text_without_event_section_keeps_event_unavailable() {
        let full = full_report(false);
        let ctx = build_ctx("neg-noevent", &full, CHECKIN_SLICE, Some(&full));
        assert!(ctx.unavailable_sources.iter().any(|s| s == "Event"));
        assert!(ctx.event_log_start_ms.is_none());
        assert!(!ctx.source_events.iter().any(|e| e.source == "Event"));
        assert!(!ctx.source_events.iter().any(|e| e.source == "Broadcasts"));
    }
}
