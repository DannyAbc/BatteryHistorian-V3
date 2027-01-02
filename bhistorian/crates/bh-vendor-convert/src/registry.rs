//! 解码器注册表：新增格式族 = 注册一个 [`Decoder`]，不改组装器与摄入内核。

use crate::clock::Zone;
use crate::decoders::xiaomi_board::XiaomiBoard;
use crate::decoders::xiaomi_greezer::XiaomiGreezer;
use crate::decoders::xiaomi_mca::XiaomiMca;
use crate::decoders::xiaomi_smartpower::XiaomiSmartpower;
use crate::decoders::xiaomi_thermal_csv::XiaomiThermalCsv;
use crate::error::ConvertError;
use crate::input::InputBundle;
use crate::ir::IrBundle;
use crate::probe::{FamilyHit, FamilyStatus};

/// 格式族解码器接口（07 §8）。
pub trait Decoder: Sync {
    /// 格式族标识，如 `xiaomi.mca`。
    fn family(&self) -> &'static str;
    /// 该族对应的 `vendor_id`。
    fn vendor_id(&self) -> &'static str;
    /// 该族数据来自 bugreport 内的哪个厂商私有产物（provenance.section_name）。
    fn section_name(&self) -> &'static str;
    /// 内容签名探测（只读成员名与表头/签名行，不依赖机型）。
    fn probe(&self, bundle: &InputBundle) -> FamilyHit;
    /// 解码。输入含本地时间源而未提供时区时返回退出码 2（不做默认时区）。
    fn decode(&self, bundle: &InputBundle, zone: Option<&Zone>) -> Result<IrBundle, ConvertError>;
}

/// 全部已实现的解码器（顺序稳定）。
pub fn decoders() -> Vec<Box<dyn Decoder>> {
    vec![
        Box::new(XiaomiMca),
        Box::new(XiaomiBoard),
        Box::new(XiaomiThermalCsv),
        Box::new(XiaomiSmartpower),
        Box::new(XiaomiGreezer),
    ]
}

/// 对输入逐一探测，只返回非 Absent 的族，按注册顺序。
pub fn probe_all(bundle: &InputBundle) -> Vec<FamilyHit> {
    let mut hits: Vec<_> = decoders()
        .iter()
        .map(|d| d.probe(bundle))
        .filter(|h| h.status != FamilyStatus::Absent)
        .collect();
    let sources: Vec<_> = bundle
        .files
        .iter()
        .filter(|f| crate::input::is_miui_power_asset_name(&f.name))
        .map(|f| crate::probe::SourceEvidence {
            name: f.name.clone(),
            kind: "miui_power_asset",
            bytes: f.bytes.len(),
            rows: 0,
            sha256_16: bh_vendor::sha256_hex(&f.bytes)[..16].to_string(),
            header_ok: false,
        })
        .collect();
    if !sources.is_empty() {
        hits.push(FamilyHit {
            family: "xiaomi.miui_power_assets",
            status: FamilyStatus::Unsupported,
            evidence: vec![
                "发现 MIUI 功耗资产；尚无已取证的解码器，不生成时段 mAh 归因".to_string(),
            ],
            sources,
        });
    }
    hits
}
