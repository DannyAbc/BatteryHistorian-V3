//! `bh-vendor-convert`：契约外参考转换器的命令行入口（07 §8）。
//!
//! ```text
//! bh-vendor-convert probe   <input>
//! bh-vendor-convert convert <input> --out <sidecar.json> --report <report.json>
//!                           --sample-origin <id> [--timezone <IANA>] [--collected-at <UTC>]
//! ```
//!
//! `<input>`：bugreport zip、`charge_logger.tar` 或解包目录。
//! 退出码：0 成功或未发现格式族；2 用法/IO/缺参数/超限；3 发现格式族但无可解码数据；
//! 4 契约自检失败。stdout 只输出 JSON，人可读消息走 stderr。

use std::path::{Path, PathBuf};

use bh_vendor_convert::assembler::{assemble, ProvenanceSpec};
use bh_vendor_convert::clock::Zone;
use bh_vendor_convert::error::ConvertError;
use bh_vendor_convert::exit_code;
use bh_vendor_convert::input::load_input;
use bh_vendor_convert::registry::{decoders, probe_all};
use bh_vendor_convert::report::{
    write_json, Assumptions, ConvertReport, FamilyReport, InputReport, ProbeOutput, SidecarReport,
    PROBE_FORMAT,
};
use bh_vendor_convert::CONVERTER_VERSION;

const USAGE: &str = "用法:\n  bh-vendor-convert probe <input>\n  bh-vendor-convert convert <input> --out <sidecar.json> --report <report.json> --sample-origin <id> [--timezone <IANA>] [--collected-at <YYYY-MM-DDTHH:MM:SSZ>]\n\n<input>: bugreport zip、charge_logger.tar 或解包目录";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(run(&args));
}

fn usage(message: impl Into<String>) -> ConvertError {
    ConvertError::usage(format!("{}\n{USAGE}", message.into()))
}

fn run(args: &[String]) -> i32 {
    let result = match args.first().map(String::as_str) {
        None => Err(usage("缺少子命令")),
        Some("probe") => cmd_probe(&args[1..]),
        Some("convert") => cmd_convert(&args[1..]),
        Some("--version" | "-V") => {
            println!("bh-vendor-convert {CONVERTER_VERSION}");
            Ok(exit_code::OK)
        }
        Some("--help" | "-h" | "help") => {
            println!("{USAGE}");
            Ok(exit_code::OK)
        }
        Some(other) => Err(usage(format!("未知子命令 {other:?}"))),
    };
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error {}: {}", e.code, e.message);
            e.code
        }
    }
}

/// 解析后的命令行：位置参数与 `--key value` / `--key=value` 旗标（后者覆盖前者）。
struct Options {
    positional: Vec<String>,
    flags: Vec<(String, String)>,
}

fn parse_options(args: &[String], known: &[&str]) -> Result<Options, ConvertError> {
    let mut opts = Options {
        positional: Vec::new(),
        flags: Vec::new(),
    };
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--" {
            opts.positional.extend(args[i + 1..].iter().cloned());
            break;
        }
        if let Some(rest) = a.strip_prefix("--") {
            let (key, inline) = match rest.split_once('=') {
                Some((k, v)) => (k.to_string(), Some(v.to_string())),
                None => (rest.to_string(), None),
            };
            if !known.contains(&key.as_str()) {
                return Err(usage(format!("未知选项 --{key}")));
            }
            let value = match inline {
                Some(v) => v,
                None => {
                    i += 1;
                    args.get(i)
                        .cloned()
                        .ok_or_else(|| usage(format!("--{key} 需要一个值")))?
                }
            };
            opts.flags.push((key, value));
        } else if a.starts_with('-') && a.len() > 1 {
            return Err(usage(format!("未知选项 {a}")));
        } else {
            opts.positional.push(a.clone());
        }
        i += 1;
    }
    Ok(opts)
}

impl Options {
    fn flag(&self, key: &str) -> Option<&str> {
        self.flags
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    fn flag_required(&self, key: &str) -> Result<&str, ConvertError> {
        self.flag(key)
            .ok_or_else(|| usage(format!("缺少必需选项 --{key}")))
    }

    fn input(&self) -> Result<&str, ConvertError> {
        match self.positional.as_slice() {
            [one] => Ok(one.as_str()),
            [] => Err(usage("缺少 <input>")),
            _ => Err(usage("只能有一个 <input>")),
        }
    }
}

fn to_json<T: serde::Serialize>(value: &T) -> Result<String, ConvertError> {
    serde_json::to_string_pretty(value)
        .map_err(|e| ConvertError::self_check(format!("JSON 序列化失败: {e}")))
}

fn cmd_probe(args: &[String]) -> Result<i32, ConvertError> {
    let opts = parse_options(args, &[])?;
    let bundle = load_input(Path::new(opts.input()?))?;
    let hits = probe_all(&bundle);
    let out = ProbeOutput {
        format: PROBE_FORMAT,
        converter_version: CONVERTER_VERSION,
        status: if hits.is_empty() {
            "no_family_found"
        } else {
            "probed"
        },
        input: InputReport::new(&bundle),
        families: hits.iter().map(FamilyReport::from).collect(),
    };
    println!("{}", to_json(&out)?);
    Ok(exit_code::OK)
}

/// `--collected-at` 只接受秒精度 UTC（`YYYY-MM-DDTHH:MM:SSZ`），避免把本地时间当 UTC 写进契约。
fn validate_collected_at(value: &str) -> Result<(), ConvertError> {
    let b = value.as_bytes();
    let digit_at = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
    let ok = b.len() == 20
        && value.ends_with('Z')
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b'T'
        && b[13] == b':'
        && b[16] == b':'
        && (0..20).all(|i| matches!(i, 4 | 7 | 10 | 13 | 16 | 19) || digit_at(i));
    if ok {
        Ok(())
    } else {
        Err(usage(format!(
            "--collected-at 格式应为 YYYY-MM-DDTHH:MM:SSZ，得到 {value:?}"
        )))
    }
}

/// 解码/组装失败：用法类错误（退出码 2）不写任何文件；其余把失败报告落盘后返回退出码。
fn on_decode_error(
    bundle: &bh_vendor_convert::input::InputBundle,
    hits: &[bh_vendor_convert::probe::FamilyHit],
    assumptions: Assumptions,
    report_path: &Path,
    e: ConvertError,
) -> Result<i32, ConvertError> {
    // 走 Ok(code) 返回，run() 不会再打印，所以这里把原因写到 stderr。
    eprintln!("error {}: {}", e.code, e.message);
    if e.code == exit_code::USAGE {
        return Ok(e.code);
    }
    write_json(
        report_path,
        &ConvertReport::failure(bundle, hits, assumptions, &e),
    )?;
    Ok(e.code)
}

fn cmd_convert(args: &[String]) -> Result<i32, ConvertError> {
    let opts = parse_options(
        args,
        &["out", "report", "timezone", "sample-origin", "collected-at"],
    )?;
    let input = opts.input()?;
    let out_path = PathBuf::from(opts.flag_required("out")?);
    let report_path = PathBuf::from(opts.flag_required("report")?);
    let sample_origin = opts.flag_required("sample-origin")?;
    if sample_origin.trim().is_empty() || sample_origin.split_whitespace().count() != 1 {
        return Err(usage("--sample-origin 不能为空或含空白字符"));
    }
    if let Some(c) = opts.flag("collected-at") {
        validate_collected_at(c)?;
    }
    let zone = opts.flag("timezone").map(Zone::parse).transpose()?;
    let bundle = load_input(Path::new(input))?;
    let hits = probe_all(&bundle);
    if hits.is_empty() {
        let out = ProbeOutput {
            format: PROBE_FORMAT,
            converter_version: CONVERTER_VERSION,
            status: "no_family_found",
            input: InputReport::new(&bundle),
            families: Vec::new(),
        };
        println!("{}", to_json(&out)?);
        eprintln!("未发现可识别的格式族: {}", bundle.label);
        return Ok(exit_code::OK);
    }
    if hits[0].status == bh_vendor_convert::probe::FamilyStatus::Unsupported {
        return Err(ConvertError::undecodable(format!(
            "{} 资产已发现，但没有已取证的解码器；不生成 mAh 归因",
            hits[0].family
        )));
    }
    let family = hits[0].family;
    let Some(decoder) = decoders().into_iter().find(|d| d.family() == family) else {
        return Err(ConvertError::self_check(format!(
            "格式族 {family} 没有已注册的解码器"
        )));
    };
    let mut assumptions = Assumptions {
        vendor_id: decoder.vendor_id().to_string(),
        sample_origin: sample_origin.to_string(),
        timezone: zone.as_ref().map(|z| z.name.clone()),
        timezone_origin: zone.as_ref().map(|_| "cli"),
        collected_at: None,
        collected_at_origin: None,
    };
    let ir = match decoder.decode(&bundle, zone.as_ref()) {
        Ok(ir) => ir,
        Err(e) => return on_decode_error(&bundle, &hits, assumptions, &report_path, e),
    };
    let spec = ProvenanceSpec {
        vendor_id: decoder.vendor_id(),
        sample_origin,
        collected_at: opts.flag("collected-at"),
        section_name: decoder.section_name(),
    };
    let assembled = match assemble(&ir, &spec) {
        Ok(a) => a,
        Err(e) => return on_decode_error(&bundle, &hits, assumptions, &report_path, e),
    };
    // 写盘前自检：sidecar 必须能被工具侧的同一套校验接受（ADR-D6 注记：产物仍按不可信数据校验）。
    let mut bytes = serde_json::to_vec(&assembled.document)
        .map_err(|e| ConvertError::self_check(format!("sidecar 序列化失败: {e}")))?;
    bytes.push(b'\n');
    let ingest = bh_vendor::ingest_bytes(&bytes, bh_vendor::VENDOR_MAX_FILE_BYTES)
        .map_err(|e| ConvertError::self_check(format!("sidecar 未通过契约自检，拒绝写出: {e}")))?;
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(&out_path, &bytes)?;
    let samples: usize = assembled
        .document
        .series
        .iter()
        .map(|s| s.samples.len())
        .sum();
    let sidecar = SidecarReport {
        bytes: bytes.len(),
        sha256: bh_vendor::sha256_hex(&bytes),
        source_id: ingest.source_id,
        series: assembled.document.series.len(),
        samples,
    };
    assumptions.collected_at = Some(assembled.collected_at.clone());
    assumptions.collected_at_origin = Some(assembled.collected_at_origin);
    let mut extra_warnings: Vec<String> = assembled
        .dropped_empty
        .iter()
        .map(|m| format!("series {m} 无样本，已丢弃"))
        .collect();
    if assembled.sampled {
        extra_warnings
            .push("sidecar 超过 8 MiB 预算，已执行时间桶降采样并以 PARTIAL_DATA 标记".to_string());
    }
    let report = ConvertReport::success(
        &bundle,
        &hits,
        assumptions,
        &ir,
        &assembled.outcomes,
        extra_warnings,
        sidecar.clone(),
    );
    write_json(&report_path, &report)?;
    println!(
        "{}",
        to_json(&serde_json::json!({
            "status": "ok",
            "family": family,
            "sidecar": sidecar,
            "report": report_path.display().to_string(),
        }))?
    );
    Ok(exit_code::OK)
}
