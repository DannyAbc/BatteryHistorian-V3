//! 数值与单位（设计 4.2）。
//!
//! - 规范存储使用整数，十进制输入直接解析到目标单位，不经过不必要的二进制浮点转换；
//! - 摄入舍入统一为 half-even，溢出必须报错；
//! - 累加使用 i128 检查型宽整数，写回前检查范围；
//! - 缺失、未知和不可用分别建模（见 quality.rs / record 层），`-1` 等来源哨兵不得直接变成 0。

/// 规范单位（设计 4.2 表）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CanonicalUnit {
    /// 电量 uAh。
    Uah,
    /// 电流 uA。
    Ua,
    /// 电压 uV。
    Uv,
    /// 功率 uW。
    Uw,
    /// 能量 uJ。
    Uj,
    /// 时间 us。
    Us,
    /// 比例 bp（basis points，1/10000）。
    Bp,
    /// 无量纲计数。
    Count,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnitsError {
    /// 十进制字符串语法非法。
    BadDecimal,
    /// 数值溢出（i128 或写回目标范围）。
    Overflow,
    /// 两个单位量纲不同，不能换算。
    DimensionMismatch {
        from: CanonicalUnit,
        to: CanonicalUnit,
    },
}

impl core::fmt::Display for UnitsError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            UnitsError::BadDecimal => write!(f, "invalid decimal literal"),
            UnitsError::Overflow => write!(f, "numeric overflow"),
            UnitsError::DimensionMismatch { from, to } => {
                write!(f, "dimension mismatch: {from:?} -> {to:?}")
            }
        }
    }
}

impl std::error::Error for UnitsError {}

/// half-even（银行家舍入）整数除法：`num / den`，den > 0。
/// 恰在半程时向偶数方向取整。溢出（商超出 i128）返回 Err。
pub fn div_half_even(num: i128, den: i128) -> Result<i128, UnitsError> {
    if den <= 0 {
        return Err(UnitsError::BadDecimal);
    }
    let q = num.checked_div(den).ok_or(UnitsError::Overflow)?;
    let r = num.checked_rem(den).ok_or(UnitsError::Overflow)?;
    if r == 0 {
        return Ok(q);
    }
    // 比较 2*|r| 与 den
    let twice_r_abs = r.unsigned_abs() << 1;
    let den_u = den as u128;
    let round_up = if twice_r_abs > den_u {
        true
    } else if twice_r_abs < den_u {
        false
    } else {
        // 恰在半程：向偶数取整
        q.rem_euclid(2) == 1
    };
    // num < 0 时 q 向 0 截断：远离 0 为 q-1，趋向 0 为 q（保持截断值即 ceil）。
    // num >= 0 时 q 向 0 截断 = floor：进位为 q+1，不进位保持 q。
    let adjusted = if round_up {
        if num < 0 {
            q.checked_sub(1)
        } else {
            q.checked_add(1)
        }
    } else {
        Some(q)
    }
    .ok_or(UnitsError::Overflow)?;
    Ok(adjusted)
}

/// 解析十进制字符串为有符号十进制表示：`(-1)^neg * digits * 10^exp`。
/// 允许格式：`[+-]? digits [ '.' digits ]?`，不允许指数记号、空白、空串。
struct DecLiteral {
    neg: bool,
    /// 有效数字（去掉小数点），不含前导 0（空表示 0）。
    digits: Vec<u8>,
    /// 10 的幂指数：value = 0.d1d2.. 形式还原后的值 = digits * 10^exp。
    exp: i64,
}

fn parse_dec_literal(s: &str) -> Result<DecLiteral, UnitsError> {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return Err(UnitsError::BadDecimal);
    }
    let mut i = 0;
    let neg = match bytes[0] {
        b'-' => {
            i = 1;
            true
        }
        b'+' => {
            i = 1;
            false
        }
        _ => false,
    };
    let int_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    let int_digits = &bytes[int_start..i];
    let mut frac_digits: &[u8] = &[];
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        let frac_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        frac_digits = &bytes[frac_start..i];
    }
    if i != bytes.len() {
        return Err(UnitsError::BadDecimal);
    }
    if int_digits.is_empty() && frac_digits.is_empty() {
        return Err(UnitsError::BadDecimal);
    }
    let mut digits: Vec<u8> = Vec::with_capacity(int_digits.len() + frac_digits.len());
    digits.extend(int_digits.iter().map(|b| b - b'0'));
    digits.extend(frac_digits.iter().map(|b| b - b'0'));
    // 去掉末尾 0（减少 acc 位数），每去一个尾零 exp+1 保持数值不变
    let mut exp = -(frac_digits.len() as i64);
    while digits.last() == Some(&0) {
        digits.pop();
        exp += 1;
    }
    let leading_zeros = digits.iter().take_while(|d| **d == 0).count();
    digits.drain(..leading_zeros);
    Ok(DecLiteral { neg, digits, exp })
}

impl DecLiteral {
    /// 计算 value * 10^scale_exp，half-even 舍入到整数。
    fn scaled_value(&self, scale_exp: i64) -> Result<i128, UnitsError> {
        if self.digits.is_empty() {
            return Ok(0);
        }
        let mut acc: i128 = 0;
        for d in &self.digits {
            acc = acc.checked_mul(10).ok_or(UnitsError::Overflow)?;
            acc = acc.checked_add(*d as i128).ok_or(UnitsError::Overflow)?;
        }
        // value = acc * 10^(exp)；目标 = acc * 10^(exp + scale_exp)。
        // acc 非负，half-even 对正负对称，先算幅值再统一处理符号。
        let net = self
            .exp
            .checked_add(scale_exp)
            .ok_or(UnitsError::Overflow)?;
        let mag = if net >= 0 {
            let mul = pow10(net)?;
            acc.checked_mul(mul).ok_or(UnitsError::Overflow)?
        } else {
            div_half_even(acc, pow10(-net)?)?
        };
        if self.neg {
            mag.checked_neg().ok_or(UnitsError::Overflow)
        } else {
            Ok(mag)
        }
    }
}

fn pow10(exp: i64) -> Result<i128, UnitsError> {
    if !(0..=38).contains(&exp) {
        return Err(UnitsError::Overflow);
    }
    let mut r: i128 = 1;
    for _ in 0..exp {
        r = r.checked_mul(10).ok_or(UnitsError::Overflow)?;
    }
    Ok(r)
}

/// 将十进制字符串按 half-even 舍入解析为 `value * 10^scale_exp` 的整数。
///
/// 例：解析秒 "1.23456" 到微秒（scale_exp = 6）得到 1_234_560（精确）；
/// 解析 "0.00005" 到 bp（scale_exp = 4）：0.5 → half-even 舍入到 0（取偶）；
/// 解析 "0.00015" 到 bp（scale_exp = 4）：1.5 → half-even 舍入到 2（取偶）。
/// 具体见单元测试中的半程用例。
pub fn parse_decimal_scaled(s: &str, scale_exp: i64) -> Result<i128, UnitsError> {
    parse_dec_literal(s)?.scaled_value(scale_exp)
}

/// 检查型累加器（设计 4.2：累加使用 i128 或等效检查型宽整数，写回前检查范围）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Accumulator {
    value: i128,
}

impl Accumulator {
    pub fn new() -> Self {
        Self { value: 0 }
    }

    pub fn value(&self) -> i128 {
        self.value
    }

    pub fn add(&mut self, v: i128) -> Result<(), UnitsError> {
        self.value = self.value.checked_add(v).ok_or(UnitsError::Overflow)?;
        Ok(())
    }

    pub fn sub(&mut self, v: i128) -> Result<(), UnitsError> {
        self.value = self.value.checked_sub(v).ok_or(UnitsError::Overflow)?;
        Ok(())
    }

    /// 写回 i64 前的范围检查。
    pub fn to_i64(&self) -> Result<i64, UnitsError> {
        i64::try_from(self.value).map_err(|_| UnitsError::Overflow)
    }
}

/// 同量纲单位换算（10 的幂）。返回 `from -> to` 的 10 指数。
/// 例：mAh -> uAh 为 3。
pub fn scale_exponent(from: CanonicalUnit, to: CanonicalUnit) -> Result<i64, UnitsError> {
    use CanonicalUnit::*;
    // 各单位相对自身基准的 10 幂（同量纲内换算）
    fn dim(u: CanonicalUnit) -> u8 {
        match u {
            Uah => 0,
            Ua => 1,
            Uv => 2,
            Uw => 3,
            Uj => 4,
            Us => 5,
            Bp => 6,
            Count => 7,
        }
    }
    fn exp_of(u: CanonicalUnit) -> i64 {
        // 规范单位本身即基准，指数 0。此处保留结构以便登记非规范别名（如 mAh）。
        let _ = u;
        0
    }
    if dim(from) != dim(to) {
        return Err(UnitsError::DimensionMismatch { from, to });
    }
    Ok(exp_of(from) - exp_of(to))
}

/// 来源别名单位 -> 规范单位的 10 幂缩放（在摄入边界使用）。
/// 返回 (规范单位, 缩放指数)：value_canonical = value_input * 10^exp。
pub fn input_unit_scale(input: &str) -> Option<(CanonicalUnit, i64)> {
    match input {
        "uAh" => Some((CanonicalUnit::Uah, 0)),
        "mAh" => Some((CanonicalUnit::Uah, 3)),
        "uA" => Some((CanonicalUnit::Ua, 0)),
        "mA" => Some((CanonicalUnit::Ua, 3)),
        "A" => Some((CanonicalUnit::Ua, 6)),
        "uV" => Some((CanonicalUnit::Uv, 0)),
        "mV" => Some((CanonicalUnit::Uv, 3)),
        "V" => Some((CanonicalUnit::Uv, 6)),
        "uW" => Some((CanonicalUnit::Uw, 0)),
        "mW" => Some((CanonicalUnit::Uw, 3)),
        "W" => Some((CanonicalUnit::Uw, 6)),
        "uJ" => Some((CanonicalUnit::Uj, 0)),
        "us" => Some((CanonicalUnit::Us, 0)),
        "ms" => Some((CanonicalUnit::Us, 3)),
        "s" => Some((CanonicalUnit::Us, 6)),
        "bp" => Some((CanonicalUnit::Bp, 0)),
        "count" => Some((CanonicalUnit::Count, 0)),
        _ => None,
    }
}

/// 摄入十进制输入到规范单位：`value = parse_decimal_scaled(s, exp)`，half-even。
pub fn parse_input_decimal(s: &str, input_unit: &str) -> Result<(CanonicalUnit, i128), UnitsError> {
    let (unit, exp) = input_unit_scale(input_unit).ok_or(UnitsError::BadDecimal)?;
    let v = parse_decimal_scaled(s, exp)?;
    Ok((unit, v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_scaled_seconds_to_us() {
        assert_eq!(parse_decimal_scaled("1.23456", 6).unwrap(), 1_234_560);
        assert_eq!(parse_decimal_scaled("2", 6).unwrap(), 2_000_000);
        assert_eq!(parse_decimal_scaled("-1.5", 3).unwrap(), -1_500);
        assert_eq!(parse_decimal_scaled("0", 6).unwrap(), 0);
    }

    #[test]
    fn half_even_at_tie() {
        // 0.5 -> 0（向偶数），1.5 -> 2，2.5 -> 2，-0.5 -> 0，-1.5 -> -2
        assert_eq!(parse_decimal_scaled("0.5", 0).unwrap(), 0);
        assert_eq!(parse_decimal_scaled("1.5", 0).unwrap(), 2);
        assert_eq!(parse_decimal_scaled("2.5", 0).unwrap(), 2);
        assert_eq!(parse_decimal_scaled("-0.5", 0).unwrap(), 0);
        assert_eq!(parse_decimal_scaled("-1.5", 0).unwrap(), -2);
        // 0.05 * 10^1 = 0.5，恰半程且商 0 为偶数 -> 0
        assert_eq!(parse_decimal_scaled("0.05", 1).unwrap(), 0);
    }

    #[test]
    fn half_even_rounds_to_nearest_non_tie() {
        assert_eq!(parse_decimal_scaled("0.6", 0).unwrap(), 1);
        assert_eq!(parse_decimal_scaled("0.4", 0).unwrap(), 0);
        assert_eq!(parse_decimal_scaled("2.51", 0).unwrap(), 3);
        assert_eq!(parse_decimal_scaled("-2.51", 0).unwrap(), -3);
    }

    #[test]
    fn overflow_is_error() {
        assert!(parse_decimal_scaled(&"9".repeat(40), 0).is_err());
        assert!(parse_decimal_scaled("1", 100).is_err());
    }

    #[test]
    fn bad_decimal_rejected() {
        assert!(parse_decimal_scaled("", 0).is_err());
        assert!(parse_decimal_scaled(".", 0).is_err());
        assert!(parse_decimal_scaled("1e5", 0).is_err());
        assert!(parse_decimal_scaled("1.2.3", 0).is_err());
        assert!(parse_decimal_scaled(" 1", 0).is_err());
    }

    #[test]
    fn input_unit_conversion() {
        let (u, v) = parse_input_decimal("12.5", "mAh").unwrap();
        assert_eq!(u, CanonicalUnit::Uah);
        assert_eq!(v, 12_500);
        let (u, v) = parse_input_decimal("1.23456", "s").unwrap();
        assert_eq!(u, CanonicalUnit::Us);
        assert_eq!(v, 1_234_560);
        assert!(parse_input_decimal("1", "furlong").is_err());
    }

    #[test]
    fn accumulator_checks_overflow() {
        let mut acc = Accumulator::new();
        acc.add(i128::MAX).unwrap();
        assert_eq!(acc.add(1), Err(UnitsError::Overflow));
        let mut acc = Accumulator::new();
        acc.add(i64::MAX as i128 + 1).unwrap();
        assert_eq!(acc.to_i64(), Err(UnitsError::Overflow));
        let mut acc = Accumulator::new();
        acc.add(5).unwrap();
        acc.sub(7).unwrap();
        assert_eq!(acc.to_i64().unwrap(), -2);
    }

    #[test]
    fn dimension_mismatch() {
        assert!(matches!(
            scale_exponent(CanonicalUnit::Uah, CanonicalUnit::Us),
            Err(UnitsError::DimensionMismatch { .. })
        ));
        assert_eq!(
            scale_exponent(CanonicalUnit::Uah, CanonicalUnit::Uah).unwrap(),
            0
        );
    }

    use proptest::prelude::*;

    proptest! {
        #[test]
        fn scaled_parse_exact_for_integers(v in -1_000_000i128..1_000_000) {
            // 整数字符串在任意非负 scale 下乘 10^scale 应精确
            let s = v.to_string();
            let got = parse_decimal_scaled(&s, 3).unwrap();
            prop_assert_eq!(got, v * 1000);
        }

        #[test]
        fn div_half_even_agrees_with_floor_of_nearest(v in -10_000i128..10_000, d in 1i128..1000) {
            let q = div_half_even(v, d).unwrap();
            // |q*d - v| <= d/2，且恰半程时 q 为偶数
            let diff = (q * d - v).abs();
            prop_assert!(diff * 2 <= d);
        }
    }
}
