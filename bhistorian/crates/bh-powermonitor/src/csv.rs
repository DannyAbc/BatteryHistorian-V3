//! M1-6 CSV 侧：区间展开（冻结 emitEntriesForInterval/PrintAllReset 语义）、
//! Go `strconv.FormatFloat('f',3,64)` 定点三位逐行移植（internal/strconv/
//! decimal.go:334-362、ftoa.go:329-344 慢路径 + fmtEFG 'f' 分支）与
//! canonical CSV 渲染（power_monitor_csv_order_key/v1）。

use crate::parse::{dur_to_ms, Mode, WireEvent};

/// 区间行：raw 记录与 CSV 行的共同中间态。
pub(crate) struct Interval {
    pub(crate) start_ms: i64,
    pub(crate) end_ms: i64,
    pub(crate) line_no: u64,
    pub(crate) current_ma: f64,
    pub(crate) voltage_v: Option<f64>,
    pub(crate) power_mw: Option<f64>,
}

/// 区间展开（冻结 parseFile 分组输出语义）。
///
/// - 分数秒/毫秒：每有效行直接成区间，end(i)=start(i+1)；EOF 将最后事件闭合
///   到最后 timestamp（可为零时长）。
/// - 整数秒：同秒分组 (end-start)/N 整数均分并按 wire 顺序输出；最后一组闭合
///   到 prev+1s；start>end 的分组报 `end (%v) was before start (%v)` 并丢弃。
pub(crate) fn expand_intervals(
    events: &[WireEvent],
    mode: Mode,
    fractional: bool,
) -> (Vec<Interval>, Vec<String>) {
    let mut out = Vec::new();
    let mut errors = Vec::new();
    if fractional || mode == Mode::Millis {
        for (i, ev) in events.iter().enumerate() {
            let end_ns = if i + 1 < events.len() {
                events[i + 1].ts_ns
            } else {
                ev.ts_ns
            };
            out.push(make_interval(ev, ev.ts_ns, end_ns));
        }
        return (out, errors);
    }
    // 整数秒同秒分组（冻结 `timestamp == 0 || timestamp == prevTimestamp` 口径）。
    let mut group_start: i64 = 0;
    let mut group: Vec<&WireEvent> = Vec::new();
    for ev in events {
        if ev.ts_ns == 0 || ev.ts_ns == group_start {
            group.push(ev);
        } else {
            if !group.is_empty() {
                match emit_group(group_start, ev.ts_ns, &group) {
                    Ok(rows) => out.extend(rows),
                    Err(e) => errors.push(e),
                }
            }
            group_start = ev.ts_ns;
            group = vec![ev];
        }
    }
    if !group.is_empty() {
        match emit_group(group_start, group_start + 1_000_000_000, &group) {
            Ok(rows) => out.extend(rows),
            Err(e) => errors.push(e),
        }
    }
    (out, errors)
}

/// 冻结 `emitEntriesForInterval`：增量 (end-start)/N 整数均分。
fn emit_group(start_ns: i64, end_ns: i64, group: &[&WireEvent]) -> Result<Vec<Interval>, String> {
    if start_ns > end_ns {
        return Err(format!(
            "end ({}) was before start ({})",
            duration_string_whole_secs(end_ns),
            duration_string_whole_secs(start_ns)
        ));
    }
    if group.is_empty() {
        return Ok(Vec::new());
    }
    let inc = (end_ns - start_ns) / group.len() as i64;
    let mut rows = Vec::new();
    for (i, ev) in group.iter().enumerate() {
        let start = start_ns + inc * i as i64;
        let end = if i + 1 < group.len() {
            start_ns + inc * (i + 1) as i64
        } else {
            end_ns
        };
        rows.push(make_interval(ev, start, end));
    }
    Ok(rows)
}

fn make_interval(ev: &WireEvent, start_ns: i64, end_ns: i64) -> Interval {
    Interval {
        start_ms: dur_to_ms(start_ns),
        end_ms: dur_to_ms(end_ns),
        line_no: ev.line_no,
        current_ma: ev.current_ma,
        voltage_v: ev.voltage_v,
        power_mw: ev.power_mw,
    }
}

/// Go `time.Duration.String()` 对整秒时长的输出（`<n>s`）。
fn duration_string_whole_secs(ns: i64) -> String {
    format!("{}s", ns / 1_000_000_000)
}

// ---------------------------------------------------------------------------
// Go FormatFloat('f',3,64)：decimal 慢路径逐行移植
// ---------------------------------------------------------------------------

const MAX_DIGITS: usize = 800;
/// Go decimal.go `maxShift = uintSize - 4`（64 位）。
const MAX_SHIFT: i32 = 60;

/// leftcheats（decimal.go:178-253）：左移 k 引入的新位数与截止前缀。
const LEFTCHEATS: [(i32, &str); 61] = [
    (0, ""),
    (1, "5"),
    (1, "25"),
    (1, "125"),
    (2, "625"),
    (2, "3125"),
    (2, "15625"),
    (3, "78125"),
    (3, "390625"),
    (3, "1953125"),
    (4, "9765625"),
    (4, "48828125"),
    (4, "244140625"),
    (4, "1220703125"),
    (5, "6103515625"),
    (5, "30517578125"),
    (5, "152587890625"),
    (6, "762939453125"),
    (6, "3814697265625"),
    (6, "19073486328125"),
    (7, "95367431640625"),
    (7, "476837158203125"),
    (7, "2384185791015625"),
    (7, "11920928955078125"),
    (8, "59604644775390625"),
    (8, "298023223876953125"),
    (8, "1490116119384765625"),
    (9, "7450580596923828125"),
    (9, "37252902984619140625"),
    (9, "186264514923095703125"),
    (10, "931322574615478515625"),
    (10, "4656612873077392578125"),
    (10, "23283064365386962890625"),
    (10, "116415321826934814453125"),
    (11, "582076609134674072265625"),
    (11, "2910383045673370361328125"),
    (11, "14551915228366851806640625"),
    (12, "72759576141834259033203125"),
    (12, "363797880709171295166015625"),
    (12, "1818989403545856475830078125"),
    (13, "9094947017729282379150390625"),
    (13, "45474735088646411895751953125"),
    (13, "227373675443232059478759765625"),
    (13, "1136868377216160297393798828125"),
    (14, "5684341886080801486968994140625"),
    (14, "28421709430404007434844970703125"),
    (14, "142108547152020037174224853515625"),
    (15, "710542735760100185871124267578125"),
    (15, "3552713678800500929355621337890625"),
    (15, "17763568394002504646778106689453125"),
    (16, "88817841970012523233890533447265625"),
    (16, "444089209850062616169452667236328125"),
    (16, "2220446049250313080847263336181640625"),
    (16, "11102230246251565404236316680908203125"),
    (17, "55511151231257827021181583404541015625"),
    (17, "277555756156289135105907917022705078125"),
    (17, "1387778780781445675529539585113525390625"),
    (18, "6938893903907228377647697925567626953125"),
    (18, "34694469519536141888238489627838134765625"),
    (18, "173472347597680709441192448139190673828125"),
    (19, "867361737988403547205962240695953369140625"),
];

#[derive(Clone)]
struct Decimal {
    d: [u8; MAX_DIGITS],
    nd: usize,
    dp: i32,
    trunc: bool,
}

impl Default for Decimal {
    fn default() -> Self {
        Self {
            d: [b'0'; MAX_DIGITS],
            nd: 0,
            dp: 0,
            trunc: false,
        }
    }
}

impl Decimal {
    /// decimal.go:71-78 `trim`。
    fn trim(&mut self) {
        while self.nd > 0 && self.d[self.nd - 1] == b'0' {
            self.nd -= 1;
        }
        if self.nd == 0 {
            self.dp = 0;
        }
    }

    /// decimal.go:81-102 `Assign`。
    fn assign(&mut self, v: u64) {
        let mut buf = [0u8; 24];
        let mut n = 0usize;
        let mut v = v;
        while v > 0 {
            let v1 = v / 10;
            v -= 10 * v1;
            buf[n] = v as u8 + b'0';
            n += 1;
            v = v1;
        }
        self.nd = 0;
        let mut i = n;
        while i > 0 {
            i -= 1;
            self.d[self.nd] = buf[i];
            self.nd += 1;
        }
        self.dp = self.nd as i32;
        self.trim();
    }

    /// decimal.go:110-161 `rightShift`。
    fn right_shift(&mut self, k: u32) {
        let mut r = 0usize;
        let mut w = 0usize;
        let mut n: u64 = 0;
        while n >> k == 0 {
            if r >= self.nd {
                if n == 0 {
                    self.nd = 0;
                    return;
                }
                while n >> k == 0 {
                    n *= 10;
                    r += 1;
                }
                break;
            }
            let c = u64::from(self.d[r] - b'0');
            n = n * 10 + c;
            r += 1;
        }
        self.dp -= r as i32 - 1;
        let mask: u64 = (1 << k) - 1;
        while r < self.nd {
            let c = u64::from(self.d[r] - b'0');
            let dig = n >> k;
            n &= mask;
            self.d[w] = dig as u8 + b'0';
            w += 1;
            n = n * 10 + c;
            r += 1;
        }
        while n > 0 {
            let dig = n >> k;
            n &= mask;
            if w < MAX_DIGITS {
                self.d[w] = dig as u8 + b'0';
                w += 1;
            } else if dig > 0 {
                self.trunc = true;
            }
            n *= 10;
        }
        self.nd = w;
        self.trim();
    }

    /// decimal.go:256-266 `prefixIsLessThan`。
    fn prefix_is_less_than(&self, cutoff: &str) -> bool {
        let b = &self.d[..self.nd];
        let s = cutoff.as_bytes();
        for (i, &sc) in s.iter().enumerate() {
            if i >= b.len() {
                return true;
            }
            if b[i] != sc {
                return b[i] < sc;
            }
        }
        false
    }

    /// decimal.go:269-312 `leftShift`。
    fn left_shift(&mut self, k: u32) {
        let (delta0, cutoff) = LEFTCHEATS[k as usize];
        let mut delta = delta0;
        if self.prefix_is_less_than(cutoff) {
            delta -= 1;
        }
        let mut r = self.nd as i64;
        let mut w = self.nd as i64 + i64::from(delta);
        let mut n: u64 = 0;
        loop {
            r -= 1;
            if r < 0 {
                break;
            }
            n += u64::from(self.d[r as usize] - b'0') << k;
            let quo = n / 10;
            let rem = n - 10 * quo;
            w -= 1;
            if w < MAX_DIGITS as i64 {
                self.d[w as usize] = rem as u8 + b'0';
            } else if rem != 0 {
                self.trunc = true;
            }
            n = quo;
        }
        while n > 0 {
            let quo = n / 10;
            let rem = n - 10 * quo;
            w -= 1;
            if w < MAX_DIGITS as i64 {
                self.d[w as usize] = rem as u8 + b'0';
            } else if rem != 0 {
                self.trunc = true;
            }
            n = quo;
        }
        self.nd += delta as usize;
        if self.nd >= MAX_DIGITS {
            self.nd = MAX_DIGITS;
        }
        self.dp += delta;
        self.trim();
    }

    /// decimal.go:315-332 `Shift`。
    fn shift(&mut self, k: i32) {
        if self.nd == 0 {
            return;
        }
        if k > 0 {
            let mut k = k;
            while k > MAX_SHIFT {
                self.left_shift(MAX_SHIFT as u32);
                k -= MAX_SHIFT;
            }
            self.left_shift(k as u32);
        } else if k < 0 {
            let mut k = k;
            while k < -MAX_SHIFT {
                self.right_shift(MAX_SHIFT as u32);
                k += MAX_SHIFT;
            }
            self.right_shift((-k) as u32);
        }
    }

    /// decimal.go:334-348 `shouldRoundUp`（半值偶数舍入 + trunc 时恒入）。
    fn should_round_up(&self, nd: usize) -> bool {
        if nd >= self.nd {
            return false;
        }
        if self.d[nd] == b'5' && nd + 1 == self.nd {
            if self.trunc {
                return true;
            }
            return nd > 0 && !(self.d[nd - 1] - b'0').is_multiple_of(2);
        }
        self.d[nd] >= b'5'
    }

    /// decimal.go:354-363 `Round`。
    fn round(&mut self, nd: i32) {
        if nd < 0 || nd as usize >= self.nd {
            return;
        }
        let nd = nd as usize;
        if self.should_round_up(nd) {
            self.round_up(nd);
        } else {
            self.round_down(nd);
        }
    }

    /// decimal.go:366-372 `RoundDown`。
    fn round_down(&mut self, nd: usize) {
        self.nd = nd;
        self.trim();
    }

    /// decimal.go:375-395 `RoundUp`。
    fn round_up(&mut self, nd: usize) {
        let mut i = nd;
        while i > 0 {
            i -= 1;
            let c = self.d[i];
            if c < b'9' {
                self.d[i] = c + 1;
                self.nd = i + 1;
                return;
            }
        }
        self.d[0] = b'1';
        self.nd = 1;
        self.dp += 1;
    }
}

/// Go `strconv.FormatFloat(v, 'f', 3, 64)` 慢路径等价输出。
pub(crate) fn format_float_f3(v: f64) -> String {
    let bits = v.to_bits();
    let neg = bits >> 63 != 0;
    let bexp = ((bits >> 52) & 0x7ff) as i32;
    let mut mant = bits & 0xf_ffff_ffff_ffff;
    if bexp == 0x7ff {
        // 本链在校验处已拒绝非有限；此处置为不可达的忠实输出。
        return if mant != 0 {
            "NaN".to_string()
        } else if neg {
            "-Inf".to_string()
        } else {
            "+Inf".to_string()
        };
    }
    let exp = if bexp == 0 {
        1
    } else {
        mant |= 1 << 52;
        bexp
    };
    if mant == 0 {
        return fmt_f(neg, &[], 0, 0, 3);
    }
    let mut d = Decimal::default();
    d.assign(mant);
    // value = mant × 2^(exp - 1023 - 52)（ftoa.go 慢路径 d.Shift(exp - mantBits)）。
    d.shift(exp - 1023 - 52);
    d.round(d.dp + 3);
    fmt_f(neg, &d.d[..d.nd], d.dp, d.nd, 3)
}

/// ftoa.go fmtEFG 'f' 分支（:429-465）逐行移植。
fn fmt_f(neg: bool, s: &[u8], dp: i32, nd: usize, prec: usize) -> String {
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    // 整数部分：不足补零。
    if dp > 0 {
        let m = std::cmp::min(nd, dp as usize);
        for &c in &s[..m] {
            out.push(c as char);
        }
        for _ in 0..(dp as usize - m) {
            out.push('0');
        }
    } else {
        out.push('0');
    }
    // 小数部分：前导零 + 数字 + 尾随零。
    if prec > 0 {
        out.push('.');
        let lz = std::cmp::min(prec, (-dp).max(0) as usize);
        let off = dp + lz as i32;
        let m = std::cmp::min(prec - lz, (nd as i64 - i64::from(off)).max(0) as usize);
        let tz = prec - lz - m;
        for _ in 0..lz {
            out.push('0');
        }
        for i in 0..m {
            out.push(s[off as usize + i] as char);
        }
        for _ in 0..tz {
            out.push('0');
        }
    }
    out
}

// ---------------------------------------------------------------------------
// canonical CSV（power_monitor_csv_order_key/v1）
// ---------------------------------------------------------------------------

pub(crate) const CSV_HEADER: &str = "metric,type,start_time,end_time,value,opt";
const CURRENT_METRIC: &str = "Power Monitor (mA)";
const POWER_METRIC: &str = "Power Monitor (mW)";

/// `power_monitor_csv_order_key/v1=(start_time:int64,end_time:int64,metric,type,value,opt)`
/// 升序渲染 LF CSV（header 恒首行；每行含尾随 LF）。
pub(crate) fn render_csv(intervals: &[Interval]) -> String {
    let mut rows: Vec<(i64, i64, &str, &str, String, &str)> = Vec::new();
    for iv in intervals {
        rows.push((
            iv.start_ms,
            iv.end_ms,
            CURRENT_METRIC,
            "float",
            format_float_f3(iv.current_ma),
            "",
        ));
        if let Some(power_mw) = iv.power_mw {
            rows.push((
                iv.start_ms,
                iv.end_ms,
                POWER_METRIC,
                "float",
                format_float_f3(power_mw),
                "",
            ));
        }
    }
    rows.sort_by(|a, b| {
        (a.0, a.1)
            .cmp(&(b.0, b.1))
            .then_with(|| a.2.cmp(b.2))
            .then_with(|| a.3.cmp(b.3))
            .then_with(|| a.4.cmp(&b.4))
            .then_with(|| a.5.cmp(b.5))
    });
    let mut out = String::new();
    out.push_str(CSV_HEADER);
    out.push('\n');
    for (start, end, metric, ty, value, opt) in rows {
        out.push_str(&format!("{metric},{ty},{start},{end},{value},{opt}\n"));
    }
    out
}
