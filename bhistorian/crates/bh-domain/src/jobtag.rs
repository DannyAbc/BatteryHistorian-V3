//! Job / WorkManager / ComponentName 形态识别（P2-5b，SSOT）。
//!
//! 背景：PII email 正则 `\S+@\S+\.\S+` 会把含 `@` 的 Job/WorkManager tag 与
//! 命名空间形 ComponentName 误当邮箱脱敏，损坏标识符。本模块提供唯一判定函数，
//! 供 `bh-checkin::scrub_job_name` 与 `bh-history` hsp 池 service 清洗共同复用，
//! 避免在两个 crate 各自复制正则/判定（原则1）。
//!
//! 语义：仅识别「类标识符」形态（无邮箱特征）；真实邮箱/账号形仍交由 ScrubPII。
//! 本函数只做布尔判定，不做任何替换。

/// 判断字符串是否为 Job/WorkManager tag 或 ComponentName 形态（应保留、不 scrub）。
///
/// 识别两类（均要求整体无 ASCII 空白）：
/// 1. WorkManager `#tag@target`：`#` 开头、含 `#@` 分隔、tag 非空且仅
///    `[A-Za-z0-9_.:-]`、target 非空（target 可含命名空间 `@pkg/svc`）。
/// 2. 命名空间形 ComponentName `[@]ns@pkg/svc`：最后一个 `@` 之后为 `pkg/svc`
///    组件路径（pkg 含 `.` 的 Java 包名、svc 为类名，均仅标识符字符，svc 不含 `/`），
///    `@` 之前的 ns 前缀非空且仅标识符字符（可含前导 `@`）。
///
/// 真实邮箱（`user@example.com`，`@` 后无 `/` 组件路径）返回 false。
pub fn is_job_component_or_tag(input: &str) -> bool {
    let s = input.trim();
    if s.is_empty() || s.bytes().any(|b| b.is_ascii_whitespace()) {
        return false;
    }
    // 1. WorkManager #tag@target
    if s.starts_with('#') {
        if let Some(sep) = s.find("#@") {
            let tag = &s[1..sep];
            let target = &s[sep + 2..];
            if !tag.is_empty()
                && !target.is_empty()
                && tag
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
            {
                return true;
            }
        }
    }
    // 2. 命名空间形 ComponentName [@]ns@pkg/svc
    if let Some(at) = s.rfind('@') {
        let suffix = &s[at + 1..];
        if let Some((pkg, svc)) = suffix.split_once('/') {
            let ident = |x: &str| {
                !x.is_empty()
                    && x.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'$'))
            };
            if !svc.contains('/') && pkg.contains('.') && ident(pkg) && ident(svc) {
                let prefix = &s[..at];
                if !prefix.is_empty()
                    && prefix.bytes().all(|b| {
                        b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'$' | b'@' | b'-')
                    })
                {
                    return true;
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 反例：Job/WorkManager/ComponentName 形态应保留（判定为 true）。
    #[test]
    fn job_and_component_shapes_are_recognized() {
        for s in [
            "#DailyWorker#@com.android.providers.media.module/com.example.DailyWorker",
            "#tag#@com.example.app/com.example.app.JobService",
            "#MyJob#@pkg/svc",
            "@android@com.android.providers.media.module/androidx.work.impl.SystemJobService",
            "android@com.android.providers.media.module/com.example.Service",
            "@ns@com.example.pkg/com.example.pkg.Svc",
        ] {
            assert!(is_job_component_or_tag(s), "应识别为 Job/组件形态: {s:?}");
        }
    }

    /// 正例：真实邮箱/账号形不应被识别（判定为 false，仍交 ScrubPII）。
    #[test]
    fn real_emails_are_not_recognized() {
        for s in [
            "someone@example.com",
            "user@example.com",
            "a/b@c.d",
            "x/y/z@a.b",
            "john.doe@gmail.com",
            "#bad tag#@example.com",
            "plain.name",
            "",
        ] {
            assert!(!is_job_component_or_tag(s), "不应识别为 Job/组件形态: {s:?}");
        }
    }
}
