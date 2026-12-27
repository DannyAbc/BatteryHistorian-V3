//! `packageutils`（packageutils.go:30-208）冻结复刻：AppID／缩写 UID／
//! syncAdapter→package 猜测。`PackageInfo` 只取 `pkg_name`/`uid`。
//!
//! 冻结 `syncAdapterToPackageName`（:60-105）是 Go map：等长 key 同时命中时
//! 遍历序无定义。Rust 以 key 字典序作确定性 tie-break（登记为显式安全分歧）；
//! 第二段按 packages 输入序、仅在 pkg_name 严格更长时替换。

use std::sync::LazyLock;

use crate::subexp::{subexp_names, Regex};

const PER_USER_RANGE: i32 = 100_000;
const FIRST_APPLICATION_UID: i32 = 10_000;
const FIRST_ISOLATED_UID: i32 = 99_000;
const FIRST_SHARED_APPLICATION_GID: i32 = 50_000;
const LAST_SHARED_APPLICATION_GID: i32 = 59_999;

static ABR_UID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"u(?P<userId>\d+)(?P<aidType>[ias])(?P<appId>\d+)"));

/// 冻结 `usagepb.PackageInfo` 的 activity 所需子集。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageInfo {
    pub pkg_name: String,
    pub uid: i32,
}

/// packageutils.go:60-105 全量 42 项。
const SYNC_ADAPTER_TO_PACKAGE_NAME: [(&str, &str); 42] = [
    ("com.android.calendar", "com.android.providers.calendar"),
    ("com.android.contacts", "com.android.providers.contacts"),
    ("com.android.gmail.ui", "com.google.android.gm"),
    (
        "com.android.inputmethod.japanese",
        "com.google.android.inputmethod.japanese",
    ),
    (
        "com.android.inputmethod.korean",
        "com.google.android.inputmethod.korean",
    ),
    (
        "com.android.inputmethod.latin",
        "com.google.android.inputmethod.latin",
    ),
    (
        "com.android.inputmethod.pinyin",
        "com.google.android.inputmethod.pinyin",
    ),
    ("com.android.mail.notifier", "com.google.android.gm"),
    (
        "com.google.android.apps.bigtop",
        "com.google.android.apps.inbox",
    ),
    (
        "com.google.android.apps.docs.editors.kix",
        "com.google.android.apps.docs.editors.docs",
    ),
    (
        "com.google.android.apps.docs.editors.punch",
        "com.google.android.apps.docs.editors.slides",
    ),
    (
        "com.google.android.apps.docs.editors.ritz",
        "com.google.android.apps.docs.editors.sheets",
    ),
    (
        "com.google.android.apps.docs.editors.sketchy",
        "com.google.android.apps.docs.editors.slides",
    ),
    (
        "com.google.android.apps.docs.editors.trix",
        "com.google.android.apps.docs.editors.sheets",
    ),
    (
        "com.google.android.apps.hangouts.content.EsProvider",
        "com.google.android.talk",
    ),
    (
        "com.google.android.apps.inputmethod.pinyin",
        "com.google.android.inputmethod.pinyin",
    ),
    (
        "com.google.android.apps.photos.content",
        "com.google.android.apps.plus",
    ),
    (
        "com.google.android.apps.photos.GooglePhotoDownsyncProvider",
        "com.google.android.apps.plus",
    ),
    (
        "com.google.android.finsky.AppIconProvider",
        "com.android.vending",
    ),
    (
        "com.google.android.finsky.QSBSuggestionsProvider2",
        "com.android.vending",
    ),
    (
        "com.google.android.finsky.RecentSuggestionsProvider",
        "com.android.vending",
    ),
    (
        "com.google.android.gm2.accountcache",
        "com.google.android.gm",
    ),
    (
        "com.google.android.gm2.conversation.provider",
        "com.google.android.gm",
    ),
    (
        "com.google.android.gmail.attachmentprovider",
        "com.google.android.gm",
    ),
    (
        "com.google.android.gmail.conversation.provider",
        "com.google.android.gm",
    ),
    ("com.google.android.gmail.provider", "com.google.android.gm"),
    (
        "com.google.android.inputmethod.dictionarypack",
        "com.google.android.inputmethod.latin",
    ),
    (
        "com.google.android.launcher.settings",
        "com.google.android.googlequicksearchbox",
    ),
    (
        "com.google.android.location.copresence",
        "com.google.android.gms",
    ),
    (
        "com.google.android.location.internal",
        "com.google.android.gms",
    ),
    (
        "com.google.android.location.reporting",
        "com.google.android.gms",
    ),
    (
        "com.google.android.maps.NavigationAvailabilityProvider",
        "com.google.android.apps.maps",
    ),
    (
        "com.google.android.providers.talk",
        "com.google.android.gsf",
    ),
    (
        "com.google.android.velvet.extradex.ExtraDexHostProvider",
        "com.google.android.googlequicksearchbox",
    ),
    (
        "com.google.contacts.gal.provider",
        "com.google.android.syncadapters.contacts",
    ),
    ("com.google.plus.platform", "com.google.android.apps.plus"),
    ("com.google.settings", "com.google.android.gsf"),
    (
        "contacts;com.android.contacts",
        "com.android.providers.contacts",
    ),
    ("gmail-appindexing", "com.google.android.gm"),
    ("gmail-disnot", "com.google.android.gm"),
    ("gmail-ls", "com.google.android.gm"),
    ("subscribedfeeds", "com.google.android.gsf"),
];

/// `strconv.Atoi`（strconv/number.go:137-151,258-260）语义与错误文本。
fn atoi(s: &str) -> Result<i64, String> {
    let err = |reason: &str| format!("strconv.Atoi: parsing {s:?}: {reason}");
    let (neg, digits) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(err("invalid syntax"));
    }
    let mut acc: u64 = 0;
    for b in digits.bytes() {
        acc = acc
            .checked_mul(10)
            .and_then(|a| a.checked_add((b - b'0') as u64))
            .ok_or_else(|| err("value out of range"))?;
    }
    let limit = if neg {
        i64::MAX as u64 + 1
    } else {
        i64::MAX as u64
    };
    if acc > limit {
        return Err(err("value out of range"));
    }
    Ok(if neg {
        (acc as i64).wrapping_neg()
    } else {
        acc as i64
    })
}

/// packageutils.go:168-175 `AppID`（Go `%` 向零截断）。
pub fn app_id(uid: i32) -> i32 {
    let u = uid % PER_USER_RANGE;
    if (FIRST_SHARED_APPLICATION_GID..=LAST_SHARED_APPLICATION_GID).contains(&u) {
        return u + FIRST_APPLICATION_UID - FIRST_SHARED_APPLICATION_GID;
    }
    u
}

/// packageutils.go:179-208 `AppIDFromString`。
pub fn app_id_from_string(uid: &str) -> (i32, Option<String>) {
    if uid.is_empty() {
        return (0, None);
    }
    if let Some(caps) = subexp_names(&ABR_UID_RE, uid) {
        let i = match atoi(caps.get("appId")) {
            Ok(v) => v,
            Err(e) => return (0, Some(format!("error getting appID from string: {e}"))),
        };
        let app = i as i32;
        return match caps.get("aidType") {
            "i" => (app.wrapping_add(FIRST_ISOLATED_UID), None),
            "a" => (app.wrapping_add(FIRST_APPLICATION_UID), None),
            "s" => (app, None),
            other => (app, Some(format!("unknown appIdType: {other}"))),
        };
    }
    match atoi(uid) {
        Ok(i) => (app_id(i as i32), None),
        Err(e) => (0, Some(format!("error getting appID from string: {e}"))),
    }
}

/// packageutils.go:109-133 `guessPackageJustFromIdentifier`（候选序由调用方给定）。
fn guess_package_just_from_identifier<'a>(
    s: &str,
    candidates: &[&'a PackageInfo],
) -> Option<&'a PackageInfo> {
    let mut key_found = "";
    let mut mapped = s;
    for (key, val) in SYNC_ADAPTER_TO_PACKAGE_NAME.iter() {
        if s.contains(key) && {
            // 最长 key；等长按字典序最小者（显式安全分歧的确定性 tie-break）。
            key.len() > key_found.len() || (key.len() == key_found.len() && *key < key_found)
        } {
            mapped = val;
            key_found = key;
        }
    }
    let mut likeliest: Option<&'a PackageInfo> = None;
    for pkg in candidates {
        if mapped.contains(&pkg.pkg_name)
            && (likeliest.is_none() || likeliest.unwrap().pkg_name.len() < pkg.pkg_name.len())
        {
            likeliest = Some(pkg);
        }
    }
    likeliest
}

/// packageutils.go:137-164 `GuessPackage`：返回 (pkg, err)。
pub fn guess_package<'a>(
    identifier: &str,
    uid: &str,
    pkgs: &'a [PackageInfo],
) -> (Option<&'a PackageInfo>, Option<String>) {
    let (u, err) = app_id_from_string(uid);
    if u == 0 {
        return (
            guess_package_just_from_identifier(identifier, &collect(pkgs)),
            err,
        );
    }

    let mut matched: Vec<usize> = Vec::new();
    let mut missing: Vec<usize> = Vec::new();
    for (i, pkg) in pkgs.iter().enumerate() {
        let a = app_id(pkg.uid);
        if a == 0 {
            missing.push(i);
        } else if a == u {
            matched.push(i);
        }
    }
    if matched.len() == 1 {
        return (Some(&pkgs[matched[0]]), err);
    }
    // append(missingUids, matchedUids...) 保持各自 packages 输入序。
    let mut candidates: Vec<&PackageInfo> = Vec::with_capacity(missing.len() + matched.len());
    for i in missing.into_iter().chain(matched) {
        candidates.push(&pkgs[i]);
    }
    (
        guess_package_just_from_identifier(identifier, &candidates),
        err,
    )
}

fn collect(pkgs: &[PackageInfo]) -> Vec<&PackageInfo> {
    pkgs.iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkgs() -> Vec<PackageInfo> {
        vec![
            PackageInfo {
                pkg_name: "android".to_string(),
                uid: 1000,
            },
            PackageInfo {
                pkg_name: "com.example.alpha".to_string(),
                uid: 10107,
            },
        ]
    }

    #[test]
    fn packages_app_id_forms() {
        assert_eq!(app_id(10107), 10107);
        assert_eq!(app_id(1110007), 10007);
        assert_eq!(app_id(50_000), 10_000);
        assert_eq!(app_id(50_010), 10_010);
        assert_eq!(app_id(59_999), 19_999);
        assert_eq!(app_id_from_string("").0, 0);
        assert_eq!(app_id_from_string("10001").0, 10001);
        assert_eq!(app_id_from_string("u0a25").0, 10025);
        assert_eq!(app_id_from_string("u0i5").0, 99005);
        assert_eq!(app_id_from_string("u0s7").0, 7);
        assert_eq!(app_id_from_string("u2s50010").0, 50010);
        assert_eq!(app_id_from_string("50010").0, 10010);
        let (u, err) = app_id_from_string("text");
        assert_eq!(u, 0);
        assert!(err.unwrap().starts_with("error getting appID from string:"));
    }

    #[test]
    fn packages_longest_key_and_pkg_name() {
        let p = pkgs();
        let (pkg, err) = guess_package("com.example.alpha", "", &p);
        assert!(err.is_none());
        assert_eq!(pkg.unwrap().uid, 10107);
        // 最长 key：gm2.conversation.provider 胜过 gmail.provider？
        // 转换串 com.google.android.gm 含 "android" → 命中 android 包（冻结注释所述）。
        let (pkg, _) = guess_package("com.google.android.gm2.conversation.provider", "", &p);
        assert_eq!(pkg.unwrap().pkg_name, "android");
        let google = vec![
            PackageInfo {
                pkg_name: "com.google.android.gm".to_string(),
                uid: 10001,
            },
            PackageInfo {
                pkg_name: "com.google.android.gsf".to_string(),
                uid: 10002,
            },
        ];
        let (pkg, _) = guess_package("com.google.android.gm2.conversation.provider", "", &google);
        assert_eq!(pkg.unwrap().pkg_name, "com.google.android.gm");
        // uid 命中唯一包时不看 identifier。
        let (pkg, _) = guess_package("whatever", "10107", &p);
        assert_eq!(pkg.unwrap().pkg_name, "com.example.alpha");
    }
}
