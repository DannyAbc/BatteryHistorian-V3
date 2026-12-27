//! 实体（设计 4.5）。
//!
//! - 包实体使用包名和 Android user ID；
//! - UID 实体绑定 user、安装身份和有效时间段，避免 UID 复用；
//! - shared UID、进程名和包名不是同一实体层级；
//! - 映射冲突保留所有候选及有效范围，不由文件顺序决定结果。
//!
//! M1-3 包/UID 映射模型：`UidCandidate`/`MappingConflict`/`EntityMapping`
//! 以确定性排序保存候选与冲突（同包不同 appID 保留全部候选；同 appID 多
//! user 不判复用；同 appID 不同非空 shared label 保留全部 label 且不择一）。
//! install/update 时间仅保真，不据此推有效区间。

use std::collections::{BTreeMap, BTreeSet};

/// Android user ID（多 user）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UserId(pub u32);

/// 包名（非空）。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PackageName(String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntityError {
    EmptyPackageName,
}

impl core::fmt::Display for EntityError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            EntityError::EmptyPackageName => write!(f, "package name must not be empty"),
        }
    }
}

impl std::error::Error for EntityError {}

impl PackageName {
    pub fn new(name: impl Into<String>) -> Result<Self, EntityError> {
        let name = name.into();
        if name.is_empty() {
            return Err(EntityError::EmptyPackageName);
        }
        Ok(Self(name))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// 实体层级（不同层级不是同一实体）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EntityKind {
    /// 包实体：包名 + user。
    Package,
    /// UID 实体：uid + user（绑定安装身份和有效时间段，见 EntityRecord）。
    Uid,
    /// shared UID 组（如 android.uid.system），与单包不同层级。
    SharedUid,
    /// 进程名。
    Process,
}

/// 实体引用。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EntityRef {
    Package { package: PackageName, user: UserId },
    Uid { uid: u32, user: UserId },
    SharedUid { label: String },
    Process { name: String, user: UserId },
}

/// 规范排序用实体键：`kind|component|user`。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntityKey(pub String);

impl EntityRef {
    pub fn kind(&self) -> EntityKind {
        match self {
            EntityRef::Package { .. } => EntityKind::Package,
            EntityRef::Uid { .. } => EntityKind::Uid,
            EntityRef::SharedUid { .. } => EntityKind::SharedUid,
            EntityRef::Process { .. } => EntityKind::Process,
        }
    }

    /// 生成确定性排序键（全序的一部分，设计 4.6）。
    pub fn sort_key(&self) -> EntityKey {
        let s = match self {
            EntityRef::Package { package, user } => {
                format!("package|{}|{}", package.as_str(), user.0)
            }
            EntityRef::Uid { uid, user } => format!("uid|{uid}|{}", user.0),
            EntityRef::SharedUid { label } => format!("shared_uid|{label}|"),
            EntityRef::Process { name, user } => format!("process|{name}|{}", user.0),
        };
        EntityKey(s)
    }
}

/// `perUserRange`（冻结 packageutils.go：uid 剥离 user 位）。
pub const PER_USER_RANGE: u32 = 100_000;
/// `FirstApplication_UID`（冻结 packageutils.go）。
const FIRST_APPLICATION_UID: u32 = 10_000;
/// shared application GID 下/上界（冻结 packageutils.go）。
const FIRST_SHARED_APPLICATION_GID: u32 = 50_000;
const LAST_SHARED_APPLICATION_GID: u32 = 59_999;

/// `AppID`（冻结 packageutils.AppID，raw UID u32 口径）：
/// 剥离 user 位，shared GID 50000..=59999 归一回 10000..=19999。
pub fn app_id(uid: u32) -> u32 {
    let u = uid % PER_USER_RANGE;
    if (FIRST_SHARED_APPLICATION_GID..=LAST_SHARED_APPLICATION_GID).contains(&u) {
        return u + FIRST_APPLICATION_UID - FIRST_SHARED_APPLICATION_GID;
    }
    u
}

/// user_id（raw UID u32 口径）：`uid / 100000`。
pub fn user_id(uid: u32) -> u32 {
    uid / PER_USER_RANGE
}

/// 包/UID 候选来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UidSource {
    /// package dump（uid 已是 appID，user 未知）。
    PackageDump,
    /// checkin `uid` 行（raw uid 另存 user/appID）。
    CheckinUid,
}

/// 包/UID 映射候选：绑定 user/安装身份，时间仅保真（设计 4.5）。
///
/// `user_id=None` 表示来源不可知（package dump），**不得**写成 user 0。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct UidCandidate {
    /// 包名（非空）。
    pub package: String,
    /// 原始 uid（package dump 不可得时为 None）。
    pub raw_uid: Option<u32>,
    /// AppID（shared GID 已归一）。
    pub app_id: u32,
    /// Android user ID（缺失即 None，不虚构 user 0）。
    pub user_id: Option<UserId>,
    /// shared UID label（package dump sharedUser；空串不计）。
    pub shared_label: Option<String>,
    /// firstInstallTime（Unix 毫秒，仅保真）。
    pub first_install_time: Option<i64>,
    /// lastUpdateTime（Unix 毫秒，仅保真）。
    pub last_update_time: Option<i64>,
    /// 候选来源。
    pub source: UidSource,
}

/// 映射冲突（保留全部候选/标签，不由文件顺序择一）。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum MappingConflict {
    /// 同包不同 appID：保留全部候选（含各来源/各 user）。
    PackageUidMismatch {
        package: String,
        candidates: Vec<UidCandidate>,
    },
    /// 同 appID 不同非空 shared label：保留排序后全部 label，
    /// 且不得向投影提供任一 label。
    SharedUidLabelMismatch { app_id: u32, labels: Vec<String> },
}

/// 确定性包/UID 映射输出（engine 编排消费，投影只读）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntityMapping {
    /// 全部候选（排序稳定；多 user 同 appID 共存）。
    pub candidates: Vec<UidCandidate>,
    /// 映射冲突（排序稳定）。
    pub conflicts: Vec<MappingConflict>,
    /// 唯一 shared label 映射（appID → label；冲突 appID 不入列）。
    pub shared_labels: BTreeMap<u32, String>,
    /// 共址候选（appID → 包名）：同 appID 多包且无 shared label，
    /// 只记共址，不自动判为 shared 或时间复用。
    pub co_located: BTreeMap<u32, Vec<String>>,
}

impl EntityMapping {
    /// 从候选构建映射：排序稳定，冲突保留全部候选/标签。
    pub fn build(mut candidates: Vec<UidCandidate>) -> Self {
        candidates.sort();
        let mut conflicts: Vec<MappingConflict> = Vec::new();

        // 同包不同 appID → PackageUidMismatch（全部候选保留，同包同 appID
        // 的多 user 候选不是冲突）
        let mut by_pkg: BTreeMap<&str, Vec<&UidCandidate>> = BTreeMap::new();
        for c in &candidates {
            by_pkg.entry(c.package.as_str()).or_default().push(c);
        }
        for (pkg, cands) in &by_pkg {
            let app_ids: BTreeSet<u32> = cands.iter().map(|c| c.app_id).collect();
            if app_ids.len() > 1 {
                conflicts.push(MappingConflict::PackageUidMismatch {
                    package: (*pkg).to_string(),
                    candidates: cands.iter().map(|c| (*c).clone()).collect(),
                });
            }
        }

        // 同 appID 多个相同非空 label → 唯一映射；不同 label →
        // SharedUidLabelMismatch（排序全保留，不向投影提供任一）
        let mut labels_by_app: BTreeMap<u32, BTreeSet<String>> = BTreeMap::new();
        for c in &candidates {
            if let Some(l) = &c.shared_label {
                if !l.is_empty() {
                    labels_by_app.entry(c.app_id).or_default().insert(l.clone());
                }
            }
        }
        let mut shared_labels: BTreeMap<u32, String> = BTreeMap::new();
        for (app_id, labels) in &labels_by_app {
            match labels.len() {
                1 => {
                    if let Some(l) = labels.iter().next() {
                        shared_labels.insert(*app_id, l.clone());
                    }
                }
                _ => conflicts.push(MappingConflict::SharedUidLabelMismatch {
                    app_id: *app_id,
                    labels: labels.iter().cloned().collect(),
                }),
            }
        }

        // 同 appID 多包且无任何 shared label → 只记共址候选（有 label
        // 但冲突的 appID 由 SharedUidLabelMismatch 覆盖，不记共址）
        let mut pkgs_by_app: BTreeMap<u32, BTreeSet<String>> = BTreeMap::new();
        for c in &candidates {
            pkgs_by_app
                .entry(c.app_id)
                .or_default()
                .insert(c.package.clone());
        }
        let mut co_located: BTreeMap<u32, Vec<String>> = BTreeMap::new();
        for (app_id, pkgs) in &pkgs_by_app {
            if pkgs.len() > 1 && !labels_by_app.contains_key(app_id) {
                co_located.insert(*app_id, pkgs.iter().cloned().collect());
            }
        }

        conflicts.sort();
        EntityMapping {
            candidates,
            conflicts,
            shared_labels,
            co_located,
        }
    }

    /// 存在任一映射冲突（调用方据此降级 parse=Partial）。
    pub fn has_conflicts(&self) -> bool {
        !self.conflicts.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_name_rejects_empty() {
        assert!(PackageName::new("").is_err());
        assert!(PackageName::new("com.example").is_ok());
    }

    #[test]
    fn sort_key_distinguishes_kinds_and_users() {
        let p = EntityRef::Package {
            package: PackageName::new("com.example").unwrap(),
            user: UserId(0),
        };
        let u = EntityRef::Uid {
            uid: 10001,
            user: UserId(0),
        };
        let p2 = EntityRef::Package {
            package: PackageName::new("com.example").unwrap(),
            user: UserId(10),
        };
        assert_ne!(p.sort_key(), u.sort_key());
        assert_ne!(p.sort_key(), p2.sort_key());
        assert_eq!(p.sort_key(), p.sort_key());
    }

    /// EntityRef::SharedUid 键保持 `shared_uid|<label>|`（record_id_v1 输入不变）。
    #[test]
    fn shared_uid_sort_key_unchanged() {
        let s = EntityRef::SharedUid {
            label: "android.uid.system".to_string(),
        };
        assert_eq!(s.sort_key().0, "shared_uid|android.uid.system|");
    }

    /// appID/user 拆分：1010025→(10025,10)、50025→(10025,0)、59999→(19999,0)。
    #[test]
    fn app_id_and_user_id_split_raw_uid() {
        assert_eq!((app_id(1010025), user_id(1010025)), (10025, 10));
        assert_eq!((app_id(50025), user_id(50025)), (10025, 0));
        assert_eq!((app_id(59999), user_id(59999)), (19999, 0));
        assert_eq!((app_id(10025), user_id(10025)), (10025, 0));
        assert_eq!((app_id(0), user_id(0)), (0, 0));
    }

    fn dump_candidate(pkg: &str, app_id_value: u32, label: Option<&str>) -> UidCandidate {
        UidCandidate {
            package: pkg.to_string(),
            raw_uid: None,
            app_id: app_id_value,
            user_id: None,
            shared_label: label.map(|s| s.to_string()),
            first_install_time: None,
            last_update_time: None,
            source: UidSource::PackageDump,
        }
    }

    fn raw_candidate(pkg: &str, raw_uid: u32) -> UidCandidate {
        UidCandidate {
            package: pkg.to_string(),
            raw_uid: Some(raw_uid),
            app_id: app_id(raw_uid),
            user_id: Some(UserId(user_id(raw_uid))),
            shared_label: None,
            first_install_time: None,
            last_update_time: None,
            source: UidSource::CheckinUid,
        }
    }

    /// 缺失 user 保持 None，不得写成 user 0。
    #[test]
    fn missing_user_is_not_user_zero() {
        let c = dump_candidate("com.a", 10025, None);
        assert_eq!(c.user_id, None);
        let m = EntityMapping::build(vec![c]);
        assert_eq!(m.candidates[0].user_id, None);
    }

    /// 同包不同 appID → PackageUidMismatch，保留全部候选（不按文件顺序择一）。
    #[test]
    fn package_uid_mismatch_keeps_all_candidates() {
        let a = raw_candidate("com.dup", 10030);
        let b = raw_candidate("com.dup", 10031);
        let m = EntityMapping::build(vec![b.clone(), a.clone()]);
        assert!(m.has_conflicts());
        assert_eq!(
            m.conflicts,
            vec![MappingConflict::PackageUidMismatch {
                package: "com.dup".to_string(),
                candidates: vec![a, b],
            }]
        );
    }

    /// 同包同 appID 多 user：非冲突，候选全部保留且 user 不丢。
    #[test]
    fn multi_user_same_app_id_is_not_conflict() {
        let m = EntityMapping::build(vec![
            raw_candidate("com.multi", 10025),
            raw_candidate("com.multi", 1010025),
            dump_candidate("com.multi", 10025, None),
        ]);
        assert!(!m.has_conflicts());
        assert_eq!(m.candidates.len(), 3);
        let users: Vec<Option<UserId>> = m.candidates.iter().map(|c| c.user_id).collect();
        assert_eq!(
            users,
            vec![None, Some(UserId(0)), Some(UserId(10))],
            "package dump user 未知 + 两个 user 候选均保留"
        );
    }

    /// 同 appID 相同非空 label → 唯一映射；不同 label → 冲突全保留且不提供任一。
    #[test]
    fn shared_label_unique_or_mismatch() {
        let m = EntityMapping::build(vec![
            dump_candidate("com.a", 10040, Some("label.a")),
            dump_candidate("com.b", 10040, Some("label.a")),
            dump_candidate("com.c", 10041, Some("label.x")),
            dump_candidate("com.d", 10041, Some("label.y")),
        ]);
        assert_eq!(
            m.shared_labels.get(&10040).map(String::as_str),
            Some("label.a")
        );
        assert!(!m.shared_labels.contains_key(&10041));
        assert_eq!(
            m.conflicts,
            vec![MappingConflict::SharedUidLabelMismatch {
                app_id: 10041,
                labels: vec!["label.x".to_string(), "label.y".to_string()],
            }]
        );
    }

    /// 同 appID 多包无 shared label 只记共址候选；有唯一 label 不记共址。
    #[test]
    fn colocation_requires_absence_of_shared_label() {
        let m = EntityMapping::build(vec![
            dump_candidate("com.a", 10042, None),
            dump_candidate("com.b", 10042, None),
            dump_candidate("com.c", 10043, Some("label.z")),
            dump_candidate("com.d", 10043, Some("label.z")),
        ]);
        assert_eq!(
            m.co_located.get(&10042),
            Some(&vec!["com.a".to_string(), "com.b".to_string()])
        );
        assert!(!m.co_located.contains_key(&10043));
    }

    /// 候选输入顺序不影响输出（排序稳定，不复刻 wire/map 序）。
    #[test]
    fn mapping_build_is_order_stable() {
        let one = raw_candidate("com.b", 10031);
        let two = raw_candidate("com.a", 10030);
        let three = dump_candidate("com.a", 10032, Some("label.q"));
        let a = EntityMapping::build(vec![one.clone(), two.clone(), three.clone()]);
        let b = EntityMapping::build(vec![three, one, two]);
        assert_eq!(a, b);
    }
}
