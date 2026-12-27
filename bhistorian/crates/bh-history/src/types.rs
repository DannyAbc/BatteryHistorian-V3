//! 状态值类型（M1-2-b）。
//!
//! 锚点：`Dist`（GO:146-160）、`ServiceUID`（GO:139-144、380-460）、`tsInt`（GO:487-509）、
//! `tsBool`（GO:534-605）、`tsString`（GO:633-686）、`DCPU`/`AppCPUUsage`/`DPST`
//! （GO:162-243）、`Voter`/`PowerState`（GO:245-273）。
//! 时间口径：全部毫秒 `i64`（Go 侧 `time.Duration` 均为毫秒值 ×time.Millisecond）。

use std::collections::HashMap;

use crate::csv_sink::CsvSink;

/// `tsStringDefault`（GO:50）。
pub const TS_STRING_DEFAULT: &str = "default";
/// `unknownScreenOnReason`（GO:51）。
pub const UNKNOWN_SCREEN_ON_REASON: &str = "unknown screen on reason";

/// `Dist`：Num/TotalDuration/MaxDuration（GO:146-160）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Dist {
    pub num: i32,
    pub total_duration: i64,
    pub max_duration: i64,
}

impl Dist {
    /// `addDuration`（GO:154-160）。
    pub fn add_duration(&mut self, dur: i64) {
        self.num += 1;
        self.total_duration = self.total_duration.wrapping_add(dur);
        if dur > self.max_duration {
            self.max_duration = dur;
        }
    }
}

/// `ServiceUID`：服务（或 uid 事件）的当前活跃区间（GO:138-144）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServiceUID {
    pub start: i64,
    /// UID 在 Go 侧是字符串。
    pub service: String,
    pub uid: String,
    /// `matchServiceWithPackageInfo` 回填的包信息（GO:143 `Pkg`）。
    pub pkg: Option<crate::uidmap::PackageInfo>,
}

impl ServiceUID {
    pub fn new(start: i64, service: impl Into<String>, uid: impl Into<String>) -> Self {
        Self {
            start,
            service: service.into(),
            uid: uid.into(),
            pkg: None,
        }
    }

    /// `addSummaryEntry`（GO:379-386）：把 `suid.Start` 到 `curTime` 的区间记入 `summary[s.Service]`。
    pub fn add_summary_entry(
        &self,
        cur_time: i64,
        suid: &ServiceUID,
        summary: &mut HashMap<String, Dist>,
    ) {
        let duration = cur_time - suid.start;
        if duration > 0 {
            summary
                .entry(self.service.clone())
                .or_default()
                .add_duration(duration);
        }
    }

    /// `assign`（GO:388-441）。
    #[allow(clippy::too_many_arguments)]
    pub fn assign(
        &mut self,
        cur_time: i64,
        summary_active: bool,
        log_event: bool,
        summary_start_time: i64,
        active_map: &mut HashMap<String, ServiceUID>,
        summary: &mut HashMap<String, Dist>,
        tr: &str,
        value: &str,
        desc: &str,
        sink: &mut dyn CsvSink,
    ) -> Result<(), String> {
        let already_active = active_map.contains_key(value);
        let app_id = crate::appid::app_id_from_string(&self.uid)?;
        // GO:409：仅 "+" 分支把 curTime 抬到汇总起点，最终 AddEntryWithOpt 用调整后的时间。
        let event_time;
        match tr {
            "" => {
                // 汇总开始时实体已活跃：从汇总起点起算。
                event_time = cur_time;
                self.start = summary_start_time;
                active_map.insert(value.to_string(), self.clone());
            }
            "+" => {
                if already_active {
                    return Err(format!("two positive transitions seen for \"{}\"", desc));
                }
                // 不早于汇总起点（long wakelock 会回溯开始时间）。
                let cur = cur_time.max(summary_start_time);
                event_time = cur;
                self.start = cur;
                active_map.insert(value.to_string(), self.clone());
            }
            "-" => {
                event_time = cur_time;
                if !already_active {
                    if summary.get(&self.service).map(|d| d.num).unwrap_or(0) != 0 {
                        return Err(format!(
                            "two negative transitions for \"{}\":\"{}\"",
                            desc, tr
                        ));
                    }
                    self.start = summary_start_time;
                    active_map.insert(value.to_string(), self.clone());
                    if log_event {
                        sink.add_entry_with_opt(desc, self, self.start, &app_id.to_string());
                    }
                }
                if summary_active && log_event {
                    let active = active_map.get(value).expect("active map entry");
                    self.add_summary_entry(cur_time, active, summary);
                }
                active_map.remove(value);
            }
            _ => return Err(format!("unknown transition for \"{}\":\"{}\"", desc, tr)),
        }
        if log_event {
            sink.add_entry_with_opt(desc, self, event_time, &app_id.to_string());
        }
        Ok(())
    }

    /// `initStart`（GO:443-447）：仅当 Start 非 0 时改写。
    pub fn init_start(&mut self, cur_time: i64) {
        if self.start != 0 {
            self.start = cur_time;
        }
    }

    /// `updateSummary`（GO:449-460）：无负时长保护，逐行等价。
    pub fn update_summary(
        &mut self,
        cur_time: i64,
        summary_active: bool,
        summary_start_time: i64,
        summary: &mut HashMap<String, Dist>,
    ) {
        if self.start == 0 {
            self.start = summary_start_time;
        }
        if summary_active {
            let duration = cur_time - self.start;
            summary
                .entry(self.service.clone())
                .or_default()
                .add_duration(duration);
        }
        self.start = cur_time;
    }
}

/// `tsInt`（GO:487-509）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TsInt {
    pub start: i64,
    pub value: i64,
}

impl TsInt {
    pub fn assign(
        &mut self,
        cur_time: i64,
        value: &str,
        _summary_active: bool,
        desc: &str,
        sink: &mut dyn CsvSink,
    ) -> Result<(), String> {
        let parsed: i64 = value
            .parse()
            .map_err(|_| format!("parsing int error for \"{}\"", desc))?;
        sink.add_entry(desc, self, cur_time);
        self.value = parsed;
        self.start = cur_time;
        sink.add_entry(desc, self, cur_time);
        Ok(())
    }

    /// `initStart`（GO:505-509）。
    pub fn init_start(&mut self, cur_time: i64) {
        if self.start != 0 {
            self.start = cur_time;
        }
    }
}

/// `tsBool`（GO:534-605）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TsBool {
    pub start: i64,
    pub value: bool,
    /// 附加数据（ScreenOn 的唤醒原因）。
    pub data: String,
}

impl TsBool {
    /// `assign`（GO:541-585）：仅负向转换计错误。
    #[allow(clippy::too_many_arguments)]
    pub fn assign(
        &mut self,
        cur_time: i64,
        summary_active: bool,
        summary_start_time: i64,
        summary: &mut Dist,
        tr: &str,
        desc: &str,
        sink: &mut dyn CsvSink,
    ) -> Result<(), String> {
        let is_on = match tr {
            "+" => true,
            "-" => {
                if !self.value {
                    if summary.num != 0 {
                        return Err(format!(
                            "two negative transitions for \"{}\":\"{}\"",
                            desc, tr
                        ));
                    }
                    // 汇总开始时就已进行中的事件，第一次负向转换。
                    self.value = true;
                    self.start = summary_start_time;
                    sink.add_entry_with_opt(desc, self, self.start, &self.data);
                }
                false
            }
            _ => return Err(format!("unknown transition for \"{}\":\"{}\"", desc, tr)),
        };

        if self.start == 0 {
            self.start = summary_start_time;
        }
        // On -> Off
        if !is_on && self.value {
            if summary_active {
                let duration = cur_time - self.start;
                if duration > 0 {
                    summary.add_duration(duration);
                }
            }
            self.value = false;
            sink.add_entry_with_opt(desc, self, cur_time, &self.data);
        }
        // Off -> On
        if is_on && !self.value {
            self.value = true;
            sink.add_entry_with_opt(desc, self, cur_time, &self.data);
        }
        self.start = cur_time;
        Ok(())
    }

    /// `initStart`（GO:587-591）。
    pub fn init_start(&mut self, cur_time: i64) {
        if self.start != 0 {
            self.start = cur_time;
        }
    }

    /// `updateSummary`（GO:593-605）：无负时长保护。
    pub fn update_summary(
        &mut self,
        cur_time: i64,
        summary_active: bool,
        summary_start_time: i64,
        summary: &mut Dist,
    ) {
        if self.start == 0 {
            self.start = summary_start_time;
        }
        if self.value {
            if summary_active {
                summary.add_duration(cur_time - self.start);
            }
            self.start = cur_time;
        }
    }
}

/// `tsString`（GO:633-686）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TsString {
    pub start: i64,
    pub value: String,
}

impl TsString {
    /// `assign`（GO:639-662）。
    #[allow(clippy::too_many_arguments)]
    pub fn assign(
        &mut self,
        cur_time: i64,
        summary_active: bool,
        summary_start_time: i64,
        summary: &mut HashMap<String, Dist>,
        value: &str,
        desc: &str,
        sink: &mut dyn CsvSink,
    ) -> Result<(), String> {
        if self.start == 0 {
            self.start = summary_start_time;
        }
        if self.value != value {
            if self.value != TS_STRING_DEFAULT {
                sink.add_entry(desc, self, cur_time);
            }
            if summary_active && !self.value.is_empty() {
                let duration = cur_time - self.start;
                if duration > 0 {
                    summary
                        .entry(self.value.clone())
                        .or_default()
                        .add_duration(duration);
                }
            }
            self.start = cur_time;
            self.value = value.to_string();
            sink.add_entry(desc, self, cur_time);
        }
        Ok(())
    }

    /// `initStart`（GO:664-668）。
    pub fn init_start(&mut self, cur_time: i64) {
        if self.start != 0 {
            self.start = cur_time;
        }
    }

    /// `updateSummary`（GO:670-686）：空值改写为 `tsStringDefault`。
    pub fn update_summary(
        &mut self,
        cur_time: i64,
        summary_active: bool,
        summary_start_time: i64,
        summary: &mut HashMap<String, Dist>,
    ) {
        if self.start == 0 {
            self.start = summary_start_time;
        }
        if self.value.is_empty() {
            self.value = TS_STRING_DEFAULT.to_string();
        }
        if summary_active {
            summary
                .entry(self.value.clone())
                .or_default()
                .add_duration(cur_time - self.start);
        }
        self.start = cur_time;
    }
}

/// `AppCPUUsage`（GO:178-214）。`pkg_name` 恒空（PackageUIDMapping 属后续批次）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppCPUUsage {
    pub start: i64,
    pub pkg_name: String,
    pub uid: String,
    pub user_time: i64,
    pub system_time: i64,
}

/// `DCPU`（GO:162-176）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Dcpu {
    pub battery_level: i64,
    pub start: i64,
    pub duration: i64,
    pub user_time: i64,
    pub system_time: i64,
    pub cpu_utilizers: Vec<AppCPUUsage>,
}

impl Dcpu {
    /// `initStart`（GO:216-220；Go 原逻辑为 `if Start != 0`）。
    pub fn init_start(&mut self, cur_time: i64) {
        if self.start != 0 {
            self.start = cur_time;
        }
    }
}

/// `DPST`（GO:222-243）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Dpst {
    pub battery_level: i64,
    pub start: i64,
    pub duration: i64,
    pub stat_user_time: i64,
    pub stat_system_time: i64,
    pub stat_io_wait_time: i64,
    pub stat_irq_time: i64,
    pub stat_soft_irq_time: i64,
    pub stat_idl_time: i64,
}

impl Dpst {
    /// `initStart`（GO:239-243；Go 原逻辑为 `if Start != 0`）。
    pub fn init_start(&mut self, cur_time: i64) {
        if self.start != 0 {
            self.start = cur_time;
        }
    }
}

/// `Voter`（GO:245-253）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Voter {
    pub name: String,
    pub time: i64,
    pub count: i32,
}

/// `PowerState`（GO:255-273）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PowerState {
    pub battery_level: i64,
    pub start: i64,
    pub level: i32,
    pub name: String,
    pub voters: Vec<Voter>,
    pub time: i64,
    pub count: i32,
}
