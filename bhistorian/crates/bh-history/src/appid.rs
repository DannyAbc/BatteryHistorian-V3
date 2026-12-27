//! appID（用户 id 剥离后的 base uid）换算（`PU` = 冻结树 `packageutils/packageutils.go`）。
//!
//! 锚点：`AppID`（PU:168-175）、`AppIDFromString`（PU:179-207）；
//! 常量 `perUserRange` / `FirstApplicationUID` / shared GID / isolated UID 见 PU:24-50。

/// `perUserRange`（PU:26）。
pub const PER_USER_RANGE: i32 = 100_000;
/// `FirstApplicationUID`（PU:35）。
pub const FIRST_APPLICATION_UID: i32 = 10_000;
/// 隔离进程 uid 下界（PU:38）。
const FIRST_ISOLATED_UID: i32 = 99_000;
/// shared application gid 下界（PU:45）。
const FIRST_SHARED_APPLICATION_GID: i32 = 50_000;
/// shared application gid 上界（PU:48）。
const LAST_SHARED_APPLICATION_GID: i32 = 59_999;

/// `AppID`：剥离 userId，shared GID 映射回 appID（PU:168-175）。
///
/// Go 的 `%` 对负数保留符号，Rust 的 `%` 相同，逐位等价。
pub fn app_id(uid: i32) -> i32 {
    let u = uid % PER_USER_RANGE;
    if (FIRST_SHARED_APPLICATION_GID..=LAST_SHARED_APPLICATION_GID).contains(&u) {
        return u + FIRST_APPLICATION_UID - FIRST_SHARED_APPLICATION_GID;
    }
    u
}

/// `AppIDFromString`：`"10001"` → 10001；`"u0a25"` → 10025；`"text"` → 错误；`""` → 0（PU:179-207）。
pub fn app_id_from_string(uid: &str) -> Result<i32, String> {
    if uid.is_empty() {
        return Ok(0);
    }

    if let Some((app_id_part, aid_type)) = abbreviated_uid(uid) {
        let i: i32 = app_id_part
            .parse()
            .map_err(|_| "error getting appID from string".to_string())?;
        return match aid_type {
            'i' => Ok(i + FIRST_ISOLATED_UID),
            'a' => Ok(i + FIRST_APPLICATION_UID),
            's' => Ok(i),
            _ => Err(format!("unknown appIdType: {}", aid_type)),
        };
    }

    let i: i32 = uid
        .parse()
        .map_err(|_| "error getting appID from string".to_string())?;
    Ok(app_id(i))
}

/// `abrUIDRE = u(\d+)([ias])(\d+)` 的最左匹配（PU:59）。
///
/// 返回 `(appId 词素, aidType)`。
fn abbreviated_uid(uid: &str) -> Option<(&str, char)> {
    let bytes = uid.as_bytes();
    for start in 0..bytes.len() {
        if bytes[start] != b'u' {
            continue;
        }
        let mut i = start + 1;
        let digits_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == digits_start || i >= bytes.len() {
            continue;
        }
        let aid_type = bytes[i] as char;
        if aid_type != 'i' && aid_type != 'a' && aid_type != 's' {
            continue;
        }
        i += 1;
        let app_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == app_start {
            continue;
        }
        return Some((&uid[app_start..i], aid_type));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_id_strips_user_id_and_maps_shared_gid() {
        assert_eq!(app_id(10001), 10001);
        assert_eq!(app_id(1010025), 10025);
        assert_eq!(app_id(50025), 10025);
        assert_eq!(app_id(59999), 19999);
        assert_eq!(app_id(0), 0);
        assert_eq!(app_id(-1), -1);
    }

    #[test]
    fn app_id_from_string_parses_numeric_and_abbreviated_uids() {
        assert_eq!(app_id_from_string("10001"), Ok(10001));
        assert_eq!(app_id_from_string("u0a25"), Ok(10025));
        assert_eq!(app_id_from_string("u10i7"), Ok(99007));
        assert_eq!(app_id_from_string("u0s42"), Ok(42));
        assert_eq!(app_id_from_string(""), Ok(0));
        assert_eq!(app_id_from_string("-1"), Ok(-1));
        assert!(app_id_from_string("text").is_err());
    }
}
