//! `ExtractAppsFromBugReport`（M1-2-d）。
//!
//! `PU_X` = 冻结树 `packageutils/package_extractor.go`、`PKG` = `packageutils/packageutils.go`、
//! `HU` = `historianutils/historianutils.go`。锚点：`extractAppsFromAppOpsDump` PU_X:70-114、
//! `extractAppsFromPackageDump` PU_X:116-233、`ExtractAppsFromBugReport` PU_X:237-254。
//! 正则（PU_X:35-65、HU:32）全部手工复刻，**不引 regex crate**；`SubexpNames`
//! （HU:62-70）语义＝先 `TrimSpace` 整行、最左匹配、每个捕获值再 `TrimSpace`。
//!
//! 语义锚点：
//! - ServiceDumpRE 命中 `package` 进段、出段 `break Loop`（PU_X:126-136）；
//!   `Packages:` 进当前块、`Hidden system packages:` 出段 break（PU_X:140-147）；
//!   curPkg 在下一包行或循环尾落盘（PU_X:152-156/228-230）。
//! - nil 守卫：compat/userId/versionCode/versionName/firstInstallTime/lastUpdateTime/
//!   sharedUser 七处均「报错 + continue」（PU_X:158-224）；sharedUser 的 uid 与包 uid
//!   不同→报错 continue（不置 SharedUserId，PU_X:220-224）。sharedUser 的 uid 解析出错时
//!   Go **只 append err、不 continue**，仍以 uid=0 参与比较：包 uid≠0 再报 uid different、
//!   包 uid==0 仍置 SharedUserId（PU_extractor:216-226，Go 怪癖逐行等价）。
//! - `extractAppsFromAppOpsDump`：Uid 行换算失败只记错、不中断（PU_X:95-100）；
//!   与 package dump 同名时 dump 优先、appops 余者 append（PU_X:244-252）。
//! - `errs := append(aoErrs, pdErrs...)`（PU_X:242）：appops 错误在前、package dump 在后。
//!
//! 偏差（登记）：
//! - Go map 迭代序不复刻：`ExtractAppsFromBugReport` 返回 Vec 按 `(pkg_name, uid)` 定序；
//!   同名互覆仍按 Go 的 map 后写覆盖语义。
//! - `AppIDFromString`/`Atoi`/`time.Parse` 的错误文本与 Go 不逐字一致（errs 只进日志不进 golden）。
//! - `time.Parse` 失败时 Go 仍写入零值时间的毫秒数（`time.Time{}.UnixNano()/1e6`
//!   回绕值 -6795364578871），本实现同值落地（`ZERO_TIME_UNIX_MS`）。

use std::collections::HashMap;

use crate::appid::app_id_from_string;
use crate::uidmap::PackageInfo;

/// `time.Time{}.UnixNano() / 1e6`（Go int64 回绕）＝ -6795364578871。
const ZERO_TIME_UNIX_MS: i64 = -6_795_364_578_871;

/// `ExtractAppsFromBugReport`（PU_X:237-254）。
///
/// 返回 `(pkg 列表按 (pkg_name, uid) 定序, errs：appops 错误在前)`。
pub fn extract_apps_from_bug_report(s: &str) -> (Vec<PackageInfo>, Vec<String>) {
    let (mut pd_pkgs, pd_errs) = extract_apps_from_package_dump(s);
    let (mut ao_pkgs, ao_errs) = extract_apps_from_app_ops_dump(s);
    let mut errs = ao_errs;
    errs.extend(pd_errs);

    let mut pkgs: Vec<PackageInfo> = Vec::new();
    // dump 优先，同名条目从 appops 删除（PU_X:244-249）。
    let mut names: Vec<String> = pd_pkgs.keys().cloned().collect();
    names.sort();
    for name in &names {
        if let Some(p) = pd_pkgs.remove(name) {
            pkgs.push(p);
        }
    }
    let mut ao_names: Vec<String> = ao_pkgs.keys().cloned().collect();
    ao_names.sort();
    for name in &ao_names {
        if let Some(p) = ao_pkgs.remove(name) {
            pkgs.push(p);
        }
    }
    pkgs.sort_by(|a, b| (&a.pkg_name, a.uid).cmp(&(&b.pkg_name, b.uid)));
    (pkgs, errs)
}

/// `extractAppsFromPackageDump`（PU_X:116-233）。
#[allow(unused_assignments)] // Go 对 `inCurrentSection` 的出段赋值在 break 后不再读取。
pub fn extract_apps_from_package_dump(s: &str) -> (HashMap<String, PackageInfo>, Vec<String>) {
    let mut pkgs: HashMap<String, PackageInfo> = HashMap::new();
    let mut errs: Vec<String> = Vec::new();

    let mut in_package_dump_section = false;
    let mut in_current_section = false;
    let mut cur_pkg: Option<PackageInfo> = None;

    for raw in s.split('\n') {
        let line = raw.trim();
        if let Some(service) = service_dump_service(line) {
            let in_section = service == "package";
            if in_package_dump_section && !in_section {
                break; // 出段：循环尾统一落盘（PU_X:128-129）。
            }
            if in_section {
                in_package_dump_section = true;
                continue;
            }
            continue; // 随机段
        }
        if !in_package_dump_section {
            continue;
        }
        match line {
            "Packages:" => {
                in_current_section = true;
                continue;
            }
            "Hidden system packages:" => {
                in_current_section = false;
                break; // PU_X:144-146
            }
            _ => {}
        }
        if !in_current_section {
            continue;
        }
        if let Some(package) = package_dump_package(line) {
            if let Some(p) = cur_pkg.take() {
                pkgs.insert(p.pkg_name.clone(), p);
            }
            cur_pkg = Some(PackageInfo::new(package, 0));
        } else if let Some(package) = package_dump_compat(line) {
            let Some(p) = cur_pkg.as_mut() else {
                errs.push("found compat line before package line".to_string());
                continue;
            };
            p.pkg_name = package.to_string();
        } else if let Some(uid) = user_id_uid(line) {
            let Some(p) = cur_pkg.as_mut() else {
                errs.push("found userId line before package line".to_string());
                continue;
            };
            // Go：出错也把 0 落进 Uid（PU_X:169-173）。
            match app_id_from_string(uid) {
                Ok(u) => p.uid = u,
                Err(e) => {
                    errs.push(e);
                    p.uid = 0;
                }
            }
        } else if let Some(version_code) = package_dump_version_code(line) {
            let Some(p) = cur_pkg.as_mut() else {
                errs.push("found versionCode line before package line".to_string());
                continue;
            };
            // Go `strconv.Atoi`（int 位宽）后 `int32(vc)` 截断（PU_X:179-184）。
            match version_code.parse::<i64>() {
                Ok(vc) => p.version_code = Some(vc as i32),
                Err(_) => {
                    errs.push(format!(
                        "error getting version code from string: strconv.Atoi: parsing \"{}\": value out of range\n",
                        version_code
                    ));
                    continue;
                }
            }
        } else if let Some(version_name) = package_dump_version_name(line) {
            let Some(p) = cur_pkg.as_mut() else {
                errs.push("found versionName line before package line".to_string());
                continue;
            };
            p.version_name = Some(version_name.to_string());
        } else if let Some(time_str) = first_install_time(line) {
            let Some(p) = cur_pkg.as_mut() else {
                errs.push("found firstInstallTime line before package line".to_string());
                continue;
            };
            // Go：解析失败仍写零值时间（PU_X:196-200）。
            match parse_go_time(time_str) {
                Ok(ms) => p.first_install_time = Some(ms),
                Err(e) => {
                    errs.push(e);
                    p.first_install_time = Some(ZERO_TIME_UNIX_MS);
                }
            }
        } else if let Some(time_str) = last_update_time(line) {
            let Some(p) = cur_pkg.as_mut() else {
                errs.push("found lastUpdateTime line before package line".to_string());
                continue;
            };
            match parse_go_time(time_str) {
                Ok(ms) => p.last_update_time = Some(ms),
                Err(e) => {
                    errs.push(e);
                    p.last_update_time = Some(ZERO_TIME_UNIX_MS);
                }
            }
        } else if let Some((label, uid)) = package_dump_shared_user(line) {
            let Some(p) = cur_pkg.as_mut() else {
                errs.push("found sharedUser line before package line".to_string());
                continue;
            };
            // Go 出错时只 append err、不 continue，随后仍比较（PU_extractor:216-226）：
            // 解析失败 uid 为 0；包 uid != 0 → 再报 "uid different" 并 continue；
            // 包 uid == 0 → **仍置 SharedUserId**（Go 怪癖，逐行等价保留）。
            match app_id_from_string(uid) {
                Ok(u) if u == p.uid => p.shared_user_id = label.to_string(),
                Ok(_) => {
                    errs.push("sharedUser uid is different from package uid".to_string());
                }
                Err(e) => {
                    errs.push(e);
                    if p.uid != 0 {
                        errs.push("sharedUser uid is different from package uid".to_string());
                    } else {
                        p.shared_user_id = label.to_string();
                    }
                }
            }
        }
    }

    if let Some(p) = cur_pkg.take() {
        pkgs.insert(p.pkg_name.clone(), p);
    }
    (pkgs, errs)
}

/// `extractAppsFromAppOpsDump`（PU_X:70-114）。
pub fn extract_apps_from_app_ops_dump(s: &str) -> (HashMap<String, PackageInfo>, Vec<String>) {
    let mut pkgs: HashMap<String, PackageInfo> = HashMap::new();
    let mut errs: Vec<String> = Vec::new();

    let mut in_app_ops_section = false;
    let mut cur_uid: i32 = 0;

    for raw in s.split('\n') {
        let line = raw.trim();
        if let Some(service) = service_dump_service(line) {
            let in_section = service == "appops";
            if in_app_ops_section && !in_section {
                break;
            }
            if in_section {
                in_app_ops_section = true;
                continue;
            }
            continue;
        }
        if !in_app_ops_section {
            continue;
        }
        if let Some(uid) = uid_line_uid(line) {
            // Go：出错只记错、curUID 落 0，不中断（PU_X:95-100）。
            match app_id_from_string(uid) {
                Ok(u) => cur_uid = u,
                Err(e) => {
                    errs.push(e);
                    cur_uid = 0;
                }
            }
        }
        if let Some(package) = app_ops_package(line) {
            pkgs.insert(package.to_string(), PackageInfo::new(package, cur_uid));
        }
    }
    (pkgs, errs)
}

// ── 正则手工复刻（全部按 SubexpNames 语义：TrimSpace 整行、最左匹配、捕获值 TrimSpace）──

/// `^DUMP\s+OF\s+SERVICE\s+(?P<service>\S+):`（HU:32）。
fn service_dump_service(line: &str) -> Option<&str> {
    let line = line.trim();
    let rest = skip_word(line, "DUMP")?;
    let rest = skip_spaces1(rest)?;
    let rest = skip_word(rest, "OF")?;
    let rest = skip_spaces1(rest)?;
    let rest = skip_word(rest, "SERVICE")?;
    let rest = skip_spaces1(rest)?;
    // `(?P<service>\S+)` 贪婪后回溯到最后一个 ':'。
    let token_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let token = &rest[..token_end];
    let colon = token.rfind(':')?;
    if colon == 0 {
        return None;
    }
    Some(&token[..colon])
}

/// `^Uid\s+(?P<uid>\S+):`（PU_X:37）。
fn uid_line_uid(line: &str) -> Option<&str> {
    let line = line.trim();
    let rest = skip_word(line, "Uid")?;
    let rest = skip_spaces1(rest)?;
    nonspace_before_colon(rest)
}

/// `Package\s+(?P<package>\S+):`（PU_X:43，无锚）。
fn app_ops_package(line: &str) -> Option<&str> {
    for start in match_indices(line, "Package") {
        let Some(rest) = skip_spaces1(&line[start + "Package".len()..]) else {
            continue;
        };
        if let Some(v) = nonspace_before_colon(rest) {
            return Some(v);
        }
    }
    None
}

/// `Package\s+\[(?P<package>\S+)\]\s+\(.*`（PU_X:46，无锚）。
///
/// `\S+` 不跨空白，`]` 须为首个非空白 token 的尾字符（其后 `\s+\(`）。
fn package_dump_package(line: &str) -> Option<&str> {
    for start in match_indices(line, "Package") {
        let Some(rest) = skip_spaces1(&line[start + "Package".len()..]) else {
            continue;
        };
        let Some(rest) = rest.strip_prefix('[') else {
            continue;
        };
        let token_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let token = &rest[..token_end];
        let package = token.strip_suffix(']')?;
        if package.is_empty() {
            continue;
        }
        if let Some(after) = skip_spaces1(&rest[token_end..]) {
            if after.starts_with('(') {
                return Some(package);
            }
        }
    }
    None
}

/// `compat name=(?P<package>\S+)`（PU_X:49，无锚）。
fn package_dump_compat(line: &str) -> Option<&str> {
    for start in match_indices(line, "compat name=") {
        let rest = &line[start + "compat name=".len()..];
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        if end == 0 {
            continue;
        }
        return Some(&rest[..end]);
    }
    None
}

/// `^userId=(?P<uid>\d+)(\s+gids.*)?`（PU_X:40）。
fn user_id_uid(line: &str) -> Option<&str> {
    let line = line.trim();
    let rest = line.strip_prefix("userId=")?;
    let end = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if end == 0 {
        return None;
    }
    Some(&rest[..end])
}

/// `versionCode=(?P<versionCode>\d+)(\sminSdk=\S+)?\stargetSdk=\d+`（PU_X:52，无锚）。
///
/// `\s` 为**单个**空白字符（RE2 字符类），可选组优先（贪婪）后回退。
fn package_dump_version_code(line: &str) -> Option<&str> {
    for start in match_indices(line, "versionCode=") {
        let rest = &line[start + "versionCode=".len()..];
        let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digits == 0 {
            continue;
        }
        let version_code = &rest[..digits];
        let after = &rest[digits..];
        // 带可选组：`\s minSdk= \S+` 后 `\s targetSdk= \d+`
        if let Some(after) = one_space(after).and_then(|r| r.strip_prefix("minSdk=")) {
            let v_end = after.find(char::is_whitespace).unwrap_or(after.len());
            if v_end > 0 && target_sdk_after(&after[v_end..]) {
                return Some(version_code);
            }
        }
        // 不带可选组
        if target_sdk_after(after) {
            return Some(version_code);
        }
    }
    None
}

/// `\stargetSdk=\d+`（单空白）。
fn target_sdk_after(after: &str) -> bool {
    one_space(after)
        .and_then(|r| r.strip_prefix("targetSdk="))
        .is_some_and(|r| r.bytes().next().is_some_and(|b| b.is_ascii_digit()))
}

/// `versionName=(?P<versionName>\S+)`（PU_X:55，无锚）。
fn package_dump_version_name(line: &str) -> Option<&str> {
    for start in match_indices(line, "versionName=") {
        let rest = &line[start + "versionName=".len()..];
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        if end == 0 {
            continue;
        }
        return Some(&rest[..end]);
    }
    None
}

/// `firstInstallTime=(?P<time>.*)`（PU_X:61，无锚；捕获值 TrimSpace）。
fn first_install_time(line: &str) -> Option<&str> {
    let start = line.find("firstInstallTime=")?;
    Some(line[start + "firstInstallTime=".len()..].trim())
}

/// `lastUpdateTime=(?P<time>.*)`（PU_X:64，无锚；捕获值 TrimSpace）。
fn last_update_time(line: &str) -> Option<&str> {
    let start = line.find("lastUpdateTime=")?;
    Some(line[start + "lastUpdateTime=".len()..].trim())
}

/// `sharedUser=SharedUserSetting{\S+\s+(?P<label>\S+)/(?P<uid>\d+)}`（PU_X:58，无锚）。
///
/// `label` 贪婪回溯到最后一个 `/` 使 `uid` 为纯数字且以 `}` 收尾。
fn package_dump_shared_user(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    for start in match_indices(line, "sharedUser=SharedUserSetting{") {
        let rest = &line[start + "sharedUser=SharedUserSetting{".len()..];
        // `\S+`（hash）后须有空白
        let hash_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        if hash_end == rest.len() {
            continue;
        }
        let Some(rest) = skip_spaces1(&rest[hash_end..]) else {
            continue;
        };
        // label 贪婪：从最长往回找 "…/digits}"（'}' 须紧跟数字，不必是 token 尾）。
        let token_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let token = &rest[..token_end];
        for cut in (1..token.len()).rev() {
            if !token.is_char_boundary(cut) {
                continue;
            }
            let (label, tail) = token.split_at(cut);
            let Some(tail) = tail.strip_prefix('/') else {
                continue;
            };
            let digits = tail.bytes().take_while(|b| b.is_ascii_digit()).count();
            if digits == 0 || tail.as_bytes().get(digits) != Some(&b'}') {
                continue;
            }
            return Some((label, &tail[..digits]));
        }
    }
    None
}

// ── 词法小工具 ──

fn skip_word<'a>(s: &'a str, word: &str) -> Option<&'a str> {
    let rest = s.strip_prefix(word)?;
    match rest.chars().next() {
        Some(c) if c.is_alphanumeric() || c == '_' => None,
        _ => Some(rest),
    }
}

fn skip_spaces1(s: &str) -> Option<&str> {
    let end = s
        .char_indices()
        .find(|(_, c)| !is_go_space(*c))
        .map(|(i, _)| i)?;
    if end == 0 {
        None
    } else {
        Some(&s[end..])
    }
}

/// 单个 `\s` 字符（RE2 字符类语义）。
fn one_space(s: &str) -> Option<&str> {
    let mut chars = s.chars();
    if is_go_space(chars.next()?) {
        Some(chars.as_str())
    } else {
        None
    }
}

/// Go `\s`＝`[\t\n\f\r ]`（ASCII 定义，RE2）。
fn is_go_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0c' | '\r' | ' ')
}

fn nonspace_before_colon(rest: &str) -> Option<&str> {
    let token_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let token = &rest[..token_end];
    let colon = token.rfind(':')?;
    if colon == 0 {
        return None;
    }
    Some(&token[..colon])
}

/// 无锚正则的候选起点序列（最左优先）。
fn match_indices<'a>(haystack: &'a str, needle: &'static str) -> impl Iterator<Item = usize> + 'a {
    let mut offset = 0;
    let needle_len = needle.len();
    std::iter::from_fn(move || {
        let idx = haystack[offset..].find(needle)?;
        let pos = offset + idx;
        offset = pos + needle_len.max(1);
        Some(pos)
    })
}

/// `time.Parse("2006-01-02 15:04:05", s)`（UTC）→ Unix 毫秒。
///
/// 锚点：stdlib `getnum` 的 fixed 语义（format.go parse 开关）——月 `stdZeroMonth`/日
/// `stdZeroDay`/分 `stdZeroMinute`/秒 `stdZeroSecond` 固定恰好两位，仅时 `stdHour`("15")
/// 一或两位；秒范围 `sec < 0 || 60 <= sec`（**拒绝闰秒 60**）；多余尾文按 `extra text` 报错。
fn parse_go_time(s: &str) -> Result<i64, String> {
    let err = || {
        format!(
            "parsing time {:?} as \"2006-01-02 15:04:05\": cannot parse",
            s
        )
    };
    let Some((date, time)) = s.split_once(' ') else {
        return Err(err());
    };
    let mut d = date.split('-');
    let (Some(y), Some(m), Some(dv), None) = (d.next(), d.next(), d.next(), d.next()) else {
        return Err(err());
    };
    if y.len() != 4 || !y.bytes().all(|b| b.is_ascii_digit()) {
        return Err(err());
    }
    if m.len() != 2 || !m.bytes().all(|b| b.is_ascii_digit()) {
        return Err(err());
    }
    if dv.len() != 2 || !dv.bytes().all(|b| b.is_ascii_digit()) {
        return Err(err());
    }
    let year: i64 = y.parse().map_err(|_| err())?;
    let month: i64 = m.parse().map_err(|_| err())?;
    let day: i64 = dv.parse().map_err(|_| err())?;
    if !(1..=12).contains(&month) {
        return Err(format!("parsing time {:?}: month out of range", s));
    }
    if day < 1 || day > days_in_month(year, month) {
        return Err(format!("parsing time {:?}: day out of range", s));
    }

    let mut t = time;
    let hour = take_int(&mut t, false)?;
    let t2 = t.strip_prefix(':').ok_or_else(err)?;
    t = t2;
    let minute = take_int(&mut t, true)?;
    let t2 = t.strip_prefix(':').ok_or_else(err)?;
    t = t2;
    let second = take_int(&mut t, true)?;
    if !t.is_empty() {
        return Err(format!("parsing time {:?}: extra text: {:?}", s, t));
    }
    if hour > 23 {
        return Err(format!("parsing time {:?}: hour out of range", s));
    }
    if minute > 59 {
        return Err(format!("parsing time {:?}: minute out of range", s));
    }
    if second > 59 {
        return Err(format!("parsing time {:?}: second out of range", s));
    }

    let days = days_from_civil(year, month, day);
    let secs = days * 86_400 + hour * 3_600 + minute * 60 + second;
    Ok(secs * 1_000)
}

/// `getnum`：fixed 时恰两位，否则一位或两位。
fn take_int(s: &mut &str, fixed: bool) -> Result<i64, String> {
    let digits = s.bytes().take_while(|b| b.is_ascii_digit()).count();
    let want = if fixed { 2 } else { digits.min(2) };
    if digits == 0 || (fixed && digits < 2) {
        return Err("cannot parse".to_string());
    }
    let (num, rest) = s.split_at(want);
    *s = rest;
    num.parse().map_err(|_| "cannot parse".to_string())
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        _ => 0,
    }
}

/// Howard Hinnant `civil_from_days` 的逆运算。
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
DUMP OF SERVICE package:
Packages:
  Package [com.example.alpha] (aaaa111):
    userId=10001 gids=[3003]
    versionCode=94 minSdk=21 targetSdk=19
    versionName=4.0.3
    firstInstallTime=2014-12-05 14:23:12
    lastUpdateTime=2014-12-05 18:23:12
  Package [com.example.beta] (bbbb222):
    userId=10002
    compat name=com.example.beta.compat
    versionCode=10 targetSdk=19
  Package [com.example.shared] (cccc333):
    userId=10003
    sharedUser=SharedUserSetting{d4e2481 com.example.shared.uid/10003}
Hidden system packages:
DUMP OF SERVICE appops:
Uid u0a25:
Package com.example.gamma:
Uid bad:
Package com.example.delta:
";

    #[test]
    fn extracts_package_dump_with_flush_and_guards() {
        let (pkgs, errs) = extract_apps_from_package_dump(SAMPLE);
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(pkgs.len(), 3);
        let alpha = &pkgs["com.example.alpha"];
        assert_eq!(alpha.uid, 10001);
        assert_eq!(alpha.version_code, Some(94));
        assert_eq!(alpha.version_name.as_deref(), Some("4.0.3"));
        assert_eq!(
            alpha.first_install_time,
            Some(parse_go_time("2014-12-05 14:23:12").unwrap())
        );
        assert_eq!(
            alpha.last_update_time,
            Some(parse_go_time("2014-12-05 18:23:12").unwrap())
        );
        // compat name 覆盖 pkg_name（PU_X:163）。
        let beta = &pkgs["com.example.beta.compat"];
        assert_eq!(beta.uid, 10002);
        assert_eq!(beta.version_code, Some(10));
        // sharedUser uid 相同 → 置 label。
        let shared = &pkgs["com.example.shared"];
        assert_eq!(shared.shared_user_id, "com.example.shared.uid");
    }

    #[test]
    fn shared_user_uid_mismatch_skips_with_error() {
        let input = "DUMP OF SERVICE package:\nPackages:\n  Package [p.x] (aa):\n    userId=10\n    sharedUser=SharedUserSetting{h label/20}\n";
        let (pkgs, errs) = extract_apps_from_package_dump(input);
        assert_eq!(errs, vec!["sharedUser uid is different from package uid"]);
        assert_eq!(pkgs["p.x"].shared_user_id, "");
    }

    #[test]
    fn shared_user_parse_error_pkg_uid_zero_still_sets_label() {
        // 包 userId 行 uid 非数字 "abc" 换算失败、包 uid 落 0（userIDRE `^userId=(\d+)`
        // 不匹配整行跳过，不报错）；sharedUser uid 纯数字超 int64 触发 AppIDFromString
        // Atoi 错误——Go 只 append err、不 continue，随后仍比较（PU_extractor:216-226），
        // uid(0)==0 → 仍置 SharedUserId（Go 怪癖，逐行等价保留）。
        let input = "DUMP OF SERVICE package:\nPackages:\n  Package [p.x] (aa):\n    userId=abc\n    sharedUser=SharedUserSetting{h label/99999999999999999999}\n";
        let (pkgs, errs) = extract_apps_from_package_dump(input);
        assert_eq!(errs, vec!["error getting appID from string"]); // 仅 1 条解析错误
        assert_eq!(pkgs["p.x"].shared_user_id, "label");
    }

    #[test]
    fn shared_user_parse_error_pkg_uid_nonzero_reports_uid_different() {
        // 包 uid != 0：Go 解析错误后仍比较，再追加 "uid different" 并 continue（不置 label）。
        let input = "DUMP OF SERVICE package:\nPackages:\n  Package [p.x] (aa):\n    userId=10\n    sharedUser=SharedUserSetting{h label/99999999999999999999}\n";
        let (pkgs, errs) = extract_apps_from_package_dump(input);
        assert_eq!(
            errs,
            vec![
                "error getting appID from string",
                "sharedUser uid is different from package uid",
            ]
        );
        assert_eq!(pkgs["p.x"].shared_user_id, "");
    }

    #[test]
    fn nil_guard_reports_before_package_line() {
        let input = "DUMP OF SERVICE package:\nPackages:\n    userId=10\n    compat name=x\n    versionName=1\n";
        let (pkgs, errs) = extract_apps_from_package_dump(input);
        assert!(pkgs.is_empty());
        assert_eq!(
            errs,
            vec![
                "found userId line before package line",
                "found compat line before package line",
                "found versionName line before package line",
            ]
        );
    }

    #[test]
    fn first_install_time_parse_failure_writes_zero_time() {
        let input = "DUMP OF SERVICE package:\nPackages:\n  Package [p.x] (aa):\n    firstInstallTime=not-a-time\n";
        let (pkgs, errs) = extract_apps_from_package_dump(input);
        assert_eq!(errs.len(), 1);
        assert_eq!(pkgs["p.x"].first_install_time, Some(ZERO_TIME_UNIX_MS));
    }

    #[test]
    fn version_code_overflow_records_error_and_skips() {
        let input = "DUMP OF SERVICE package:\nPackages:\n  Package [p.x] (aa):\n    versionCode=99999999999999999999999 targetSdk=19\n";
        let (pkgs, errs) = extract_apps_from_package_dump(input);
        assert_eq!(errs.len(), 1);
        assert!(errs[0].contains("error getting version code from string"));
        assert_eq!(pkgs["p.x"].version_code, None);
    }

    #[test]
    fn extracts_appops_dump_with_abbreviated_uid() {
        let (pkgs, errs) = extract_apps_from_app_ops_dump(SAMPLE);
        // "Uid bad:" 换算失败只记错。
        assert_eq!(errs.len(), 1);
        assert_eq!(pkgs.len(), 2);
        assert_eq!(pkgs["com.example.gamma"].uid, 10025);
        assert_eq!(pkgs["com.example.delta"].uid, 0);
    }

    #[test]
    fn bug_report_merges_dump_first_sorted() {
        let (pkgs, errs) = extract_apps_from_bug_report(SAMPLE);
        assert_eq!(errs.len(), 1);
        let names: Vec<&str> = pkgs.iter().map(|p| p.pkg_name.as_str()).collect();
        // dump 优先 + (pkg_name, uid) 定序。
        assert_eq!(
            names,
            vec![
                "com.example.alpha",
                "com.example.beta.compat",
                "com.example.delta",
                "com.example.gamma",
                "com.example.shared",
            ]
        );
    }

    #[test]
    fn service_dump_regex_matches_go() {
        assert_eq!(
            service_dump_service("DUMP OF SERVICE package:"),
            Some("package")
        );
        assert_eq!(
            service_dump_service("  DUMP OF SERVICE appops:"),
            Some("appops")
        );
        assert_eq!(service_dump_service("DUMP OF SERVICE a:b:"), Some("a:b"));
        assert_eq!(service_dump_service("DUMP OF SERVICE package"), None);
        assert_eq!(service_dump_service("------ DUMP OF SERVICE x -----"), None);
    }

    #[test]
    fn package_dump_lines_match_go_regex_shapes() {
        assert_eq!(
            package_dump_package("Package [com.x.y] (112233a)"),
            Some("com.x.y")
        );
        assert_eq!(package_dump_package("Package [com.x]  (a)"), Some("com.x"));
        assert_eq!(package_dump_package("Package [com.x](a)"), None);
        assert_eq!(package_dump_package("Package android:"), None);
        assert_eq!(
            package_dump_compat("    compat name=com.example.beta.compat"),
            Some("com.example.beta.compat")
        );
        assert_eq!(user_id_uid("userId=10001 gids=[3003]"), Some("10001"));
        assert_eq!(user_id_uid("userId="), None);
        assert_eq!(
            package_dump_version_code("versionCode=94 minSdk=21 targetSdk=19"),
            Some("94")
        );
        assert_eq!(
            package_dump_version_code("versionCode=10 targetSdk=19"),
            Some("10")
        );
        assert_eq!(package_dump_version_code("versionCode=10 minSdk=19"), None);
        assert_eq!(
            package_dump_version_name("versionName=4.0.3"),
            Some("4.0.3")
        );
        assert_eq!(
            first_install_time("firstInstallTime=2014-12-05 14:23:12 "),
            Some("2014-12-05 14:23:12")
        );
        assert_eq!(
            package_dump_shared_user(
                "sharedUser=SharedUserSetting{d4e2481 android.uid.bluetooth/1002}"
            ),
            Some(("android.uid.bluetooth", "1002"))
        );
        // label 贪婪取最后一个 "/"（其后须为数字+}）。
        assert_eq!(
            package_dump_shared_user("sharedUser=SharedUserSetting{h a/b/1002}"),
            Some(("a/b", "1002"))
        );
        assert_eq!(
            package_dump_shared_user("sharedUser=SharedUserSetting{h label/12x}"),
            None
        );
    }

    #[test]
    fn parse_go_time_matches_go_layout() {
        assert_eq!(parse_go_time("2014-12-05 14:23:12"), Ok(1_417_789_392_000));
        // 分/秒 stdZero* 固定两位：单位数分/秒 Go 拒绝。
        assert!(parse_go_time("1970-01-01 0:0:0").is_err());
        // 时一位合法（stdHour 非 fixed）。
        assert_eq!(parse_go_time("1970-01-01 0:00:00"), Ok(0));
        // 秒拒绝闰秒 60（`60 <= sec`）。
        assert!(parse_go_time("2014-12-05 14:23:60").is_err());
        assert!(parse_go_time("2014-12-05 14:23").is_err());
        assert!(parse_go_time("2014-12-05 14:23:12 x").is_err());
        assert!(parse_go_time("2014-13-05 14:23:12").is_err());
        assert!(parse_go_time("2014-2-05 14:23:12").is_err());
        assert!(parse_go_time("2015-02-29 00:00:00").is_err());
        assert!(parse_go_time("2016-02-29 00:00:00").is_ok());
    }
}
