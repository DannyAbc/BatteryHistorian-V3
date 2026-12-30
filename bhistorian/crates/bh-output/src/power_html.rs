//! P50/B4 呈现：power-use/power-window 自包含静态 HTML 面板（extract 车道
//! `--format html`；架构判定见 PLAN-P50/decision——export case 投影面无 raw pwi，
//! P42 R-12）。
//!
//! 红线：纯函数（报告→HTML 字符串），无 IO/时间/随机/HashMap 迭代；零 JS/零外部
//! 资源；CSP meta 逐字先例（report.rs:648）；动态字符串全部手写 escape；数值
//! serde_json ryu 序列化（与 JSON 面构造性逐字一致；负值保留符号——P50 修订 1
//! 弃 `{}` Display：对 14.996 类值输出非最短形 14.995999999999999；P54 边界证伪
//! 修复：`{:?}` Debug 对 <1e-4 输出指数记法 4.89e-5，与 ryu 十进制 0.0000489
//! 漂移，P53 真机 5/704 单元格实证）；渲染顺序＝报告结构序（apps rank/windows
//! index/snapshots index）；JSON 面零漂移（本模块不被 JSON 路径引用）。

use std::fmt::Write;

use crate::format_value::{format_duration_ms, format_mah, format_mah_precise, format_percent};
use crate::{PowerUseReport, PowerWindow, PowerWindowReport};

/// CSP meta（report.rs:648 逐字先例；script-src 保留口径但本面板无 script 标签）。
const CSP: &str = r#"<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data:">"#;

/// 内联 CSS（report.rs:652-678 骨架子集；estimated amber #d97706；负值类）。
const CSS: &str = r#"body { font-family: system-ui, sans-serif; margin: 0; background: #f7f8fa; color: #1c2733; }
header { background: #101820; color: #fff; padding: 14px 20px; }
header h1 { margin: 0 0 4px; font-size: 18px; }
header .meta { font-size: 12px; color: #9fb3c8; word-break: break-all; }
main { padding: 16px 20px; }
section { background: #fff; border: 1px solid #e3e8ee; border-radius: 6px; padding: 14px 16px; margin-bottom: 14px; }
h2 { font-size: 15px; margin: 0 0 10px; }
h3 { font-size: 13px; margin: 14px 0 6px; }
table { border-collapse: collapse; width: 100%; font-size: 12px; }
th, td { border: 1px solid #e3e8ee; padding: 4px 8px; text-align: left; vertical-align: top; }
th { background: #f0f3f7; }
.kv { font-size: 13px; line-height: 1.7; }
.badge { display: inline-block; padding: 1px 8px; border-radius: 10px; font-size: 11px; background: #eef2f6; }
.nature-estimated { color: #d97706; }
.note { font-size: 12px; color: #57606a; }
.banner { background: #fff7ed; border: 1px solid #fdba74; border-radius: 6px; padding: 8px 12px; font-size: 13px; margin: 0 0 12px; }
td.neg { color: #b91c1c; }
footer { padding: 10px 20px; font-size: 11px; color: #57606a; }"#;

/// 确定性注记（report.rs:705 先例口径）。
const FOOTER: &str = "<footer>自包含·离线·纯静态（零 JS/零外部资源）；本报告不含当前时间、随机 ID 或机器绝对路径；渲染顺序＝报告结构序。</footer>\n";

/// HTML 实体转义（手写；A 级扫描对象）：& < > " ' → 实体；& 先行防二次转义。
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// 缺失值显式「—」（不猜 0/空串）。
fn opt_i64(v: Option<i64>) -> String {
    v.map(|n| n.to_string()).unwrap_or_else(|| "—".to_string())
}

/// 缺失字符串显式「—」（存在则 escape）。
fn opt_str(v: Option<&str>) -> String {
    v.map(escape).unwrap_or_else(|| "—".to_string())
}

/// f64 确定性格式化（serde_json ryu 序列化，与 JSON 面构造性逐字一致；负值保留符号）。
/// 有限域不变量：parse 侧逐值过滤非有限（power_use.rs:155 非有限→None 忠实跳过；
/// power_window.rs 同口径）。非有限 corner（理论可达：巨值求和溢出 inf，
/// power_use.rs:175/244、power_window.rs:331 无溢出防护）：JSON 面序列化本就拒绝
/// 该报告（无逐字一致对象）；HTML 面保留 P50 时代 {:?} 行为（inf/-inf/NaN），
/// 不 panic（P54 验收反驳 R1：expect 会把修复前的渲染行为变成崩溃回归）。
fn mah(v: f64) -> String {
    if v.is_finite() {
        serde_json::to_string(&v).expect("不变量：有限 f64 序列化不可能失败")
    } else {
        format!("{v:?}")
    }
}

/// 窗长毫秒→h/m/s 注解（纯算术确定性；负值忠实保留符号，不钳零）。
fn duration_note(ms: Option<i64>) -> String {
    match ms {
        None => "—".to_string(),
        Some(v) => {
            let sign = if v < 0 { "-" } else { "" };
            let a = v.unsigned_abs();
            format!(
                "{sign}{}h{:02}m{:02}s",
                a / 3_600_000,
                a % 3_600_000 / 60_000,
                a % 60_000 / 1000
            )
        }
    }
}

/// head＋header（title/meta 均已 escape 或为静态字面量）。
fn push_head(h: &mut String, title: &str, meta: &str) {
    let _ = writeln!(
        h,
        "<!DOCTYPE html>\n<html lang=\"zh-CN\">\n<head>\n<meta charset=\"utf-8\">\n{CSP}\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{title}</title>\n<style>\n{CSS}\n</style>\n</head>\n<body>\n<header>\n<h1>{title}</h1>\n<div class=\"meta\">{meta}</div>\n</header>\n<main>"
    );
}

/// Top 表行（rank/entity_key/uid/packages/consumed_power_mah；负值 class styling）。
fn app_row(rank: u32, entity_key: &str, uid: u32, packages: &[String], value: f64) -> String {
    let neg = if value < 0.0 { " class=\"neg\"" } else { "" };
    format!(
        "<tr><td>{rank}</td><td>{}</td><td>{uid}</td><td>{}</td><td{neg}>{}</td></tr>\n",
        escape(entity_key),
        escape(&packages.join(",")),
        mah(value)
    )
}

/// Top 表（apps 非空时；表头固定）。
fn push_app_table(h: &mut String, rows: &[String]) {
    h.push_str("<table><thead><tr><th>rank</th><th>entity_key</th><th>uid</th><th>packages</th><th>consumed_power_mah (mAh)</th></tr></thead><tbody>\n");
    for row in rows {
        h.push_str(row);
    }
    h.push_str("</tbody></table>\n");
}

/// 窗表行（P57 加性 rate 列；mah() ryu 逐字；rate null 显式「—」；负值 class 仅 consumed 列）。
fn window_app_row(
    rank: u32,
    entity_key: &str,
    uid: u32,
    packages: &[String],
    value: f64,
    rate: Option<f64>,
) -> String {
    let neg = if value < 0.0 { " class=\"neg\"" } else { "" };
    format!(
        "<tr><td>{rank}</td><td>{}</td><td>{uid}</td><td>{}</td><td{neg}>{}</td><td>{}</td></tr>\n",
        escape(entity_key),
        escape(&packages.join(",")),
        mah(value),
        rate.map(mah).unwrap_or_else(|| "—".to_string())
    )
}

/// 窗表（P57 加性 rate 列表头；use 面 push_app_table 零改动）。
fn push_window_app_table(h: &mut String, rows: &[String]) {
    h.push_str("<table><thead><tr><th>rank</th><th>entity_key</th><th>uid</th><th>packages</th><th>consumed_power_mah (mAh)</th><th>rate_mah_per_hour (mAh/h)</th></tr></thead><tbody>\n");
    for row in rows {
        h.push_str(row);
    }
    h.push_str("</tbody></table>\n");
}

/// power-use/v1 面板（累计语义显著 banner＋Estimated badge＋Top 表＋skipped 显式）。
pub fn render_power_use_html(r: &PowerUseReport) -> String {
    let mut h = String::new();
    push_head(
        &mut h,
        "bhistorian power-use 报告（per-app 耗电排名）",
        &format!(
            "schema={} · nature={} · model={} · source_id={}",
            escape(&r.schema_version),
            escape(&r.nature),
            escape(&r.model),
            escape(&r.source_id)
        ),
    );
    h.push_str("<section>\n<h2>per-app 耗电排名（单快照）</h2>\n");
    h.push_str("<p><span class=\"badge nature-estimated\">Estimated</span> <span class=\"note\">AOSP 功耗模型估算，非实测</span></p>\n");
    let _ = writeln!(
        h,
        "<div class=\"banner\">累计语义：{}</div>",
        escape(&r.window.description)
    );
    let _ = writeln!(
        h,
        "<div class=\"kv\"><div>top_n：{} · app_count（截断前实体总数）：{} · app_power_sum（截断前全量和）：{} mAh</div><div class=\"note\">app_power_sum 与 power.use.app 为 cross-check 不变量；排名含系统消费者（全 uid 忠实）。</div></div>",
        r.top_n,
        r.app_count,
        mah(r.app_power_sum)
    );
    let audit = &r.model_audit;
    let _ = writeln!(
        h,
        "<div class=\"kv\"><div>model_total_mah：{} · discharge_total_mah：{} · coverage_ratio：{}</div></div>",
        escape(&audit.model_total_mah.map(format_mah_precise).unwrap_or_else(|| "—".to_string())),
        escape(&audit.discharge_total_mah.map(format_mah_precise).unwrap_or_else(|| "—".to_string())),
        escape(&audit.coverage_ratio.map(|v| format_percent(v * 100.0)).unwrap_or_else(|| "—".to_string())),
    );
    for warning in &audit.warnings {
        let _ = writeln!(
            h,
            "<div class=\"banner\"><strong>{}</strong>：{}</div>",
            escape(&warning.code),
            escape(&warning.detail),
        );
    }
    for issue in &audit.component_issues {
        let _ = writeln!(
            h,
            "<div class=\"banner\">{}：{} 第 {} 行原始值 {}，参照 {}={}</div>",
            escape(&issue.code),
            escape(&issue.raw_name),
            issue.occurrence + 1,
            escape(&format_mah_precise(issue.value_mah)),
            escape(&issue.reference_kind),
            escape(&format_mah_precise(issue.reference_mah)),
        );
    }
    if let Some(sk) = &r.skipped {
        let _ = writeln!(
            h,
            "<p class=\"note\">skipped：{} — {}（显式登记，不猜 0）</p>",
            escape(&sk.reason_code),
            escape(&sk.detail)
        );
    }
    if !r.apps.is_empty() {
        let top1 = &r.apps[0];
        let top1_name = if top1.packages.is_empty() {
            format!("uid {}", top1.uid)
        } else {
            top1.packages.join(", ")
        };
        let avg_mah = r.app_power_sum / r.apps.len().max(1) as f64;
        let _ = writeln!(
            h,
            "<div class=\"kv\" style=\"margin:10px 0;padding:8px 10px;background:#fffbeb;border:1px solid #fde68a;border-radius:6px\"><div>可读速览（Estimated）：Top1 <strong>{}</strong>（{}） · pwi 全量和 <strong>{}</strong> · 显示行均值 {}</div></div>",
            escape(&format_mah_precise(top1.consumed_power_mah)),
            escape(&top1_name),
            escape(&format_mah_precise(r.app_power_sum)),
            escape(&format_mah_precise(avg_mah)),
        );
        let chart_items: Vec<crate::svg_charts::HBarItem> = r
            .apps
            .iter()
            .filter(|a| a.warnings.is_none())
            .take(20)
            .map(|a| {
                let label = if a.packages.is_empty() {
                    format!("uid {}", a.uid)
                } else if a.packages.len() > 1 {
                    format!("{}（等 {} 包）", a.packages[0], a.packages.len())
                } else {
                    a.packages[0].clone()
                };
                crate::svg_charts::HBarItem {
                    label,
                    sub_label: format!("uid {}", a.uid),
                    value: a.consumed_power_mah,
                    value_text: format_mah_precise(a.consumed_power_mah),
                    color: "#d97706".to_string(),
                }
            })
            .collect();
        h.push_str("<div style=\"margin:10px 0\">");
        h.push_str(&crate::svg_charts::hbar_svg(
            "power-use-top-bar",
            "per-app 耗电 Top 20（自本次充电以来累计，Estimated mAh）",
            &chart_items,
            960,
        ));
        h.push_str("</div>\n");
        h.push_str("<h3>可读耗电排名（单位已格式化，累计口径非时段差分）</h3>\n");
        h.push_str("<table><thead><tr><th>名次</th><th>应用（包名）</th><th>uid</th><th>耗电量</th><th>占 pwi 总和比例</th><th>质量</th></tr></thead><tbody>\n");
        for a in r.apps.iter().take(50) {
            let label = if a.packages.is_empty() {
                format!("uid {}", a.uid)
            } else {
                a.packages.join(", ")
            };
            let share = if r.app_power_sum > 0.0 {
                format_percent(a.consumed_power_mah / r.app_power_sum * 100.0)
            } else {
                "—".to_string()
            };
            let neg = if a.consumed_power_mah < 0.0 {
                " class=\"neg\""
            } else {
                ""
            };
            let quality = a
                .warnings
                .as_ref()
                .map(|w| w.join(", "))
                .unwrap_or_default();
            let _ = writeln!(
                h,
                "<tr><td>{}</td><td>{}</td><td>{}</td><td{neg}>{}</td><td>{}</td><td>{}</td></tr>",
                a.rank,
                escape(&label),
                a.uid,
                escape(&format_mah_precise(a.consumed_power_mah)),
                escape(&share),
                escape(&quality),
            );
        }
        h.push_str("</tbody></table>\n");
        let rows: Vec<String> = r
            .apps
            .iter()
            .map(|a| {
                app_row(
                    a.rank,
                    &a.entity_key,
                    a.uid,
                    &a.packages,
                    a.consumed_power_mah,
                )
            })
            .collect();
        h.push_str("<details style=\"margin-top:10px\"><summary>原始精确 Top 表（ryu 原值、entity_key 原字段，点击展开核对）</summary>\n");
        h.push_str("<h3>Top 排名（consumed 降序＋entity_key 升序）</h3>\n");
        push_app_table(&mut h, &rows);
        h.push_str("</details>\n");
    }
    let _ = writeln!(
        h,
        "<h3>观测窗元数据</h3>\n<div class=\"kv\"><div>kind：{} · dumpstate_utc_us：{} · total_realtime_msec：{} · report_version：{}</div></div>",
        escape(&r.window.kind),
        opt_i64(r.window.dumpstate_utc_us),
        opt_i64(r.window.total_realtime_msec),
        opt_i64(r.window.report_version)
    );
    h.push_str("</section>\n</main>\n");
    h.push_str(FOOTER);
    h.push_str("</body>\n</html>\n");
    h
}

/// 单窗 section（相邻窗/全程共用；PARTIAL_DATA→null 显式 note，无表格不猜 0）。
fn push_window_section(h: &mut String, w: &PowerWindow, heading: &str) {
    let _ = writeln!(h, "<section>\n<h2>{heading}</h2>");
    let _ = writeln!(
        h,
        "<div class=\"kv\"><div>index：{} · kind：{} · from 快照 {} → to 快照 {} · status：{} · app_count（union 截断前）：{}</div><div>from dumpstate_utc_us：{} · to dumpstate_utc_us：{} · duration_realtime_msec：{}（{}）</div><div>app_power_sum（截断前全量和）：{} mAh</div></div>",
        w.index,
        escape(&w.kind),
        w.from_snapshot,
        w.to_snapshot,
        escape(&w.status),
        w.app_count,
        opt_i64(w.from_dumpstate_utc_us),
        opt_i64(w.to_dumpstate_utc_us),
        opt_i64(w.duration_realtime_msec),
        duration_note(w.duration_realtime_msec),
        w.app_power_sum.map(mah).unwrap_or_else(|| "—".to_string())
    );
    match &w.apps {
        Some(apps) if !apps.is_empty() => {
            let rows: Vec<String> = apps
                .iter()
                .map(|a| {
                    window_app_row(
                        a.rank,
                        &a.entity_key,
                        a.uid,
                        &a.packages,
                        a.consumed_power_mah,
                        a.rate_mah_per_hour,
                    )
                })
                .collect();
            let chart_rows: Vec<crate::svg_charts::HBarItem> = apps
                .iter()
                .take(15)
                .map(|a| {
                    let label = if a.packages.is_empty() {
                        format!("uid {}", a.uid)
                    } else {
                        a.packages[0].clone()
                    };
                    crate::svg_charts::HBarItem {
                        label,
                        sub_label: format!("uid {}", a.uid),
                        value: a.consumed_power_mah,
                        value_text: format_mah(a.consumed_power_mah),
                        color: if a.consumed_power_mah < 0.0 {
                            "#d97706".to_string()
                        } else {
                            "#2f81f7".to_string()
                        },
                    }
                })
                .collect();
            h.push_str("<div style=\"margin:8px 0\">");
            h.push_str(&crate::svg_charts::hbar_svg(
                &format!("pw-win-bar-{}", w.index),
                &format!(
                    "窗 {} Top per-app mAh delta（Estimated，负值＝重分摊）",
                    w.index
                ),
                &chart_rows,
                960,
            ));
            h.push_str("</div>\n<h3>可读窗内耗电（格式化 mAh / mAh·h⁻¹）</h3>\n");
            h.push_str("<table><thead><tr><th>名次</th><th>应用（包名）</th><th>uid</th><th>窗内 delta mAh</th><th>小时率 mAh/h</th></tr></thead><tbody>\n");
            for a in apps.iter().take(50) {
                let label = if a.packages.is_empty() {
                    format!("uid {}", a.uid)
                } else {
                    a.packages.join(", ")
                };
                let rate_txt = a
                    .rate_mah_per_hour
                    .map(|r| format!("{} mAh/h", crate::format_value::format_grouped_dec(r, 2, 1)))
                    .unwrap_or_else(|| "—".to_string());
                let neg = if a.consumed_power_mah < 0.0 {
                    " class=\"neg\""
                } else {
                    ""
                };
                let _ = writeln!(
                    h,
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td{neg}>{}</td><td>{}</td></tr>",
                    a.rank,
                    escape(&label),
                    a.uid,
                    escape(&format_mah_precise(a.consumed_power_mah)),
                    escape(&rate_txt)
                );
            }
            h.push_str("</tbody></table>\n");
            h.push_str("<details style=\"margin-top:10px\"><summary>原始精确窗表（ryu 原值 mAh / mAh·h⁻¹ token、raw µs，点击展开核对）</summary>\n");
            h.push_str("<h3>Top 排名（consumed 降序＋entity_key 升序）</h3>\n");
            push_window_app_table(h, &rows);
            h.push_str("<p class=\"note\">负值＝估算重分摊，非负消耗（见报告级负窗注解）；0.0＝unchanged 显式。rate＝consumed÷realtime 窗长（小时）（realtime 窗口口径）；窗长缺失/≤0→「—」不猜 0。</p>\n</details>\n");
        }
        _ => {
            let detail = w
                .skipped
                .as_ref()
                .map(|sk| format!("{} — {}", escape(&sk.reason_code), escape(&sk.detail)))
                .unwrap_or_else(|| "PARTIAL_DATA".to_string());
            let _ = writeln!(
                h,
                "<p class=\"note\">不可归因窗：{detail}；Top/全量和显式 null，不猜 0（无表格）。</p>"
            );
        }
    }
    h.push_str("</section>\n");
}

/// power-window/v1 面板（identity_mode badge＋负窗注解 banner＋快照身份表＋
/// 每窗 section＋全程 section 同表＋守恒注记）。
pub fn render_power_window_html(r: &PowerWindowReport) -> String {
    let mut h = String::new();
    push_head(
        &mut h,
        "bhistorian power-window 报告（时窗 per-app mAh 矩阵）",
        &format!(
            "schema={} · nature={} · model={} · identity_mode={}",
            escape(&r.schema_version),
            escape(&r.nature),
            escape(&r.model),
            escape(&r.identity_mode)
        ),
    );
    h.push_str("<section>\n<h2>时窗 per-app mAh 矩阵（多快照 delta）</h2>\n");
    let _ = writeln!(
        h,
        "<p><span class=\"badge nature-estimated\">Estimated</span> <span class=\"badge\">identity_mode：{}</span> <span class=\"note\">AOSP 功耗模型估算，非实测；device_id＝DeviceID 精确相等／fingerprint_fallback＝DeviceID 全缺时 Build fingerprint 精确相等＋start_clock 锚点</span></p>",
        escape(&r.identity_mode)
    );
    let _ = writeln!(
        h,
        "<div class=\"banner\">负窗注解：{}</div>",
        escape(&r.description)
    );
    let _ = writeln!(
        h,
        "<div class=\"kv\"><div>top_n：{} · snapshot_count：{} · window_count（相邻窗）：{}（全程窗另见下）</div></div>",
        r.top_n, r.snapshot_count, r.window_count
    );
    let win_compare_rows: Vec<crate::svg_charts::HBarItem> = r
        .windows
        .iter()
        .map(|w| {
            let v = w.app_power_sum.unwrap_or(0.0);
            let dur_txt = w
                .duration_realtime_msec
                .map(format_duration_ms)
                .unwrap_or_else(|| "—".to_string());
            crate::svg_charts::HBarItem {
                label: format!(
                    "时窗 {}（快照 {}→{}）",
                    w.index, w.from_snapshot, w.to_snapshot
                ),
                sub_label: format!("窗长 {dur_txt}"),
                value: v,
                value_text: w
                    .app_power_sum
                    .map(format_mah)
                    .unwrap_or_else(|| "—".to_string()),
                color: if w.app_power_sum.is_none() {
                    "#94a3b8".to_string()
                } else {
                    "#d97706".to_string()
                },
            }
        })
        .collect();
    if !win_compare_rows.is_empty() {
        h.push_str("<h3>相邻快照窗总 delta 对比图（Σ per-app mAh，Estimated）</h3>\n<div style=\"margin:8px 0\">");
        h.push_str(&crate::svg_charts::hbar_svg(
            "pw-window-compare",
            "相邻快照窗耗电 delta 对比（mAh）",
            &win_compare_rows,
            960,
        ));
        h.push_str("</div>\n");
    }
    h.push_str("<h3>快照元信息（时间序；身份自描述）</h3>\n");
    h.push_str("<table><thead><tr><th>index</th><th>source_id</th><th>dumpstate_utc_us</th><th>total_realtime_msec</th><th>report_version</th><th>has_pwi_uid</th><th>device_id</th><th>build_fingerprint</th><th>model audit</th></tr></thead><tbody>\n");
    for sn in &r.snapshots {
        let audit_text = sn
            .model_audit
            .as_ref()
            .map(|audit| {
                let mut parts = Vec::new();
                if let Some(ratio) = audit.coverage_ratio {
                    parts.push(format!("coverage={}", format_percent(ratio * 100.0)));
                }
                parts.extend(audit.warnings.iter().map(|w| w.code.clone()));
                parts.extend(audit.component_issues.iter().map(|i| i.code.clone()));
                parts.join(", ")
            })
            .unwrap_or_default();
        let _ = writeln!(
            h,
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            sn.index,
            escape(&sn.source_id),
            opt_i64(sn.dumpstate_utc_us),
            opt_i64(sn.total_realtime_msec),
            opt_i64(sn.report_version),
            sn.has_pwi_uid,
            opt_str(sn.device_id.as_deref()),
            opt_str(sn.build_fingerprint.as_deref()),
            escape(&audit_text)
        );
    }
    h.push_str("</tbody></table>\n</section>\n");
    for w in &r.windows {
        push_window_section(
            &mut h,
            w,
            &format!("时窗 {}（{}）", w.index, escape(&w.kind)),
        );
    }
    push_window_section(&mut h, &r.total, "全程（total_delta，首→末）");
    push_bucket_panel(&mut h, r);
    push_drain_panel(&mut h, r);
    h.push_str("<section>\n<p class=\"note\">守恒参照（L1）：窗 Σper-uid 与 r2(power.use.app_later − power.use.app_earlier) 之差界 0.005×(E+1)（E＝union 实体数）；设备舍入界 L2＝q(a)+q(b) 见负窗注解。本面板仅渲染报告结构，不做内部断言。</p>\n</section>\n");
    h.push_str("</main>\n");
    h.push_str(FOOTER);
    h.push_str("</body>\n</html>\n");
    h
}

/// AggNumber 渲染（Int 整型逐字／Float ryu 最短往返，与 JSON 面构造性一致）。
fn agg(v: bh_query::AggNumber) -> String {
    match v {
        bh_query::AggNumber::Int(i) => i.to_string(),
        bh_query::AggNumber::Float(f) => mah(f),
    }
}

/// P65：加性 drain 面板（B-APP-DRAIN 规则声明/findings/observations/skip 计数；
/// Estimated 非因果注记；mah() ryu 逐字/null「—」；既有面板零改动）。
fn push_drain_panel(h: &mut String, r: &PowerWindowReport) {
    let d = &r.drain;
    h.push_str("<section>\n<h2>B-APP-DRAIN 大值 drain 异常</h2>\n");
    let _ = writeln!(
        h,
        "<p><span class=\"badge nature-estimated\">Estimated</span> <span class=\"note\">{}</span></p>",
        escape(&d.rule.description)
    );
    let _ = writeln!(
        h,
        "<div class=\"banner\">skip 政策：{}</div>",
        escape(&d.rule.skip_policy)
    );
    h.push_str("<div class=\"kv\"><div>阈值（登记常量）：");
    for (k, v) in &d.rule.thresholds {
        let _ = write!(h, "{}={} · ", escape(k), agg(*v));
    }
    h.push_str("</div></div>\n");

    let _ = writeln!(
        h,
        "<h3>findings（绝对档 high；{} 条）</h3>",
        d.findings.len()
    );
    if d.findings.is_empty() {
        h.push_str("<p class=\"note\">无绝对档触发（率&lt;500 mAh/h 或全 skip）。</p>\n");
    } else {
        h.push_str("<table><thead><tr><th>finding_id</th><th>entity_key</th><th>uid</th><th>rate_mah_per_hour (mAh/h)</th><th>consumed_power_mah (mAh)</th><th>duration_realtime_msec</th><th>severity</th><th>consecutive_windows</th><th>window_index</th><th>window_start_us</th></tr></thead><tbody>\n");
        for f in &d.findings {
            let cell = |key: &str| {
                f.observed
                    .get(key)
                    .map(|v| agg(*v))
                    .unwrap_or_else(|| "—".to_string())
            };
            let _ = writeln!(
                h,
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                escape(&f.finding_id),
                escape(&f.entity_key),
                f.uid,
                cell("rate_mah_per_hour"),
                cell("consumed_power_mah"),
                cell("duration_realtime_msec"),
                escape(&f.severity),
                f.consecutive_windows,
                f.evidence.window_index,
                opt_i64(f.evidence.window_start_us)
            );
        }
        h.push_str("</tbody></table>\n");
    }

    let _ = writeln!(
        h,
        "<h3>observations（统计/份额信号，不产 finding；{} 条）</h3>",
        d.observations.len()
    );
    if d.observations.is_empty() {
        h.push_str("<p class=\"note\">无统计/份额信号登记。</p>\n");
    } else {
        h.push_str("<table><thead><tr><th>kind</th><th>window_index</th><th>entity_key</th><th>uid</th><th>rate_mah_per_hour (mAh/h)</th><th>signal</th><th>window_rate_sum</th></tr></thead><tbody>\n");
        for o in &d.observations {
            let _ = writeln!(
                h,
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                escape(&o.kind),
                o.window_index,
                escape(&o.entity_key),
                o.uid,
                mah(o.rate_mah_per_hour),
                mah(o.signal),
                mah(o.window_rate_sum)
            );
        }
        h.push_str("</tbody></table>\n");
    }

    let _ = writeln!(
        h,
        "<div class=\"kv\"><div>skip 计数：null_rate_rows={} · negative_rate_rows={} · zero_rate_rows={} · partial_windows={} · small_queue_windows={} · mad_degenerate_windows={}</div></div>",
        d.skip_counts.null_rate_rows,
        d.skip_counts.negative_rate_rows,
        d.skip_counts.zero_rate_rows,
        d.skip_counts.partial_windows,
        d.skip_counts.small_queue_windows,
        d.skip_counts.mad_degenerate_windows
    );
    h.push_str("<p class=\"note\">率唯一输入取自窗口区间，快照累积值与小时桶值不混入；事实比较·非因果断言；物理合理性不裁定。</p>\n");
    h.push_str("</section>\n");
}

/// P58/57B：加性桶面板（桶域表＋app×bucket 矩阵；mah() ryu 逐字/null「—」；
/// 桶值＝放置窗 delta 之和，非小时消耗估算；use 面/窗 app 表零改动）。
fn push_bucket_panel(h: &mut String, r: &PowerWindowReport) {
    h.push_str("<section>\n<h2>小时桶</h2>\n");
    let _ = writeln!(
        h,
        "<div class=\"kv\"><div>bucketing：kind={} · bucket_us={} · alignment={} · placement={}</div></div>",
        escape(&r.bucketing.kind),
        r.bucketing.bucket_us,
        escape(&r.bucketing.alignment),
        escape(&r.bucketing.placement)
    );
    h.push_str("<p class=\"note\">整窗放置不拆分：桶值＝放置于本桶的窗 delta 之和，非该小时真实消耗估算；仅相邻窗放置（total 不放置）；空桶＝0.0（空集和）；null＝放置窗 PARTIAL_DATA 或该窗无此 app 记录（PARTIAL_DATA）；Top 后分桶（total.apps 幸存行）。</p>\n");
    if r.buckets.is_empty() {
        h.push_str("<p class=\"note\">桶域不可建立（快照 dumpstate 缺失或溢出防御）：空桶列，不猜时间。</p>\n</section>\n");
        return;
    }
    h.push_str("<table><thead><tr><th>index</th><th>from_us</th><th>to_us</th><th>window_indices</th></tr></thead><tbody>\n");
    for b in &r.buckets {
        let wi: Vec<String> = b.window_indices.iter().map(|i| i.to_string()).collect();
        let _ = writeln!(
            h,
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            b.index,
            b.from_us,
            b.to_us,
            wi.join(",")
        );
    }
    h.push_str("</tbody></table>\n");
    match &r.total.apps {
        Some(apps) if !apps.is_empty() => {
            h.push_str("<h3>app×bucket 矩阵（Top 后分桶；total.apps 幸存行）</h3>\n");
            h.push_str("<table><thead><tr><th>rank</th><th>entity_key</th><th>uid</th>");
            for b in &r.buckets {
                let _ = write!(h, "<th>bucket {}</th>", b.index);
            }
            h.push_str("<th>bucket_conservation</th></tr></thead><tbody>\n");
            for a in apps {
                let _ = write!(
                    h,
                    "<tr><td>{}</td><td>{}</td><td>{}</td>",
                    a.rank,
                    escape(&a.entity_key),
                    a.uid
                );
                match &a.bucket_values {
                    Some(vals) => {
                        for v in vals {
                            match v {
                                Some(x) => {
                                    let _ = write!(h, "<td>{}</td>", mah(*x));
                                }
                                None => h.push_str("<td>—</td>"),
                            }
                        }
                    }
                    None => {
                        for _ in &r.buckets {
                            h.push_str("<td>—</td>");
                        }
                    }
                }
                let cons = match &a.bucket_conservation {
                    Some(c) => format!(
                        "sum={} diff={} tol={} pass={}",
                        mah(c.sum),
                        mah(c.diff),
                        mah(c.tolerance),
                        c.pass
                    ),
                    None => "—".to_string(),
                };
                let _ = writeln!(h, "<td>{}</td></tr>", cons);
            }
            h.push_str("</tbody></table>\n");
        }
        _ => h.push_str(
            "<p class=\"note\">total 不可归因（PARTIAL_DATA）：无 app×bucket 矩阵。</p>\n",
        ),
    }
    h.push_str("</section>\n");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        PowerUseApp, PowerUseSkipped, PowerUseWindow, PowerWindowApp, PowerWindowSkipped,
        PowerWindowSnapshot,
    };

    fn use_report() -> PowerUseReport {
        PowerUseReport {
            schema_version: "power-use/v1".to_string(),
            nature: "estimated".to_string(),
            model: "aosp-batterystats".to_string(),
            window: PowerUseWindow {
                kind: "since_charged".to_string(),
                description: "自本次充电以来累计（AOSP STATS_SINCE_CHARGED），非最近/时窗消耗；时窗归因需多快照 delta".to_string(),
                dumpstate_utc_us: None,
                total_realtime_msec: Some(2_434_421),
                report_version: Some(35),
            },
            source_id: "ab".repeat(32),
            top_n: 10,
            app_count: 2,
            apps: vec![
                PowerUseApp {
                    rank: 1,
                    entity_key: "uid|10001|0".to_string(),
                    uid: 10001,
                    packages: vec!["com.example.alpha".to_string()],
                    consumed_power_mah: 94.6,
                    screen_power_mah: None,
                    proportional_smear_mah: None,
                    is_system: None,
                    quality_evidence: None,
                    warnings: None,
                },
                PowerUseApp {
                    rank: 2,
                    entity_key: "uid|10002|0".to_string(),
                    uid: 10002,
                    packages: vec![],
                    consumed_power_mah: 0.0,
                    screen_power_mah: None,
                    proportional_smear_mah: None,
                    is_system: None,
                    quality_evidence: None,
                    warnings: None,
                },
            ],
            app_power_sum: 94.6,
            model_audit: bh_checkin::power::build_power_model_audit(&[], 94.6),
            skipped: None,
        }
    }

    fn win_app(rank: u32, uid: u32, v: f64) -> PowerWindowApp {
        PowerWindowApp {
            rank,
            entity_key: format!("uid|{uid}|0"),
            uid,
            packages: vec![format!("com.example.app{uid}")],
            consumed_power_mah: v,
            // 测试向量：rate 为独立渲染字段（逐字对照判据，不与 consumed 耦合）。
            rate_mah_per_hour: Some(v),
            bucket_values: None,
            bucket_conservation: None,
            bucket_unattributable_reason: None,
        }
    }

    fn window(index: u32, kind: &str, apps: Option<Vec<PowerWindowApp>>) -> PowerWindow {
        let partial = apps.is_none();
        PowerWindow {
            index,
            kind: kind.to_string(),
            from_snapshot: 0,
            to_snapshot: 1,
            from_source_id: "ab".repeat(32),
            to_source_id: "cd".repeat(32),
            from_dumpstate_utc_us: Some(1_000_000),
            to_dumpstate_utc_us: Some(9_705_145_000_000),
            duration_realtime_msec: Some(8_705_145),
            description: "负窗＝估算重分摊（smear），非负消耗；设备舍入界 q(a)+q(b)（L2）"
                .to_string(),
            status: if partial { "PARTIAL_DATA" } else { "ok" }.to_string(),
            app_count: 2,
            apps,
            app_power_sum: if partial { None } else { Some(-5.25) },
            skipped: partial.then(|| PowerWindowSkipped {
                reason_code: "PARTIAL_DATA".to_string(),
                detail: "端点快照无 pwi uid 数据，窗不可归因".to_string(),
            }),
        }
    }

    fn win_report() -> PowerWindowReport {
        PowerWindowReport {
            schema_version: "power-window/v1".to_string(),
            nature: "estimated".to_string(),
            model: "aosp-batterystats".to_string(),
            identity_mode: "fingerprint_fallback".to_string(),
            description: "负窗＝估算重分摊（smear），非负消耗；设备舍入界 q(a)+q(b)（L2）"
                .to_string(),
            top_n: 10,
            snapshot_count: 2,
            window_count: 1,
            snapshots: vec![
                PowerWindowSnapshot {
                    index: 0,
                    source_id: "ab".repeat(32),
                    dumpstate_utc_us: Some(1_000_000),
                    total_realtime_msec: Some(1_000),
                    report_version: Some(35),
                    has_pwi_uid: true,
                    skipped_power_rows: 0,
                    device_id: None,
                    build_fingerprint: Some("HUAWEI/NOH-AN00/HWNOH:12".to_string()),
                    model_audit: None,
                },
                PowerWindowSnapshot {
                    index: 1,
                    source_id: "cd".repeat(32),
                    dumpstate_utc_us: Some(9_705_145_000_000),
                    total_realtime_msec: Some(8_706_145),
                    report_version: Some(35),
                    has_pwi_uid: true,
                    skipped_power_rows: 0,
                    device_id: None,
                    build_fingerprint: Some("HUAWEI/NOH-AN00/HWNOH:12".to_string()),
                    model_audit: None,
                },
            ],
            windows: vec![window(
                0,
                "adjacent_delta",
                Some(vec![win_app(1, 10001, 2.0), win_app(2, 10003, -7.25)]),
            )],
            total: window(
                1,
                "total_delta",
                Some(vec![win_app(1, 10001, 2.0), win_app(2, 10003, -7.25)]),
            ),
            // P58 测试向量：桶域独立构造（本 fixture 快照时间跨度大，置空列；
            // 桶面板渲染另用小型域向量测试）。
            bucketing: crate::PowerWindowBucketing {
                kind: "fixed_hour".to_string(),
                bucket_us: crate::POWER_WINDOW_BUCKET_US,
                alignment: "utc_epoch".to_string(),
                placement: "window_start".to_string(),
            },
            buckets: vec![],
            drain: crate::drain_rule::finalize(crate::drain_rule::DrainState::default()),
        }
    }

    #[test]
    fn bucket_panel_domain_matrix_null_and_empty_domain() {
        // P58：加性桶面板（小型域向量；ryu 逐字/null「—」/空桶 0.0/守恒 cell）。
        let mut r = win_report();
        let h_us = crate::POWER_WINDOW_BUCKET_US;
        r.buckets = vec![
            crate::PowerWindowBucket {
                index: 0,
                from_us: 0,
                to_us: h_us,
                window_indices: vec![0],
            },
            crate::PowerWindowBucket {
                index: 1,
                from_us: h_us,
                to_us: 2 * h_us,
                window_indices: vec![],
            },
        ];
        let apps = r.total.apps.as_mut().unwrap();
        apps[0].bucket_values = Some(vec![Some(2.0), Some(0.0)]);
        apps[0].bucket_conservation = Some(crate::PowerWindowBucketConservation {
            sum: 2.0,
            diff: 0.0,
            tolerance: 0.01,
            pass: true,
        });
        apps[1].bucket_values = Some(vec![None, Some(0.0)]);
        apps[1].bucket_unattributable_reason = Some("PARTIAL_DATA".to_string());
        let html = render_power_window_html(&r);
        assert!(html.contains("小时桶"), "桶面板标题");
        assert!(
            html.contains("<th>index</th><th>from_us</th><th>to_us</th><th>window_indices</th>")
        );
        assert!(html.contains("<td>0</td><td>0</td><td>3600000000</td><td>0</td>"));
        assert!(html.contains("<td>1</td><td>3600000000</td><td>7200000000</td><td></td>"));
        assert!(html.contains("app×bucket 矩阵"));
        assert!(
            html.contains("<td>2.0</td><td>0.0</td>"),
            "ryu 逐字＋空桶 0.0"
        );
        assert!(html.contains("<td>—</td><td>0.0</td>"), "null「—」");
        assert!(html.contains("sum=2.0 diff=0.0 tol=0.01 pass=true"));
        // 空域注记（win_report 默认 buckets 空）。
        let empty = render_power_window_html(&win_report());
        assert!(empty.contains("桶域不可建立"));
        // use 面零改动：use 报告无桶面板。
        let u = render_power_use_html(&use_report());
        assert!(!u.contains("小时桶"), "use 面零改动");
    }

    #[test]
    fn escape_all_special_chars_no_injection() {
        let mut r = use_report();
        r.apps[0].packages = vec!["a&b<c>d\"e'f<script>alert(1)</script>".to_string()];
        r.apps[0].entity_key = "uid|&<>\"'|0".to_string();
        let html = render_power_use_html(&r);
        assert!(html.contains("a&amp;b&lt;c&gt;d&quot;e&#39;f&lt;script&gt;"));
        assert!(!html.contains("<script>"), "注入必须被转义");
        assert!(html.contains("uid|&amp;&lt;&gt;&quot;&#39;|0"));
    }

    #[test]
    fn escape_ampersand_first_no_double_escape() {
        assert_eq!(escape("&lt;"), "&amp;lt;");
        assert_eq!(escape("&"), "&amp;");
        assert_eq!(escape("plain"), "plain");
    }

    #[test]
    fn double_render_byte_identical() {
        let r = use_report();
        assert_eq!(render_power_use_html(&r), render_power_use_html(&r));
        let w = win_report();
        assert_eq!(render_power_window_html(&w), render_power_window_html(&w));
    }

    #[test]
    fn self_contained_no_js_no_external_resources() {
        for html in [
            render_power_use_html(&use_report()),
            render_power_window_html(&win_report()),
        ] {
            assert!(html.starts_with("<!DOCTYPE html>\n<html lang=\"zh-CN\">"));
            assert!(html.contains(
                "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data:"
            ));
            assert!(!html.contains("<script"));
            assert!(!html.contains("http://"));
            assert!(!html.contains("https://"));
            assert!(html.contains("不含当前时间、随机 ID 或机器绝对路径"));
        }
    }

    #[test]
    fn power_use_banner_verbatim_and_estimated_badge() {
        let r = use_report();
        let html = render_power_use_html(&r);
        assert!(html.contains(&r.window.description), "累计语义 banner 逐字");
        assert!(html.contains("nature-estimated"));
        assert!(html.contains("Estimated"));
        assert!(html.contains("94.6"));
        assert!(html.contains("com.example.alpha"));
        assert!(html.contains("—"), "dumpstate null 显式「—」");
    }

    #[test]
    fn power_use_skipped_explicit_not_zero_guess() {
        let mut r = use_report();
        r.apps.clear();
        r.app_count = 0;
        r.app_power_sum = 0.0;
        r.skipped = Some(PowerUseSkipped {
            reason_code: "INSUFFICIENT_SAMPLES".to_string(),
            detail: "无 pwi uid 行".to_string(),
        });
        let html = render_power_use_html(&r);
        assert!(html.contains("INSUFFICIENT_SAMPLES"));
        assert!(html.contains("无 pwi uid 行"));
        assert!(
            !html.contains("consumed_power_mah (mAh)"),
            "空面不渲染 Top 表"
        );
    }

    #[test]
    fn negative_value_styling_and_identity_badge() {
        let html = render_power_window_html(&win_report());
        assert!(html.contains("<td class=\"neg\">-7.25</td>"));
        assert!(html.contains("identity_mode：fingerprint_fallback"));
        assert!(html.contains("负窗＝估算重分摊"), "负窗注解 banner 逐字");
        assert!(html.contains("全程（total_delta，首→末）"));
        assert!(html.contains("2h25m05s"), "窗长 h/m/s 确定性注解");
        assert!(html.contains("HUAWEI/NOH-AN00/HWNOH:12"));
    }

    #[test]
    fn partial_data_null_note_no_table() {
        let mut r = win_report();
        r.windows = vec![window(0, "adjacent_delta", None)];
        r.total = window(1, "total_delta", None);
        let html = render_power_window_html(&r);
        assert!(html.contains("PARTIAL_DATA"));
        assert!(html.contains("端点快照无 pwi uid 数据，窗不可归因"));
        assert!(html.contains("不猜 0"));
        assert!(
            !html.contains("consumed_power_mah (mAh)"),
            "PARTIAL_DATA 窗无 Top 表"
        );
        assert!(html.contains("<td>—</td>"), "app_power_sum null 显式「—」");
    }

    #[test]
    fn duration_negative_faithful_and_null_dash() {
        assert_eq!(duration_note(Some(8_705_145)), "2h25m05s");
        assert_eq!(duration_note(Some(-1_000)), "-0h00m01s");
        assert_eq!(duration_note(None), "—");
        assert_eq!(duration_note(Some(0)), "0h00m00s");
    }

    #[test]
    fn mah_shortest_roundtrip_matches_json() {
        // serde_json ryu 最短往返（P50 弃 {} Display：对 14.996 输出非最短形；
        // P54 弃 {:?} Debug：<1e-4 指数记法漂移，见 mah_json_notation_boundary）。
        assert_eq!(mah(-7.25), "-7.25");
        assert_eq!(mah(0.0), "0.0");
        assert_eq!(mah(15.0), "15.0");
        assert_eq!(mah(14.996), "14.996");
        assert_eq!(mah(197.1029768), "197.1029768");
        assert_eq!(mah(94.6), "94.6");
    }

    #[test]
    fn mah_json_notation_boundary() {
        // P54/F1：{:?} Debug 对 <1e-4 输出指数记法（0.0000489→4.89e-5），与 ryu
        // 十进制逐字分歧（P53 真机 5/704 单元格，数值位级无损）；≥1e16 边界本批
        // 实证亦分歧（Debug 1e16 vs serde_json 1e+16）。mah＝serde_json ryu →
        // 构造性逐字一致；边界值域 ≥6＋回归。
        for v in [
            0.0000489,
            1e-5,
            9.999e-5,
            1e16,
            1.5e16,
            -0.0000489,
            0.0,
            -0.0,
            94.0,
            14.996,
            14.995999999999999,
        ] {
            assert_eq!(mah(v), serde_json::to_string(&v).unwrap(), "ryu 逐字 {v}");
        }
        // 已知锚点字面量（P53 真机触发值＋P50 两连坑值＋边界记法文档化）。
        assert_eq!(mah(0.0000489), "0.0000489");
        assert_eq!(mah(-0.0000489), "-0.0000489");
        assert_eq!(mah(1e-5), "0.00001");
        assert_eq!(mah(9.999e-5), "0.00009999");
        assert_eq!(mah(1e16), "1e+16");
        assert_eq!(mah(1.5e16), "1.5e+16");
        assert_eq!(mah(0.0), "0.0");
        assert_eq!(mah(-0.0), "-0.0");
        assert_eq!(mah(94.0), "94.0");
        assert_eq!(mah(14.996), "14.996");
        assert_eq!(mah(14.995999999999999), "14.995999999999999");
    }

    #[test]
    fn mah_nonfinite_corner_preserves_legacy_notation() {
        // P54 验收反驳 R1：非有限 corner（巨值求和溢出理论可达）保留 P50 时代
        // {:?} 行为，不 panic；JSON 面对该报告本就序列化失败，无逐字一致对象。
        assert_eq!(mah(f64::INFINITY), "inf");
        assert_eq!(mah(f64::NEG_INFINITY), "-inf");
        assert_eq!(mah(f64::NAN), "NaN");
    }

    #[test]
    fn window_rate_column_verbatim_and_null_dash() {
        // P57：窗表加性 rate 列（ryu 逐字；null「—」）；use 面无 rate 列（加性边界）。
        let mut r = win_report();
        r.windows[0].apps.as_mut().unwrap()[0].rate_mah_per_hour = Some(0.0000489);
        r.windows[0].apps.as_mut().unwrap()[1].rate_mah_per_hour = None;
        let html = render_power_window_html(&r);
        assert!(html.contains("rate_mah_per_hour (mAh/h)"), "rate 列表头");
        assert!(html.contains("<td>0.0000489</td>"), "tiny rate ryu 逐字");
        assert!(html.contains("<td>—</td>"), "rate null 显式「—」");
        assert!(
            html.contains("rate＝consumed÷realtime 窗长"),
            "realtime 口径注记"
        );
        let u = render_power_use_html(&use_report());
        assert!(!u.contains("rate_mah_per_hour"), "use 面零改动");
    }
}
