//! bh-source —— SourceSet、容器、section 索引、预算（设计 2.3/5.1；实施文档 §2）。
//!
//! 语义来源：`bugreportutils/bugreportutils.go`（SRC-005/006/007/017 登记差异见各模块）。
//! 依赖规则：只依赖 bh-domain / bh-provenance。

pub mod budget;
pub mod container;
pub mod error;
pub mod lines;
pub mod metadata;
pub mod notice;
pub mod scan;
pub mod section;

pub use budget::SourceBudget;
pub use container::{
    normalize_zip_entry_name_v1, open_path, open_text, open_zip, read_checkin_entry_bytes,
    read_history_entry_bytes, read_main_entry_bytes, read_zip_main_entry,
    read_zip_selected_entries, read_zip_selected_matching, sniff_kind, CheckinEntryBytes,
    ContainerKind, ContainerMetadata, EntryIndex, EntryRole, MainEntryBytes, OpenedSource,
    ZipMainEntry, ZipNamedEntry, ZipSelectedEntries, ZIP_ENTRY_NAME_NORMALIZATION_VERSION,
};
pub use error::{ErrorObject, NoticeKind, ScanNotice, SourceError};
pub use lines::{scan_lines, LineRef, ScanTotals};
pub use metadata::{BugReportFeatures, BugReportMeta, MetaCollector, ParsedWallTime};
pub use scan::{checkin_byte_range, scan_reader, TextScan};
pub use section::{match_section_header, SectionIndex, SectionRecord};

/// 展示名：文件名经 provenance 规范化（不含机器绝对路径）。
pub fn source_display_name(path: &std::path::Path) -> String {
    bh_provenance::normalize_display_path(&path.to_string_lossy())
}

#[cfg(test)]
mod integration {
    use super::*;
    use std::io::Cursor;
    use std::path::PathBuf;

    /// M0-4 验证：TXT 与 ZIP（相同内容）两种容器解析结果一致。
    #[test]
    fn txt_and_zip_fixtures_agree() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/bugreport/synthetic-minimal.txt");
        let content = std::fs::read(&fixture).expect("fixture exists");
        let budget = SourceBudget::default();

        let txt = open_text(&content[..], "synthetic-minimal.txt", &budget).unwrap();

        // 用相同内容构建 ZIP 再解析
        use std::io::Write;
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let opts: zip::write::SimpleFileOptions = Default::default();
            writer.start_file("synthetic-minimal.txt", opts).unwrap();
            writer.write_all(&content).unwrap();
            writer.finish().unwrap();
        }
        let zipped = open_zip(cursor, "synthetic-minimal.zip", &budget).unwrap();

        assert_eq!(txt.scan.meta, zipped.scan.meta);
        assert_eq!(txt.scan.sections, zipped.scan.sections);
        assert_eq!(txt.scan.checkin, zipped.scan.checkin);
        assert_eq!(txt.scan.sha256, zipped.scan.sha256);
        assert_eq!(
            checkin_byte_range(&txt.scan),
            checkin_byte_range(&zipped.scan)
        );
    }

    #[test]
    fn open_path_works_on_fixture() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/bugreport/synthetic-minimal.txt");
        let budget = SourceBudget::default();
        let opened = open_path(&fixture, &budget).unwrap();
        assert!(opened.scan.features.is_bug_report());
        assert_eq!(opened.container_kind, ContainerKind::Text);
    }
}
