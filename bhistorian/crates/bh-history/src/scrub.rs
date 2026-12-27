//! PII 清洗（M1-2-c）。
//!
//! 锚点：`HU` = 冻结树 `historianutils/historianutils.go`：`piiEmailRE` HU:35、
//! `piiSyncRE` HU:38、`ScrubPII` HU:41-58。
//!
//! 不引 regex crate，按 Go regexp 的「最左匹配 + 贪婪回溯」语义手工复刻：
//! - email 形 `(?P<prefix>\S+/)?(?P<account>\S+)@(?P<suffix>\S+\.\S+)`：
//!   前缀组先尝试（贪婪取最右的 `/`），account 贪婪后回溯到最右可用的 `@`，
//!   suffix 贪婪到所在 `\S` 区段末尾（要求 `@` 之后存在非末尾的 `.`）；
//!   前缀组整体失败后退回无前缀情形。
//! - sync 形 `(?P<prefix>\*sync\*/\S+/)(?P<account>\S+)`：从最左的 `*sync*/`
//!   开始，前缀贪婪取该区段内最后一个其後仍有字符的 `/`。
//!
//! 替换结果：email → `prefix + "XXX@" + suffix`；sync → `prefix + "XXX"`；
//! 未命中时原样返回（Go 侧 `SubexpNames` 已先 `TrimSpace`，故只在命中时丢空白）。

/// `ScrubPII`（HU:50-58）。
pub fn scrub_pii(input: &str) -> String {
    let trimmed = input.trim();
    let chars: Vec<char> = trimmed.chars().collect();

    for run in non_space_runs(&chars) {
        if let Some((prefix, suffix)) = email_match(run) {
            return format!("{}XXX@{}", prefix, suffix);
        }
    }
    for run in non_space_runs(&chars) {
        if let Some(prefix) = sync_prefix(run) {
            return format!("{}XXX", prefix);
        }
    }
    input.to_string()
}

/// Go `\S` 的补集：ASCII 空白 `[\t\n\f\r ]`。
fn is_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{0c}' | '\r' | ' ')
}

fn non_space_runs(chars: &[char]) -> Vec<&[char]> {
    let mut runs = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if is_space(chars[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && !is_space(chars[i]) {
            i += 1;
        }
        runs.push(&chars[start..i]);
    }
    runs
}

/// email 形匹配：返回（prefix, suffix）。
fn email_match(run: &[char]) -> Option<(String, String)> {
    let slashes: Vec<usize> = run
        .iter()
        .enumerate()
        .filter(|(_, c)| **c == '/')
        .map(|(i, _)| i)
        .collect();
    let ats: Vec<usize> = run
        .iter()
        .enumerate()
        .filter(|(_, c)| **c == '@')
        .map(|(i, _)| i)
        .collect();

    // 前缀组贪婪：从最右的 '/' 回溯。
    for &slash in slashes.iter().rev() {
        if let Some(at) = valid_at(run, &ats, slash) {
            return Some((take(run, 0, slash + 1), take(run, at + 1, run.len())));
        }
    }
    // 无前缀情形。
    if let Some(at) = valid_at(run, &ats, 0) {
        return Some((String::new(), take(run, at + 1, run.len())));
    }
    None
}

/// `account` 非空（`at > after + 0`）且 `suffix = \S+\.\S+` 可匹配（`at` 之后存在
/// 非末尾的 `.`）；从最右的 `@` 回溯。
fn valid_at(run: &[char], ats: &[usize], after: usize) -> Option<usize> {
    for &at in ats.iter().rev() {
        if at <= after {
            continue;
        }
        // account 至少一个字符：at > after 已保证 run[after..at] 非空。
        let suffix_start = at + 1;
        if suffix_start >= run.len() {
            continue;
        }
        let has_dot = (suffix_start..run.len() - 1).any(|i| run[i] == '.');
        if has_dot {
            return Some(at);
        }
    }
    None
}

/// sync 形的 prefix 部分（`*sync*/\S+/`）。
fn sync_prefix(run: &[char]) -> Option<String> {
    const LITERAL: [char; 7] = ['*', 's', 'y', 'n', 'c', '*', '/'];
    let mut s = 0;
    while s + LITERAL.len() <= run.len() {
        if run[s..s + LITERAL.len()] == LITERAL {
            let rest_start = s + LITERAL.len();
            let mut last = None;
            for i in (rest_start..run.len()).rev() {
                if run[i] == '/' && i + 1 < run.len() {
                    last = Some(i);
                    break;
                }
            }
            if let Some(i) = last {
                return Some(take(run, s, i + 1));
            }
        }
        s += 1;
    }
    None
}

fn take(run: &[char], start: usize, end: usize) -> String {
    run[start..end].iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// HU:41-58 文档中的两个示例。
    #[test]
    fn scrub_pii_doc_examples() {
        assert_eq!(
            scrub_pii(
                "com.google.android.apps.plus.content.EsProvider/com.google/john.doe@gmail.com/extra"
            ),
            "com.google.android.apps.plus.content.EsProvider/com.google/XXX@gmail.com/extra"
        );
        assert_eq!(
            scrub_pii("*sync*/com.app.android.conversations/com.app.android.account/Mr. Noogler"),
            "*sync*/com.app.android.conversations/com.app.android.account/XXX"
        );
    }

    #[test]
    fn scrub_pii_preserves_pre_scrubbed_and_plain_input() {
        assert_eq!(
            scrub_pii("gmail-ls/com.google/XXX@gmail.com"),
            "gmail-ls/com.google/XXX@gmail.com"
        );
        assert_eq!(scrub_pii("plain"), "plain");
        assert_eq!(scrub_pii(""), "");
    }

    /// 无 `@` 无 `*sync*/` 不改动；`@` 后无 `.` 不匹配。
    #[test]
    fn scrub_pii_requires_matching_shape() {
        assert_eq!(scrub_pii("a/b@c"), "a/b@c");
        assert_eq!(
            scrub_pii("com.google.android.talk"),
            "com.google.android.talk"
        );
        // 最左可见 email 在第二个区段：`z@w.v` 命中，故整体返回重建串。
        assert_eq!(scrub_pii("x@y z@w.v"), "XXX@w.v");
    }

    /// 多 `@`：贪婪 account 回溯到最右可用 `@`。
    #[test]
    fn scrub_pii_multiple_at_signs() {
        assert_eq!(scrub_pii("p/q@a@b.c"), "p/XXX@b.c");
        assert_eq!(scrub_pii("a@b.c@d"), "XXX@b.c@d");
    }

    /// sync 取最后一个其後仍有字符的 `/`。
    #[test]
    fn scrub_pii_sync_prefix_backtracks() {
        assert_eq!(scrub_pii("*sync*/a/b/c/d"), "*sync*/a/b/c/XXX");
        assert_eq!(scrub_pii("*sync*/a/"), "*sync*/a/");
    }
}
