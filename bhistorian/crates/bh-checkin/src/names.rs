//! frozen checkinparse 命名表移植（bh-checkin uid→展示名语义）。
//!
//! 来源：冻结树 `checkinparse/checkin_parse.go` 的 `KnownUIDs` 与
//! `packageNameToSharedUIDMap`（逐值照抄，不增删），供 `processAppInfo`
//! 名称派生（projection.rs `app_display_name`）使用。
//!
//! 用途边界：仅服务 records/v1 投影中 app 实体命名（entity/path 语义字段），
//! 不参与 record_id 派生算法本身。

/// KnownUIDs（android_filesystem_config.h 常量 uid→组名，checkin_parse.go）。
pub fn known_uid_name(uid: u32) -> Option<&'static str> {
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

/// packageNameToSharedUIDMap（包名→共享 uid 组名，checkin_parse.go）。
pub fn package_group_name(pkg: &str) -> Option<&'static str> {
    Some(match pkg {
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
        "com.android.calendar" => "GOOGLE_CALENDAR",
        "com.google.android.calendar" => "GOOGLE_CALENDAR",
        "com.google.android.syncadapters.calendar" => "GOOGLE_CALENDAR",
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
        "com.android.nfc" => "NFC",
        "com.android.nfc3" => "NFC",
        "com.google.android.uiccwatchdog" => "NFC",
        "com.android.contacts" => "CONTACTS_PROVIDER",
        "com.android.providers.applications" => "CONTACTS_PROVIDER",
        "com.android.providers.contacts" => "CONTACTS_PROVIDER",
        "com.android.providers.userdictionary" => "CONTACTS_PROVIDER",
        "com.android.gallery" => "MEDIA",
        "com.android.providers.downloads" => "MEDIA",
        "com.android.providers.downloads.ui" => "MEDIA",
        "com.android.providers.drm" => "MEDIA",
        "com.android.providers.media" => "MEDIA",
        "com.android.keyguard" => "SYSTEM_UI",
        "com.android.systemui" => "SYSTEM_UI",
        "com.android.bluetooth" => "BLUETOOTH",
        "com.android.shell" => "SHELL",
        _ => return None,
    })
}

/// sharedUIDLabelMap（共享 uid label→预定义组名，checkin_parse.go:136-148；
/// `GroupName` 同口径，未知/空 label 为 None）。
pub fn shared_label_group_name(label: &str) -> Option<&'static str> {
    Some(match label {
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
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spot_checks_match_frozen_tables() {
        assert_eq!(known_uid_name(1000), Some("ANDROID_SYSTEM"));
        assert_eq!(known_uid_name(2000), Some("SHELL"));
        assert_eq!(known_uid_name(123456), None);
        assert_eq!(
            package_group_name("com.android.systemui"),
            Some("SYSTEM_UI")
        );
        assert_eq!(package_group_name("android"), Some("ANDROID_SYSTEM"));
        assert_eq!(package_group_name("com.example.app"), None);
    }

    /// sharedUIDLabelMap 10 项逐行对表（checkin_parse.go:136-148）。
    #[test]
    fn shared_label_table_matches_frozen_ten_entries() {
        let expected = [
            ("android.media", "MEDIA"),
            ("android.uid.bluetooth", "BLUETOOTH"),
            ("android.uid.nfc", "NFC"),
            ("android.uid.phone", "RADIO"),
            ("android.uid.shared", "CONTACTS_PROVIDER"),
            ("android.uid.shell", "SHELL"),
            ("android.uid.system", "ANDROID_SYSTEM"),
            ("android.uid.systemui", "SYSTEM_UI"),
            ("com.google.android.calendar.uid.shared", "GOOGLE_CALENDAR"),
            ("com.google.uid.shared", "GOOGLE_SERVICES"),
        ];
        assert_eq!(expected.len(), 10);
        for (label, group) in expected {
            assert_eq!(shared_label_group_name(label), Some(group), "{label}");
        }
        assert_eq!(shared_label_group_name("com.random.uid.shared"), None);
        assert_eq!(shared_label_group_name(""), None);
    }
}
