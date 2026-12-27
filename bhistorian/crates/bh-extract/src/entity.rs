//! M1-3 实体映射编排：`bh_history::extract_apps_from_bug_report`
//! 的 PackageInfo 与 raw `checkin.uid` 声明 → 确定性映射/候选/冲突
//! （`bh_domain::entity::EntityMapping`）。
//!
//! 口径（证据锚点：checkin_parse.go:608-618/1284-1413、
//! package_extractor.go:151-225、packageutils.go:166-207、
//! parseutils.go:3291-3370）：
//! - 包 dump uid 已是 appID、user 未知（user_id=None，不得写成 user 0）；
//! - raw uid 另存 user_id=uid/100000、app_id=AppID(uid)（shared GID 归一）；
//! - 同包不同 appID → `PackageUidMismatch`（全部候选保留，不按文件顺序择一）；
//! - 同包同 appID 多 user → 非冲突，候选全保留、user 不丢；
//! - 同 appID 相同非空 shared label → 唯一映射；不同 label →
//!   `SharedUidLabelMismatch`（排序全保留，不得向投影提供任一 label）；
//! - 同 appID 多包且无 label → 只记共址候选，不自动判为 shared 或时间复用；
//! - install/update 时间仅保真，不据此推有效区间（跨报告/跨时间 UID
//!   复用判定未关闭，不在本批实现）。

use bh_domain::entity::{app_id, user_id, EntityMapping, UidCandidate, UidSource, UserId};
use bh_record::{RecordValue, StandardRecord};

/// raw `checkin.uid` 行声明（wire uid + 包名）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawUidDecl {
    pub raw_uid: u32,
    pub package: String,
}

impl RawUidDecl {
    /// 从解析记录收集 `checkin.uid` 行（保持行序；完全同值重复行
    /// 已由 raw 值身份去重）。
    pub fn from_checkin_records(records: &[StandardRecord]) -> Vec<RawUidDecl> {
        let mut out = Vec::new();
        for rec in records {
            if rec.order_key.metric_name != "checkin.uid" {
                continue;
            }
            let (Some(RecordValue::Int(uid)), Some(RecordValue::Str(pkg))) =
                (rec.values.get("uid"), rec.values.get("package"))
            else {
                continue;
            };
            out.push(RawUidDecl {
                raw_uid: *uid as u32,
                package: pkg.clone(),
            });
        }
        out
    }
}

/// 构建确定性包/UID 映射（候选/冲突排序稳定，输入顺序不影响输出）。
pub fn build_entity_mapping(
    packages: &[bh_history::PackageInfo],
    raw_uids: &[RawUidDecl],
) -> EntityMapping {
    let mut candidates = Vec::new();
    for p in packages {
        candidates.push(UidCandidate {
            package: p.pkg_name.clone(),
            raw_uid: None,
            app_id: p.uid as u32,
            user_id: None,
            shared_label: if p.shared_user_id.is_empty() {
                None
            } else {
                Some(p.shared_user_id.clone())
            },
            first_install_time: p.first_install_time,
            last_update_time: p.last_update_time,
            source: UidSource::PackageDump,
        });
    }
    for r in raw_uids {
        candidates.push(UidCandidate {
            package: r.package.clone(),
            raw_uid: Some(r.raw_uid),
            app_id: app_id(r.raw_uid),
            user_id: Some(UserId(user_id(r.raw_uid))),
            shared_label: None,
            first_install_time: None,
            last_update_time: None,
            source: UidSource::CheckinUid,
        });
    }
    EntityMapping::build(candidates)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    use bh_checkin::parse::{parse_checkin_text, CheckinParseContext};
    use bh_domain::ids::Id32;
    use bh_domain::ParseQuality;
    use bh_source::SourceBudget;

    use crate::extract_records;

    /// 异常 fixture（M1-3）：同包不同 appID、同 appID 不同 shared label、
    /// 多 user 同 appID 三场景；只跑 Rust 聚焦测试，不送 Go golden。
    const CONFLICT_FIXTURE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/bugreport/synthetic-entity-uid-conflict.txt"
    );

    fn parse_inline(text: &str) -> Vec<RawUidDecl> {
        let source = Id32([7; 32]);
        let out = parse_checkin_text(
            text,
            &CheckinParseContext {
                source_id: &source,
                entry_name: "inline.txt",
            },
        );
        RawUidDecl::from_checkin_records(&out.records)
    }

    /// 单元向量：dump（user 未知）+ raw 多 user → 唯一 label 映射、无冲突。
    #[test]
    fn build_entity_mapping_unifies_unique_label_and_multi_user() {
        let packages =
            vec![bh_history::PackageInfo::new("com.a", 10025).with_shared_user_id("com.x.shared")];
        let raw = parse_inline(
            "9,0,i,uid,10025,com.a\n\
             9,0,i,uid,1010025,com.a\n",
        );
        let m = build_entity_mapping(&packages, &raw);
        assert!(!m.has_conflicts());
        assert_eq!(
            m.shared_labels.get(&10025).map(String::as_str),
            Some("com.x.shared")
        );
        assert_eq!(m.candidates.len(), 3);
        let users: Vec<Option<UserId>> = m.candidates.iter().map(|c| c.user_id).collect();
        assert_eq!(users, vec![None, Some(UserId(0)), Some(UserId(10))]);
    }

    /// 异常 fixture：同包不同 appID 保留 2 候选（两来源）；不同 shared label
    /// 全保留且不向投影择一；1010025 与 10025 同 appID、user 不丢且非复用
    /// 冲突；冲突使 parse=Partial。
    #[test]
    fn conflict_fixture_retains_candidates_labels_and_partial() {
        let out = extract_records(Path::new(CONFLICT_FIXTURE), &SourceBudget::default()).unwrap();
        assert_eq!(
            out.parse,
            ParseQuality::Partial,
            "映射冲突必须使 parse=Partial"
        );
        assert!(
            out.package_errors.is_empty(),
            "冲突 fixture 的 dump 本身干净"
        );
        let m = &out.entity_mapping;

        // 同包不同 appID：PackageUidMismatch 保留 2 候选（dump 10030 + raw 10031）
        let mismatches: Vec<_> = m
            .conflicts
            .iter()
            .filter_map(|c| match c {
                bh_domain::entity::MappingConflict::PackageUidMismatch {
                    package,
                    candidates,
                } => Some((package.as_str(), candidates)),
                _ => None,
            })
            .collect();
        assert_eq!(mismatches.len(), 1);
        assert_eq!(mismatches[0].0, "com.dup.app");
        let cands = mismatches[0].1;
        assert_eq!(cands.len(), 2, "同包不同 appID 保留 2 候选");
        assert_eq!(
            cands
                .iter()
                .map(|c| (c.source, c.app_id))
                .collect::<Vec<_>>(),
            vec![
                (UidSource::PackageDump, 10030),
                (UidSource::CheckinUid, 10031)
            ],
            "全部候选保留（含各来源），不由文件顺序择一"
        );

        // 不同 shared label：排序全保留，且不得向投影提供任一 label
        let label_conflicts: Vec<_> = m
            .conflicts
            .iter()
            .filter_map(|c| match c {
                bh_domain::entity::MappingConflict::SharedUidLabelMismatch { app_id, labels } => {
                    Some((*app_id, labels))
                }
                _ => None,
            })
            .collect();
        assert_eq!(label_conflicts.len(), 1);
        let (label_app, labels) = &label_conflicts[0];
        assert_eq!(*label_app, 10040);
        assert_eq!(
            labels.to_vec(),
            vec!["label.one".to_string(), "label.two".to_string()],
            "保留排序后的全部 label"
        );
        assert!(
            !m.shared_labels.contains_key(&10040),
            "冲突 appID 不得向投影提供任一 label"
        );

        // 1010025 与 10025 同 appID：user 不丢、非复用冲突
        let multi: Vec<_> = m
            .candidates
            .iter()
            .filter(|c| c.package == "com.multi.user.app")
            .collect();
        assert_eq!(multi.len(), 3);
        assert!(multi.iter().all(|c| c.app_id == 10025), "同 appID 合流");
        let users: Vec<Option<UserId>> = multi.iter().map(|c| c.user_id).collect();
        assert_eq!(
            users,
            vec![None, Some(UserId(0)), Some(UserId(10))],
            "user 不丢"
        );
        assert!(
            !m.has_conflicts()
                || m.conflicts
                    .iter()
                    .all(|c| !matches!(c, bh_domain::entity::MappingConflict::PackageUidMismatch { package, .. } if package == "com.multi.user.app")),
            "多 user 同 appID 不得判为复用/映射冲突"
        );

        // 投影不择一：label 冲突 app 退回无 suid 命名（child 升序拼接）；
        // 多 user 合流为同一 App 投影（counts 相加）
        let ua: Vec<_> = out
            .envelope
            .records
            .iter()
            .filter(|r| r.order_key.metric_name == "app.user_activity.other")
            .collect();
        let entity_of = |uid: i64| -> String {
            format!(
                "package|{}|{uid}",
                if uid == 10040 {
                    "com.label.one|com.label.two"
                } else {
                    "com.multi.user.app"
                }
            )
        };
        let label_rec = ua
            .iter()
            .find(|r| r.order_key.entity_key.0 == entity_of(10040))
            .expect("label 冲突 app 仍产出投影记录");
        assert_eq!(
            label_rec.values.get("count"),
            Some(&RecordValue::Int(1)),
            "10040 other=1"
        );
        let multi_rec = ua
            .iter()
            .find(|r| r.order_key.entity_key.0 == entity_of(10025))
            .expect("多 user 合流为单一 App 投影");
        assert_eq!(
            multi_rec.values.get("count"),
            Some(&RecordValue::Int(4)),
            "10025+1010025 other 计数合流（1+3）"
        );
    }

    /// package 提取 error 进入 ExtractOutcome 且使 parse=Partial。
    #[test]
    fn package_extraction_error_is_observable_and_partial() {
        let text = "== dumpstate: 2015-05-28 19:50:27\n\
Build fingerprint: 'google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys'\n\
------ CHECKIN BATTERYSTATS (dumpsys batterystats --checkin) ------\n\
9,0,i,vers,21,21,21\n\
9,0,i,uid,10025,com.a\n\
------ SECTION DUMPSYS (package) ------\n\
DUMP OF SERVICE package:\n\
Packages:\n\
  Package [com.a] (dddd001):\n\
    userId=10025\n\
    sharedUser=SharedUserSetting{dddd101 wrong.uid/10026}\n\
Hidden system packages:\n\
------ SECTION DUMPSYS (batterystats) ------\n\
x\n";
        let dir = std::env::temp_dir().join(format!(
            "bh-extract-entity-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("report.txt");
        std::fs::write(&input, text).unwrap();

        let out = extract_records(&input, &SourceBudget::default()).unwrap();
        assert!(
            out.package_errors
                .iter()
                .any(|e| e.contains("sharedUser uid is different from package uid")),
            "package 提取 error 必须可观察：{:?}",
            out.package_errors
        );
        assert_eq!(
            out.parse,
            ParseQuality::Partial,
            "package 提取 error 必须使 parse=Partial"
        );
        // uid 不一致则不置 label（package_extractor 锚点）
        assert!(
            out.entity_mapping.shared_labels.is_empty(),
            "sharedUser uid 不一致不得置 label"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 无冲突无提取 error：parse 保持 Complete，映射确定性可观察。
    #[test]
    fn clean_mapping_keeps_parse_complete() {
        let text = "== dumpstate: 2015-05-28 19:50:27\n\
Build fingerprint: 'google/hammerhead/hammerhead:6.0/MRA58N/2256973:user/release-keys'\n\
------ CHECKIN BATTERYSTATS (dumpsys batterystats --checkin) ------\n\
9,0,i,vers,21,21,21\n\
9,0,i,uid,10025,com.a\n\
------ SECTION DUMPSYS (package) ------\n\
DUMP OF SERVICE package:\n\
Packages:\n\
  Package [com.a] (eeee001):\n\
    userId=10025\n\
Hidden system packages:\n\
------ SECTION DUMPSYS (batterystats) ------\n\
x\n";
        let dir = std::env::temp_dir().join(format!(
            "bh-extract-entity-clean-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("report.txt");
        std::fs::write(&input, text).unwrap();

        let out = extract_records(&input, &SourceBudget::default()).unwrap();
        assert_eq!(out.parse, ParseQuality::Complete);
        assert!(out.package_errors.is_empty());
        assert!(!out.entity_mapping.has_conflicts());
        assert_eq!(out.entity_mapping.candidates.len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
