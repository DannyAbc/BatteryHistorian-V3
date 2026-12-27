//! wakeupreason —— 冻结 `wakeupreason.FindSubsystem` 与 presenter 名称装饰闭包
//! （P21c／M1-7）。
//!
//! 语义来源（只读协议，逐行等价）：
//! - `wakeupreason/wakeup_reason.go:25-315`：四设备映射表、`IsSupportedDevice`、
//!   `FindSubsystem`；
//! - `presenter/presenter.go:789-823`：`Abort:` 前缀跳过、unknown warning、
//!   错误收集、`name=decoded (raw)`／`title=raw` 装饰。
//!
//! 本模块只做名称解码，不产生 records/v1 记录；解码结果是独立展示投影
//! （`wakeupreason-csv/v1`）的语义来源。

/// 缺 SPMI change 的子系统标记（wakeup_reason.go:26）。
pub const MISSING_SPMI: &str = "missing-spmi-change";
/// 应忽略的中断子系统标记（wakeup_reason.go:27）。
pub const IGNORE_SUBSYSTEM: &str = "Ignore";
/// 格式错误前缀（wakeup_reason.go:28）。
pub const REASON_FORMAT_ERR: &str = "wakeup_reason format error";

/// Nexus 6（shamu）的中断 → 子系统映射（wakeup_reason.go:51-81，29 项）。
const WAKEUP_REASON_N6: &[(&str, &str)] = &[
    ("104$MDSS", "Display-Most_likely_HDMI"),
    ("165$msm_dwc3", "USB"),
    ("188$qcom,smd-adsp", "sensors-Mostly_lift_to wake"),
    ("216$tsens_interrupt", "Thermal-threshold_exceeded"),
    ("417$qpnp_kpdpwr_status", "pwr_button"),
    ("418$qpnp_resin_status", "volume_down_button"),
    ("421$pma8084_tz", "thermal-PMIC_temperature_alarm"),
    ("424$qpnp_adc_tm_high_interrupt", "Thermal-QPNP_therm_high"),
    ("425$qpnp_adc_tm_low_interrupt", "Thermal-QPNP_therm_low"),
    ("426$qpnp_rtc_alarm", "rtc_alarm"),
    ("428$wcd9xxx", "Audio_codec"),
    ("429$dwc3_msm_pmic_id", "USB_OTG-ID_interrupt"),
    ("430$mxhci_hsic_wakeup", "Modem"),
    ("431$mdm errfatal", "Modem"),
    ("432$mdm status", "Modem"),
    ("433$mdm pbl ready", "Modem"),
    ("436$bluetooth hostwake", "bluetooth"),
    ("437$smb135x_chg_stat_irq", "Charger_irq-_usb_plug_in"),
    ("438$max170xx_battery", "Fuel_gauge"),
    ("440$bcm2079x", "NFC"),
    ("441$msm_pcie_host_wake", "wifi"),
    ("582$hs_det", "Headset_detection"),
    ("584$volume_up", "volume_up"),
    (
        "585$he_north",
        "Hall_effect_sensor-Smart_Cover_state_change",
    ),
    (
        "586$he_south",
        "Hall_effect_sensor-Smart_Cover_state_change",
    ),
    ("200$qcom,smd-rpm", IGNORE_SUBSYSTEM),
    ("222$fc4cf000.qcom,spmi", MISSING_SPMI),
    ("203$fc4281d0.qcom,mpm", IGNORE_SUBSYSTEM),
    ("240$msmgpio", IGNORE_SUBSYSTEM),
];

/// Nexus 5（hammerhead）的映射（wakeup_reason.go:84-117，32 项）。
const WAKEUP_REASON_N5: &[(&str, &str)] = &[
    ("57$qcom,smd-modem", "modem"),
    ("58$qcom,smsm-modem", "modem"),
    ("104$MDSS", "Display-Most_likely_HDMI"),
    ("165$msm_dwc3", "USB"),
    ("188$qcom,smd-adsp", "sensors-Mostly_lift_to wake"),
    ("216$tsens_interrupt", "Thermal-threshold_exceeded"),
    ("288$wcd9xxx", "Audio_Codec"),
    ("289$bcmsdh_sdmmc", "Wifi"),
    ("290$pm8841_tz", "Thermal-qpnp_temperature_alarm"),
    ("291$pm8941_tz", "Thermal-qpnp_temperature_alarm"),
    ("292$qpnp_kpdpwr_status", "pwr_button"),
    ("301$qpnp_rtc_alarm", "rtc_alarm"),
    (
        "304$qpnp_adc_tm_interrupt",
        "Thermal-qpnp_temperature_alarm",
    ),
    ("305$qpnp_adc_tm_high_interrupt", "Thermal-QPNP_therm_high"),
    ("306$qpnp_adc_tm_low_interrupt", "Thermal-QPNP_therm_low"),
    ("310$maxim_max1462x.81", "Headset_detection"),
    ("311$maxim_max1462x.81", "Headset_detection"),
    ("312$bluetooth hostwake", "bluetooth"),
    (
        "317$earjack_debugger_trigger",
        "Audio_jack_cable_state_change",
    ),
    ("318$volume_up", "volume_up"),
    ("319$volume_down", "volume_down"),
    ("329$anx7808", "USB_cable_insert-slimport"),
    ("338$bq24192_irq", "USB_charger_chip"),
    ("350$bq51013b", "USB_charger_chip"),
    ("360$bcm2079x", "NFC"),
    ("361$MAX17048_Alert", "Fuel_gauge"),
    ("362$s3350", "Touch_Screen"),
    ("587$cover-switch", "Smart_cover"),
    ("200$qcom,smd-rpm", IGNORE_SUBSYSTEM),
    ("222$fc4cf000.qcom,spmi", MISSING_SPMI),
    ("203$fc4281d0.qcom,mpm", IGNORE_SUBSYSTEM),
    ("240$msmgpio", IGNORE_SUBSYSTEM),
];

/// Nexus 5x（bullhead）的映射（wakeup_reason.go:119-181，61 项）。
const WAKEUP_REASON_N5X: &[(&str, &str)] = &[
    ("1$usbin-uv$USB charger", "input voltage low"),
    ("2$usbin-ov$USB charger", "input voltage high"),
    ("3$usbin-src-det$USB charger", "input detection complete"),
    ("4$otg-fail$USB charger", "otg fail interrupt"),
    ("5$otg-oc", "USB charger - otg over current"),
    (
        "6$aicl-done",
        "USB charger - input current limit detection done",
    ),
    ("7$batt-missing", "USB charger - battery missing"),
    (
        "8$chg-rechg-thr",
        "USB charger - battery voltage below resume voltage",
    ),
    (
        "9$chg-taper-thr",
        "USB charger - battery charging transition to taper charge",
    ),
    ("10$chg-tcc-thr", "USB charger - charging completed"),
    ("11$batt-warm", "USB charger - battery warm"),
    ("12$batt-cold", "USB charger - battery cold"),
    ("13$batt-cool", "USB charger - battery cold"),
    (
        "15$bcl_vbat_interrupt",
        "battery status monitoring - voltage limit interrupt",
    ),
    ("58$qcom,smsm-modem", "modem"),
    ("115$MDSS", "Display-Most_likely_HDMI"),
    ("188$qcom,smd-adsp", "sensors-Mostly_lift_to wake"),
    ("212$msm_dwc3", "USB"),
    ("216$tsens_interrupt", "Thermal-threshold_exceeded"),
    ("332$sps", "modem"),
    ("448$msm_hs_wakeup", "bluetooth"),
    ("449$pm8994_tz", "sensors_subsystem - alarm"),
    (
        "450$qpnp_kpdpwr_status",
        "power button press - qpnp-power-on - AP",
    ),
    ("451$qpnp_resin_status", "PMIC reset - qpnp-power-on - AP"),
    (
        "452$qpnp_kpdpwr_bark",
        "qpnp-power-on - bark interrupt - AP",
    ),
    (
        "454$qpnp_kpdpwr_resin_bark",
        "qpnp-power-on - bark interrupt - AP",
    ),
    ("457$qpnp_adc_tm_high_interrupt", "Thermal-QPNP_therm_high"),
    ("458$qpnp_adc_tm_low_interrupt", "Thermal-QPNP_therm_low"),
    ("459$qpnp_rtc_alarm", "rtc_alarm"),
    (
        "460$bcl_ibat_interrupt",
        "battery status monitoring - current limit interrupt",
    ),
    ("464$chg-error", "Battery charging error"),
    (
        "468$chg-p2f-thr",
        "Battery charger interrupt - fast charge threshold",
    ),
    (
        "469$batt-hot",
        "Battery charger interrupt - battery temp high",
    ),
    (
        "470$batt-low",
        "Battery charger interrupt - battery temp low",
    ),
    (
        "473$dcin-uv",
        "Battery charger interrupt - DC input voltage low",
    ),
    (
        "475$power-ok",
        "Battery charger interrupt - charger switcher on/off",
    ),
    (
        "476$temp-shutdown",
        "Battery charger interrupt - charger chip hot",
    ),
    (
        "477$safety-timeout",
        "Battery charger interrupt - safety-timeout",
    ),
    ("483$full-soc", "fuel gauge - battery full"),
    ("484$empty-soc", "fuel gauge - battery empty"),
    ("485$delta-soc", "fuel gauge - battery level changed"),
    (
        "486$first-est-done",
        "fuel gauge - battery level first estimation done",
    ),
    ("491$vbatt-low", "fuel gauge - battery voltage low"),
    ("495$batt-missing", "fuel gauge - battery missing"),
    ("497$mem-avail", "fuel gauge interrupt"),
    (
        "499$qpnp_wled_sc_irq",
        "backlight wled short circuit interrupt",
    ),
    ("500$qpnp_sc_irq", "backlight short circuit interrupt"),
    ("502$wcd9xxx", "audio codec - earjack insert/remove"),
    ("504$synaptics_rmi4_i2c", "touchscreen interrupt"),
    ("505$fusb301_int_irq", "USB Type-C controller interrupt"),
    ("506$pn548", "nfc interrupt"),
    ("507$msm_pcie_wake", "wifi interrupt"),
    ("604$spi1.2", "finger print sensor"),
    ("605$spi7.0", "nanohub - sensors"),
    ("670$volume_up", "volume_up button"),
    ("200$qcom,smd-rpm", IGNORE_SUBSYSTEM),
    ("203$fc4281d0.qcom,mpm", IGNORE_SUBSYSTEM),
    ("240$fd510000.pinctrl", IGNORE_SUBSYSTEM),
    ("222$fc4cf000.qcom,spmi", MISSING_SPMI),
    ("57$qcom,smd-modem", IGNORE_SUBSYSTEM),
    ("605$nanohub-irq1", "nanohub-mostly_lift_to_wake"),
];

/// Nexus 6p（angler）的映射（wakeup_reason.go:183-247，63 项）。
const WAKEUP_REASON_N6P: &[(&str, &str)] = &[
    ("1$usbin-uv$USB charger", "input voltage low"),
    ("2$usbin-ov$USB charger", "input voltage high"),
    ("3$usbin-src-det$USB charger", "input detection complete"),
    ("4$otg-fail$USB charger", "otg fail interrupt"),
    ("5$otg-oc", "USB charger - otg over current"),
    (
        "6$aicl-done",
        "USB charger - input current limit detection done",
    ),
    ("7$batt-missing", "USB charger - battery missing"),
    (
        "8$chg-rechg-thr",
        "USB charger - battery voltage below resume voltage",
    ),
    (
        "9$chg-taper-thr",
        "USB charger - battery charging transition to taper charge",
    ),
    ("10$chg-tcc-thr", "USB charger - charging completed"),
    ("11$batt-warm", "USB charger - battery warm"),
    ("12$batt-cold", "USB charger - battery cold"),
    ("13$batt-cool", "USB charger - battery cold"),
    (
        "15$bcl_vbat_interrupt",
        "battery status monitoring - voltage limit interrupt",
    ),
    ("58$qcom,smsm-modem", "modem"),
    ("115$MDSS", "Display-Most_likely_HDMI"),
    ("188$qcom,smd-adsp", "sensors-Mostly_lift_to wake"),
    ("212$msm_dwc3", "USB"),
    ("216$tsens_interrupt", "Thermal-threshold_exceeded"),
    ("332$sps", "modem"),
    ("449$wcd9xxx", "audio codec - earjack insert/remove"),
    (
        "451$qpnp_kpdpwr_status",
        "power button press - qpnp-power-on - AP",
    ),
    ("452$qpnp_resin_status", "PMIC reset - qpnp-power-on - AP"),
    (
        "454$qpnp_kpdpwr_resin_bark",
        "qpnp-power-on - bark interrupt - AP",
    ),
    ("457$qpnp_adc_tm_high_interrupt", "Thermal-QPNP_therm_high"),
    ("458$qpnp_adc_tm_low_interrupt", "Thermal-QPNP_therm_low"),
    ("459$qpnp_rtc_alarm", "rtc_alarm"),
    (
        "460$bcl_ibat_interrupt",
        "battery status monitoring - current limit interrupt",
    ),
    ("462$qpnp_vadc_high_interrupt", "QPNP-Voltage_high"),
    ("463$qpnp_vadc_low_interrupt", "QPNP-Voltage_low"),
    ("464$chg-error", "Battery charging error"),
    (
        "468$chg-p2f-thr",
        "Battery charger interrupt - fast charge threshold",
    ),
    (
        "469$batt-hot",
        "Battery charger interrupt - battery temp high",
    ),
    (
        "470$batt-low",
        "Battery charger interrupt - battery temp low",
    ),
    (
        "473$dcin-uv",
        "Battery charger interrupt - DC input voltage low",
    ),
    (
        "475$power-ok",
        "Battery charger interrupt - charger switcher on/off",
    ),
    (
        "476$temp-shutdown",
        "Battery charger interrupt - charger chip hot",
    ),
    (
        "477$safety-timeout",
        "Battery charger interrupt - safety-timeout",
    ),
    ("483$full-soc", "fuel gauge - battery full"),
    ("484$empty-soc", "fuel gauge - battery empty"),
    ("485$delta-soc", "fuel gauge - battery level changed"),
    (
        "486$first-est-done",
        "fuel gauge - battery level first estimation done",
    ),
    ("491$vbatt-low", "fuel gauge - battery voltage low"),
    ("495$batt-missing", "fuel gauge - battery missing"),
    ("497$mem-avail", "fuel gauge interrupt"),
    (
        "499$qpnp_wled_sc_irq",
        "backlight wled short circuit interrupt",
    ),
    ("500$qpnp_sc_irq", "backlight short circuit interrupt"),
    ("502$fpc1020.81", "fingerprint sensor"),
    ("504$pn548", "nfc interrupt"),
    ("506$msm_pcie_wake", "wifi interrupt"),
    ("603$spi5.0", "sensorhub"),
    (
        "603$spi12.0",
        "Deprecated interrupt should not be seen in newer kernels",
    ),
    ("604$tusb320_int", "USB-Type-c"),
    ("605$bluetooth hostwake", "bluetooth"),
    ("606$f98a4900.sdhci cd", "sdcard"),
    ("604$spi1.2", "finger print sensor"),
    ("605$spi7.0", "nanohub - sensors"),
    ("671$volume_up", "volume_up button"),
    ("200$qcom,smd-rpm", IGNORE_SUBSYSTEM),
    ("203$fc4281d0.qcom,mpm", IGNORE_SUBSYSTEM),
    ("240$fd510000.pinctrl", IGNORE_SUBSYSTEM),
    ("222$fc4cf000.qcom,spmi", MISSING_SPMI),
    ("57$qcom,smd-modem", IGNORE_SUBSYSTEM),
];

/// 设备 → 映射表（wakeup_reason.go:249-254；恰 4 项，精确设备名、区分大小写）。
fn device_table(device: &str) -> Option<&'static [(&'static str, &'static str)]> {
    match device {
        "angler" => Some(WAKEUP_REASON_N6P),
        "bullhead" => Some(WAKEUP_REASON_N5X),
        "hammerhead" => Some(WAKEUP_REASON_N5),
        "shamu" => Some(WAKEUP_REASON_N6),
        _ => None,
    }
}

/// 四设备映射项数（shamu/ hammerhead/ bullhead/ angler 顺序，合计 185）。
pub fn mapping_counts() -> [(&'static str, usize); 4] {
    [
        ("shamu", WAKEUP_REASON_N6.len()),
        ("hammerhead", WAKEUP_REASON_N5.len()),
        ("bullhead", WAKEUP_REASON_N5X.len()),
        ("angler", WAKEUP_REASON_N6P.len()),
    ]
}

/// 设备映射表只读视图（`wakeup_reason.go:249-254` 的四表；未登记设备为 None）。
pub fn mapping_entries(device: &str) -> Option<&'static [(&'static str, &'static str)]> {
    device_table(device)
}

/// 冻结 `IsSupportedDevice`（wakeup_reason.go:256-260）：精确设备名匹配。
pub fn is_supported_device(device: &str) -> bool {
    device_table(device).is_some()
}

/// 冻结 `FindSubsystem` 的错误（wakeup_reason.go:32-35、289-311）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WakeupReasonError {
    /// `input parameters not set`（device 或 input 为空）。
    InputParamsNotSet,
    /// `device not found`（设备无映射表）。
    DeviceNotFound,
    /// `missing-spmi-change`。
    MissingSpmi,
    /// `wakeup_reason format error: %q`。
    Format { input: String },
}

impl std::fmt::Display for WakeupReasonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WakeupReasonError::InputParamsNotSet => write!(f, "input parameters not set"),
            WakeupReasonError::DeviceNotFound => write!(f, "device not found"),
            WakeupReasonError::MissingSpmi => write!(f, "{MISSING_SPMI}"),
            WakeupReasonError::Format { input } => {
                write!(f, "{REASON_FORMAT_ERR}: {}", go_quote(input))
            }
        }
    }
}

impl std::error::Error for WakeupReasonError {}

/// `FindSubsystem` 的成功结果：解码输出（`", "` 连接）与未命中项（按输入对序）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindResult {
    pub output: String,
    pub unknown: Vec<String>,
}

/// 冻结 `FindSubsystem`（wakeup_reason.go:265-315）。
pub fn find_subsystem(device: &str, input: &str) -> Result<FindResult, WakeupReasonError> {
    if device.is_empty() || input.is_empty() {
        return Err(WakeupReasonError::InputParamsNotSet);
    }
    let Some(reason_map) = device_table(device) else {
        return Err(WakeupReasonError::DeviceNotFound);
    };

    let mut wakeup = false;
    let mut spmi = false;
    let mut output: Vec<String> = Vec::new();
    let mut unknown: Vec<String> = Vec::new();

    let reasons: Vec<&str> = input.split(':').collect();
    let mut i = 1;
    while i < reasons.len() {
        let mut key = String::with_capacity(reasons[i - 1].len() + reasons[i].len() + 1);
        key.push_str(reasons[i - 1]);
        key.push('$');
        key.push_str(reasons[i]);
        match reason_map.iter().find(|(k, _)| *k == key).map(|(_, v)| *v) {
            Some(MISSING_SPMI) => spmi = true,
            Some(IGNORE_SUBSYSTEM) => {}
            Some(subsystem) => {
                wakeup = true;
                output.push(subsystem.to_string());
            }
            None => {
                // 原始串中间就是冒号：`<number>:<name>` 原样进 output 与 unknown。
                let raw = format!("{}:{}", reasons[i - 1], reasons[i]);
                unknown.push(raw.clone());
                output.push(raw);
            }
        }
        i += 2;
    }

    let err = if unknown.is_empty() && !wakeup {
        if spmi {
            Some(WakeupReasonError::MissingSpmi)
        } else {
            Some(WakeupReasonError::Format {
                input: input.to_string(),
            })
        }
    } else {
        None
    };

    match err {
        Some(e) => Err(e),
        None => Ok(FindResult {
            output: output.join(", "),
            unknown,
        }),
    }
}

/// presenter 装饰结果（presenter.go:795-821）：`name`/`title` 与逐条 warnings/errors。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedWakeupReason {
    /// 展示名：有效解码时 `"<decoded> (<raw>)"`，否则原样。
    pub name: String,
    /// `title`：有效解码时为原 raw，否则空串。
    pub title: String,
    /// 解码输出（`FindSubsystem` 的 join 结果；仅诊断用）。
    pub output: String,
    /// 未命中项（按输入对序；presenter 逐个生成 warning）。
    pub unknown: Vec<String>,
    /// 解码错误（presenter 收集后继续后续记录）。
    pub error: Option<WakeupReasonError>,
}

impl DecodedWakeupReason {
    /// presenter 的 unknown warning 文本（`fmt.Sprintf("Unknown wakeup reason %q", u)`）。
    pub fn warnings(&self) -> Vec<String> {
        self.unknown
            .iter()
            .map(|u| format!("Unknown wakeup reason {}", go_quote(u)))
            .collect()
    }
}

/// presenter 单条装饰闭包：Abort 前缀跳过、不支持设备 no-op、TrimSpace 判空。
pub fn decode_wakeup_reason(device: &str, raw: &str) -> DecodedWakeupReason {
    let passthrough = DecodedWakeupReason {
        name: raw.to_string(),
        title: String::new(),
        output: String::new(),
        unknown: Vec::new(),
        error: None,
    };
    // presenter.go:791-793：不支持设备直接 nil/nil（原样输出，不报错）。
    if !is_supported_device(device) {
        return passthrough;
    }
    // presenter.go:801-804：Abort 不在映射内，完全跳过（不产生 warning/error）。
    if raw.starts_with("Abort:") {
        return passthrough;
    }
    match find_subsystem(device, raw) {
        Ok(result) => {
            let trimmed = result.output.trim();
            if trimmed.is_empty() {
                // presenter.go:817-820：TrimSpace 为空时名称原样、title 空。
                DecodedWakeupReason {
                    output: result.output,
                    unknown: result.unknown,
                    ..passthrough
                }
            } else {
                DecodedWakeupReason {
                    name: format!("{trimmed} ({raw})"),
                    title: raw.to_string(),
                    output: result.output,
                    unknown: result.unknown,
                    error: None,
                }
            }
        }
        Err(error) => DecodedWakeupReason {
            error: Some(error),
            ..passthrough
        },
    }
}

/// Go `fmt` 的字符串 `%q` 等价输出（`strconv.Quote` 语义）。
///
/// 引号、反斜杠、控制字符（`\a\b\f\n\r\t\v` 与 `\xNN`）、不可打印 Unicode
/// （`\uNNNN`／`\UNNNNNNNN`）与 Go 逐字节一致；可打印 Unicode 原样保留。
pub fn go_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{7}' => out.push_str("\\a"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{b}' => out.push_str("\\v"),
            ' '..='~' => out.push(c),
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c if !go_is_print(c) => {
                let r = c as u32;
                if r < 0x1_0000 {
                    out.push_str(&format!("\\u{r:04x}"));
                } else {
                    out.push_str(&format!("\\U{r:08x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Go `unicode.IsPrint` 判定：Rust 的 `escape_debug` 与 Go 同样把
/// L/M/N/P/S 与 ASCII 空格视为可打印，其余（含 Cf/Zs/Zl/Zp/Cc）需转义。
fn go_is_print(c: char) -> bool {
    let mut buf = [0u8; 4];
    let literal: &str = c.encode_utf8(&mut buf);
    c.escape_debug().to_string() == literal
}
