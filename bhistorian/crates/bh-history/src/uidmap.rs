//! 多用户 UID 映射与包名匹配（M1-2-c）。
//!
//! 锚点：`GO` = `parseutils/parseutils.go`：`PackageUIDMapping` GO:3291-3304、
//! `UIDAndPackageNameMapping` GO:3306-3371、`matchServiceWithPackageInfo` GO:3373-3468、
//! `packageName` GO:3470-3480、`CheckinApkLineRE` GO:103。
//! `PKG` = `packageutils/packageutils.go`：`syncAdapterToPackageName` PKG:60-105、
//! `guessPackageJustFromIdentifier` PKG:109-133、`GuessPackage` PKG:137-164、`AppID` PKG:168-175。
//! `CGO` = `checkinparse/checkin_parse.go`：`sharedUIDLabelMap` CGO:137-148、
//! `packageNameToSharedUIDMap` CGO:152-233、`KnownUIDs` CGO:237-326、
//! `PackageUIDGroupName` CGO:401-403、`GroupName` CGO:1189-1191。
//!
//! 偏差：Go map 迭代序不复刻。`guessPackageJustFromIdentifier` 的「最长 key」表按
//! 源码书写顺序线性扫描（等长 key 同时命中时取先者，Go 侧不确定）。
//! `PackageInfo` 是 `usagepb.PackageInfo` 的裁剪（仅 pkg_name/uid/shared_user_id）。

use std::collections::HashMap;

use crate::appid::{app_id, app_id_from_string};

/// `usagepb.PackageInfo` 的裁剪形态。
///
/// M1-2-d 扩字段：`version_code`/`version_name`/`first_install_time`/`last_update_time`
/// 对应 proto 的 `VersionCode`/`VersionName`/`FirstInstallTime`/`LastUpdateTime`
/// （PU_X:184/190/200/210 落盘），仍不覆盖 proto 的其余字段。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackageInfo {
    pub pkg_name: String,
    pub uid: i32,
    pub shared_user_id: String,
    pub version_code: Option<i32>,
    pub version_name: Option<String>,
    /// Unix 毫秒。
    pub first_install_time: Option<i64>,
    /// Unix 毫秒。
    pub last_update_time: Option<i64>,
}

impl PackageInfo {
    pub fn new(pkg_name: impl Into<String>, uid: i32) -> Self {
        Self {
            pkg_name: pkg_name.into(),
            uid,
            shared_user_id: String::new(),
            version_code: None,
            version_name: None,
            first_install_time: None,
            last_update_time: None,
        }
    }

    pub fn with_shared_user_id(mut self, suid: impl Into<String>) -> Self {
        self.shared_user_id = suid.into();
        self
    }

    pub fn with_version_code(mut self, vc: i32) -> Self {
        self.version_code = Some(vc);
        self
    }

    pub fn with_version_name(mut self, vn: impl Into<String>) -> Self {
        self.version_name = Some(vn.into());
        self
    }

    pub fn with_first_install_time(mut self, ms: i64) -> Self {
        self.first_install_time = Some(ms);
        self
    }

    pub fn with_last_update_time(mut self, ms: i64) -> Self {
        self.last_update_time = Some(ms);
        self
    }
}

/// `PackageUIDMapping`（GO:3291-3304）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackageUIDMapping {
    /// UID → 包名（共享 UID 以 `;` 连接）。
    pub uid_to_package: HashMap<i32, String>,
    /// 包名 → appID。
    pub package_to_uid: HashMap<String, i32>,
    /// UID → 共享 UID 组名（预定义名或 `SharedUserID(<label>)`）。
    pub shared_uid_name: HashMap<i32, String>,
    /// 生成映射所用的包列表。
    pub pkg_list: Vec<PackageInfo>,
}

/// `UIDAndPackageNameMapping`（GO:3306-3371）。
pub fn uid_and_package_name_mapping(
    checkin: &str,
    pkgs: &[PackageInfo],
) -> (PackageUIDMapping, Vec<String>) {
    let mut m: HashMap<i32, String> = HashMap::new();
    let mut p: HashMap<String, i32> = HashMap::new();
    let mut s: HashMap<i32, String> = HashMap::new();
    let mut errs: Vec<String> = Vec::new();

    // 第一趟：checkin log 的 apk 行（GO:3315-3338）。
    for l in checkin.split('\n') {
        let Some((uid_str, apk)) = checkin_apk_line(l) else {
            continue;
        };
        let uid = match uid_str.parse::<i32>() {
            Ok(u) => u,
            Err(_) => {
                let reason = if uid_str.parse::<i64>().is_ok() {
                    "value out of range"
                } else {
                    "invalid syntax"
                };
                errs.push(format!(
                    "invalid UID in checkin 'apk' line: \"strconv.ParseInt: parsing \\\"{}\\\": {}\"",
                    uid_str, reason
                ));
                continue;
            }
        };
        if let Some(n) = m.get(&uid) {
            if !n.contains(&apk) {
                m.insert(uid, format!("{};{}", n, apk));
            }
        } else {
            m.insert(uid, apk.clone());
        }
        let app_id_value = app_id(uid);
        match p.get(&apk) {
            Some(&i) if i != app_id_value => errs.push(format!(
                "duplicate package names found with different UIDs: {} and {}",
                i, app_id_value
            )),
            _ => {
                p.insert(apk, app_id_value);
            }
        }
    }

    // 第二趟：package list 增补（GO:3340-3368）。
    for pkg in pkgs {
        match p.get(&pkg.pkg_name) {
            None => {
                p.insert(pkg.pkg_name.clone(), pkg.uid);
            }
            Some(&i) if i != pkg.uid => errs.push(format!(
                "mismatched UIDs between checkin log and package list: {} and {}",
                i, pkg.uid
            )),
            _ => {}
        }

        if let Some(n) = m.get(&pkg.uid) {
            if !n.contains(&pkg.pkg_name) {
                m.insert(pkg.uid, format!("{};{}", n, pkg.pkg_name));
            }
        } else {
            m.insert(pkg.uid, pkg.pkg_name.clone());
        }

        if pkg.uid != 0 && !pkg.shared_user_id.is_empty() {
            let mut gn = group_name(&pkg.shared_user_id).to_string();
            if gn.is_empty() {
                gn = format!("SharedUserID({})", pkg.shared_user_id);
            }
            if let Some(c) = s.get(&pkg.uid) {
                if c != &gn {
                    errs.push(format!(
                        "uid {} had different shared user IDs: \"{}\" vs \"{}\"",
                        pkg.uid, c, gn
                    ));
                    continue;
                }
            }
            s.insert(pkg.uid, gn);
        }
    }

    (
        PackageUIDMapping {
            uid_to_package: m,
            package_to_uid: p,
            shared_uid_name: s,
            pkg_list: pkgs.to_vec(),
        },
        errs,
    )
}

/// `matchServiceWithPackageInfo`（GO:3373-3468）：命中结果写入 `suid.pkg`。
pub fn match_service_with_package_info(
    pum: &PackageUIDMapping,
    suid: &mut crate::types::ServiceUID,
) -> Result<(), String> {
    let uid = app_id_from_string(&suid.uid)?;

    // 先查硬编码 UID（uid==0 跳过但不提前返回，GO:3380-3397）。
    if uid != 0 {
        if let Some(n) = known_uid(uid) {
            suid.pkg = Some(PackageInfo::new(n, uid));
            return Ok(());
        }
        if let Some(n) = pum.shared_uid_name.get(&uid) {
            suid.pkg = Some(PackageInfo::new(n.clone(), uid));
            return Ok(());
        }
    }

    // 简单匹配（GO:3399-3420）。
    let mut pkg = guess_package(&suid.service, &suid.uid, &pum.pkg_list)?;
    if let Some(p) = &pkg {
        let gn = group_name(&p.shared_user_id);
        if !gn.is_empty() {
            suid.pkg = Some(PackageInfo::new(gn.to_string(), p.uid));
            return Ok(());
        }
        let n = package_uid_group_name(&p.pkg_name);
        if !n.is_empty() {
            suid.pkg = Some(PackageInfo::new(n.to_string(), p.uid));
            return Ok(());
        }
    }

    // uidToPackage 含 `;` 的共享 UID 直接采用（GO:3422-3428）。
    if uid != 0 {
        if let Some(ps) = pum.uid_to_package.get(&uid) {
            if ps.contains(';') {
                suid.pkg = Some(PackageInfo::new(ps.clone(), uid));
                return Ok(());
            }
        }
    }

    // android/未命中回退链（GO:3438-3465）。
    let needs_fallback = match &pkg {
        None => true,
        Some(p) => p.pkg_name == "android",
    };
    if needs_fallback {
        if let Some(p) = pum.uid_to_package.get(&uid) {
            pkg = guess_package(p, &suid.uid, &pum.pkg_list)?;
            if pkg.is_none() {
                pkg = Some(PackageInfo::new(p.clone(), uid));
            }
        } else {
            let service = suid.service.trim_matches('"').to_string();
            if let Some(&u) = pum.package_to_uid.get(&service) {
                pkg = guess_package(&service, &u.to_string(), &pum.pkg_list)?;
                if pkg.is_none() {
                    pkg = Some(PackageInfo::new(service.clone(), u));
                }
            }
        }
    }
    suid.pkg = pkg;
    Ok(())
}

/// `packageName`（GO:3470-3480）：UID 对应的最佳包名。
pub fn package_name(pum: &PackageUIDMapping, uid: i32) -> String {
    if let Some(n) = known_uid(uid) {
        return n.to_string();
    }
    if let Some(n) = pum.shared_uid_name.get(&uid) {
        return n.clone();
    }
    pum.uid_to_package.get(&uid).cloned().unwrap_or_default()
}

/// `GuessPackage`（PKG:137-164）。
pub fn guess_package(
    identifier: &str,
    uid: &str,
    pkgs: &[PackageInfo],
) -> Result<Option<PackageInfo>, String> {
    let u = app_id_from_string(uid)?;
    if u == 0 {
        return Ok(guess_package_just_from_identifier(identifier, pkgs));
    }

    let mut matched: Vec<&PackageInfo> = Vec::new();
    let mut missing: Vec<&PackageInfo> = Vec::new();
    for pkg in pkgs {
        let a = app_id(pkg.uid);
        if a == 0 {
            missing.push(pkg);
        } else if a == u {
            matched.push(pkg);
        }
    }
    if matched.len() == 1 {
        return Ok(Some(matched[0].clone()));
    }
    let mut candidates: Vec<PackageInfo> = missing.iter().map(|p| (*p).clone()).collect();
    candidates.extend(matched.iter().map(|p| (*p).clone()));
    Ok(guess_package_just_from_identifier(identifier, &candidates))
}

/// `guessPackageJustFromIdentifier`（PKG:109-133）。
fn guess_package_just_from_identifier(
    identifier: &str,
    pkgs: &[PackageInfo],
) -> Option<PackageInfo> {
    let mut s = identifier.to_string();
    let mut key_found = "";
    for (key, val) in SYNC_ADAPTER_TO_PACKAGE_NAME {
        if identifier.contains(key) && key.len() > key_found.len() {
            s = (*val).to_string();
            key_found = key;
        }
    }

    let mut likeliest: Option<&PackageInfo> = None;
    for pkg in pkgs {
        if s.contains(&pkg.pkg_name) {
            match likeliest {
                None => likeliest = Some(pkg),
                Some(l) if l.pkg_name.len() < pkg.pkg_name.len() => likeliest = Some(pkg),
                _ => {}
            }
        }
    }
    likeliest.cloned()
}

/// `CheckinApkLineRE`（GO:103）：`(\d+,)?(?P<uid>\d+),l,apk,\d+,(?P<pkgName>[^,]+),.*`。
///
/// 返回 (uid 词素, pkgName)。按 Go regexp 最左匹配逐起点尝试；可选前缀组先试。
fn checkin_apk_line(line: &str) -> Option<(String, String)> {
    let c: Vec<char> = line.chars().collect();
    let n = c.len();
    for start in 0..n {
        for with_group in [true, false] {
            let mut i = start;
            if with_group {
                let d0 = i;
                while i < n && c[i].is_ascii_digit() {
                    i += 1;
                }
                if i == d0 || i >= n || c[i] != ',' {
                    continue;
                }
                i += 1;
            }
            let uid_start = i;
            while i < n && c[i].is_ascii_digit() {
                i += 1;
            }
            if i == uid_start {
                continue;
            }
            let uid: String = c[uid_start..i].iter().collect();
            if !matches_at(&c, i, ",l,apk,") {
                continue;
            }
            i += ",l,apk,".len();
            let count_start = i;
            while i < n && c[i].is_ascii_digit() {
                i += 1;
            }
            if i == count_start || i >= n || c[i] != ',' {
                continue;
            }
            i += 1;
            let name_start = i;
            while i < n && c[i] != ',' {
                i += 1;
            }
            if i == name_start || i >= n {
                continue;
            }
            let name: String = c[name_start..i].iter().collect();
            return Some((uid, name));
        }
    }
    None
}

fn matches_at(c: &[char], at: usize, pattern: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    at + p.len() <= c.len() && c[at..at + p.len()] == p[..]
}

/// `GroupName`（CGO:1189-1191）：`sharedUIDLabelMap`（CGO:137-148）。
pub fn group_name(shared_uid_label: &str) -> &'static str {
    match shared_uid_label {
        "android.media" => "MEDIA",
        "android.uid.bluetooth" => "BLUETOOTH",
        "android.uid.nfc" => "NFC",
        "android.uid.phone" => "RADIO",
        "android.uid.shared" => "CONTACTS_PROVIDER",
        "android.uid.shell" => "SHELL",
        "android.uid.system" => "ANDROID_SYSTEM",
        "android.uid.systemui" => "SYSTEM_UI",
        "com.google.android.calendar.uid.shared" => "GOOGLE_CALENDAR",
        "com.google.uid.shared" => "GOOGLE_SERVICES",
        _ => "",
    }
}

/// `PackageUIDGroupName`（CGO:401-403）：`packageNameToSharedUIDMap`（CGO:152-233）。
pub fn package_uid_group_name(pkg: &str) -> &'static str {
    match pkg {
        // com.google.uid.shared
        "com.google.android.apps.gtalkservice" => "GOOGLE_SERVICES",
        "com.google.android.backuptransport" => "GOOGLE_SERVICES",
        "com.google.android.gms" => "GOOGLE_SERVICES",
        "com.google.android.gms.car.userfeedback" => "GOOGLE_SERVICES",
        "com.google.android.googleapps" => "GOOGLE_SERVICES",
        "com.google.android.gsf" => "GOOGLE_SERVICES",
        "com.google.android.gsf.login" => "GOOGLE_SERVICES",
        "com.google.android.gsf.notouch" => "GOOGLE_SERVICES",
        "com.google.android.providers.gmail" => "GOOGLE_SERVICES",
        "com.google.android.sss.authbridge" => "GOOGLE_SERVICES",
        "com.google.gch.gateway" => "GOOGLE_SERVICES",
        // com.google.android.calendar.uid.shared
        "com.android.calendar" => "GOOGLE_CALENDAR",
        "com.google.android.calendar" => "GOOGLE_CALENDAR",
        "com.google.android.syncadapters.calendar" => "GOOGLE_CALENDAR",
        // android.uid.system
        "android" => "ANDROID_SYSTEM",
        "com.android.changesettings" => "ANDROID_SYSTEM",
        "com.android.inputdevices" => "ANDROID_SYSTEM",
        "com.android.keychain" => "ANDROID_SYSTEM",
        "com.android.location.fused" => "ANDROID_SYSTEM",
        "com.android.providers.settings" => "ANDROID_SYSTEM",
        "com.android.settings" => "ANDROID_SYSTEM",
        "com.google.android.canvas.settings" => "ANDROID_SYSTEM",
        "com.lge.SprintHiddenMenu" => "ANDROID_SYSTEM",
        "com.nvidia.tegraprofiler.security" => "ANDROID_SYSTEM",
        "com.qualcomm.atfwd" => "ANDROID_SYSTEM",
        "com.qualcomm.display" => "ANDROID_SYSTEM",
        // android.uid.phone（UID 1001）
        "com.android.phone" => "RADIO",
        "com.android.providers.telephony" => "RADIO",
        "com.android.sdm.plugins.connmo" => "RADIO",
        "com.android.sdm.plugins.dcmo" => "RADIO",
        "com.android.sdm.plugins.sprintdm" => "RADIO",
        "com.htc.android.qxdm2sd" => "RADIO",
        "com.android.mms.service" => "RADIO",
        "com.android.server.telecom" => "RADIO",
        "com.android.sprint.lifetimedata" => "RADIO",
        "com.android.stk" => "RADIO",
        "com.motorola.service.ims" => "RADIO",
        "com.qualcomm.qti.imstestrunner" => "RADIO",
        "com.qualcomm.qti.rcsbootstraputil" => "RADIO",
        "com.qualcomm.qti.rcsimsbootstraputil" => "RADIO",
        "com.qualcomm.qcrilmsgtunnel" => "RADIO",
        "com.qualcomm.shutdownlistner" => "RADIO",
        "org.codeaurora.ims" => "RADIO",
        "com.asus.atcmd" => "RADIO",
        "com.mediatek.imeiwriter" => "RADIO",
        // android.uid.nfc
        "com.android.nfc" => "NFC",
        "com.android.nfc3" => "NFC",
        "com.google.android.uiccwatchdog" => "NFC",
        // android.uid.shared
        "com.android.contacts" => "CONTACTS_PROVIDER",
        "com.android.providers.applications" => "CONTACTS_PROVIDER",
        "com.android.providers.contacts" => "CONTACTS_PROVIDER",
        "com.android.providers.userdictionary" => "CONTACTS_PROVIDER",
        // android.media
        "com.android.gallery" => "MEDIA",
        "com.android.providers.downloads" => "MEDIA",
        "com.android.providers.downloads.ui" => "MEDIA",
        "com.android.providers.drm" => "MEDIA",
        "com.android.providers.media" => "MEDIA",
        // android.uid.systemui
        "com.android.keyguard" => "SYSTEM_UI",
        "com.android.systemui" => "SYSTEM_UI",
        // android.uid.bluetooth
        "com.android.bluetooth" => "BLUETOOTH",
        // android.uid.shell
        "com.android.shell" => "SHELL",
        _ => "",
    }
}

/// `KnownUIDs`（CGO:237-326）。
pub fn known_uid(uid: i32) -> Option<&'static str> {
    Some(match uid {
        0 => "ROOT",
        1000 => "ANDROID_SYSTEM",
        1001 => "RADIO",
        1002 => "BLUETOOTH",
        1003 => "GRAPHICS",
        1004 => "INPUT",
        1005 => "AUDIO",
        1006 => "CAMERA",
        1007 => "LOG",
        1008 => "COMPASS",
        1009 => "MOUNT",
        1010 => "WIFI",
        1011 => "ADB",
        1012 => "INSTALL",
        1013 => "MEDIA",
        1014 => "DHCP",
        1015 => "SDCARD_RW",
        1016 => "VPN",
        1017 => "KEYSTORE",
        1018 => "USB",
        1019 => "DRM",
        1020 => "MDNSR",
        1021 => "GPS",
        1023 => "MEDIA_RW",
        1024 => "MTP",
        1026 => "DRMRPC",
        1027 => "NFC",
        1028 => "SDCARD_R",
        1029 => "CLAT",
        1030 => "LOOP_RADIO",
        1031 => "MEDIA_DRM",
        1032 => "PACKAGE_INFO",
        1033 => "SDCARD_PICS",
        1034 => "SDCARD_AV",
        1035 => "SDCARD_ALL",
        1036 => "LOGD",
        1037 => "SHARED_RELRO",
        1038 => "DBUS",
        1039 => "TLSDATE",
        1040 => "MEDIA_EX",
        1041 => "AUDIOSERVER",
        1042 => "METRICS_COLL",
        1043 => "METRICSD",
        1044 => "WEBSERV",
        1045 => "DEBUGGERD",
        1046 => "MEDIA_CODEC",
        1047 => "CAMERASERVER",
        1048 => "FIREWALL",
        1049 => "TRUNKS",
        1050 => "NVRAM",
        1051 => "DNS",
        1052 => "DNS_TETHER",
        1053 => "WEBVIEW_ZYGOTE",
        1054 => "VEHICLE_NETWORK",
        1055 => "MEDIA_AUDIO",
        1056 => "MEDIA_VIDEO",
        1057 => "MEDIA_IMAGE",
        1058 => "TOMBSTONED",
        1059 => "MEDIA_OBB",
        1060 => "ESE",
        1061 => "OTA_UPDATE",
        2000 => "SHELL",
        2001 => "CACHE",
        2002 => "DIAG",
        3001 => "NET_BT_ADMIN",
        3002 => "NET_BT",
        3003 => "INET",
        3004 => "NET_RAW",
        3005 => "NET_ADMIN",
        3006 => "NET_BW_STATS",
        3007 => "NET_BW_ACCT",
        3008 => "NET_BT_STACK",
        3009 => "READPROC",
        3010 => "WAKELOCK",
        9997 => "EVERYBODY",
        9998 => "MISC",
        9999 => "NOBODY",
        _ => return None,
    })
}

/// `syncAdapterToPackageName`（PKG:60-105）。
const SYNC_ADAPTER_TO_PACKAGE_NAME: &[(&str, &str)] = &[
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
