// Copyright 2026 CXL
// SPDX-License-Identifier: Apache-2.0
import AppKit
import Foundation

enum L10n {
    static let isChinese = (Locale.preferredLanguages.first ?? "en").lowercased().hasPrefix("zh")

    private static let zh: [String: String] = [
        "appName": "BH-V3",
        "appSubtitle": "Android Bugreport 耗电与后台分析",
        "newAnalysis": "新建分析",
        "recentReports": "最近分析",
        "emptyHistory": "暂无分析记录",
        "serverStarting": "正在启动本地服务…",
        "serverReady": "本地服务已就绪",
        "serverStopped": "本地服务已断开",
        "openMenu": "打开 Bugreport…",
        "exportMenu": "导出报告…",
        "revealMenu": "在 Finder 中显示",
        "browserMenu": "在浏览器中打开",
        "newWindowMenu": "新建窗口",
        "reloadMenu": "重新载入",
        "toggleSidebarMenu": "显示/隐藏侧栏",
        "minimizeMenu": "最小化",
        "zoomMenu": "缩放",
        "fileMenu": "文件",
        "viewMenu": "显示",
        "windowMenu": "窗口",
        "aboutMenu": "关于 BH-V3",
        "hideMenu": "隐藏 BH-V3",
        "quitMenu": "退出 BH-V3",
        "dropTitle": "拖入 bugreport 文件",
        "dropSubtitle": "支持 .zip 或 .txt，仅在本机处理",
        "pickFile": "选择文件…",
        "selectedPlaceholder": "尚未选择文件",
        "remove": "移除",
        "change": "更换",
        "vendorToggle": "附带厂商电源数据",
        "vendorHint": "自动识别支持的私有日志，识别失败不影响主报告",
        "traceToggle": "附加 Kernel Trace",
        "upcomingBadge": "后续支持",
        "vendorUpcomingHint": "后续将支持：勾选后可选择厂商数据文件附加；当前暂不开放",
        "traceUpcomingHint": "后续将支持：选择 Trace 文件和设备代号后附加；当前暂不开放",
        "checkingDuplicate": "检查已有报告…",
        "duplicateTitle": "该日志已有分析报告",
        "duplicateBody": "发现内容相同的已完成报告。可以直接打开已有报告，或重新生成一份。\n删除已有报告后，再次分析将不再提示。",
        "duplicateOpenExisting": "打开已有报告",
        "duplicateReanalyze": "仍然重新分析",
        "traceFileLabel": "Trace 文件",
        "traceFilePick": "选择文件…",
        "traceDeviceLabel": "设备代号",
        "traceDevicePlaceholder": "请选择设备代号",
        "traceHint": "文件与设备代号需成对提供，仅支持指定旧设备",
        "startAnalysis": "开始分析",
        "privacyNote": "本机离线分析 · 支持 Android 12–16（兼容部分早期日志）",
        "errorSelectZipTxt": "请选择 .zip 或 .txt 格式的 bugreport 文件",
        "errorFileUnreadable": "无法读取该文件，请检查文件权限",
        "errorFileTooLarge": "文件超过 8192 MB 大小上限",
        "errorTraceInvalid": "不是受支持的 Kernel Trace 文件（首行应为 # tracer: nop）",
        "errorTracePair": "请同时选择 Kernel Trace 文件和设备代号",
        "uploadingMain": "正在上传日志文件…",
        "uploadingTrace": "正在上传 Kernel Trace…",
        "creatingJob": "正在创建分析任务…",
        "stagePrepare": "准备数据",
        "stageParse": "解析日志",
        "stageExport": "生成报告",
        "stageDetailQueued": "任务已创建，即将开始",
        "stageDetailVendor": "正在识别并转换厂商扩展电源数据",
        "stageDetailAnalyze": "正在解析电池状态与后台行为日志",
        "stageDetailExport": "正在生成离线可视化报告",
        "statusRunning": "正在分析",
        "statusDone": "已完成",
        "statusFailed": "分析失败",
        "preparingTask": "正在准备分析",
        "elapsedPrefix": "已用",
        "backgroundHint": "可切换到侧栏查看其他报告，当前任务会在后台继续",
        "stopOnQuitHint": "退出应用将停止当前未完成的任务",
        "viewDetails": "查看详情",
        "loadingReport": "正在加载报告…",
        "retryAnalysis": "重新分析",
        "backToHome": "返回新建分析",
        "tryAgain": "重试",
        "cancel": "取消",
        "deleteTitle": "删除这份报告副本？",
        "deleteBody": "只删除本机生成的报告和缓存，不会删除原始 bugreport 文件。",
        "deleteConfirm": "删除",
        "deleteRunningError": "正在运行或排队的任务不能删除",
        "deleteFailed": "删除失败",
        "exportSuccess": "报告已导出",
        "exportFailed": "导出失败",
        "openReport": "打开报告",
        "openInNewWindow": "在新窗口打开",
        "deleteItem": "删除…",
        "contextOpenReport": "打开",
        "serviceRestart": "重新启动服务",
        "serviceRestartedMessage": "本地服务连接已中断。你可以重新启动服务，已生成的报告文件不会丢失。",
        "ok": "好",
        "busyServer409": "已有任务正在分析，请等它完成后再提交",
        "exportDefaultPrefix": "BH-V3-报告",
        "recordsUnit": "条记录",
        "kernelUnsupportedDevice": "该设备代号不在支持列表内"
    ]

    private static let en: [String: String] = [
        "appName": "BH-V3",
        "appSubtitle": "Android Bugreport Power & Background Analyzer",
        "newAnalysis": "New Analysis",
        "recentReports": "Recent",
        "emptyHistory": "No reports yet",
        "serverStarting": "Starting local service…",
        "serverReady": "Local service ready",
        "serverStopped": "Local service disconnected",
        "openMenu": "Open Bugreport…",
        "exportMenu": "Export Report…",
        "revealMenu": "Reveal in Finder",
        "browserMenu": "Open in Browser",
        "newWindowMenu": "New Window",
        "reloadMenu": "Reload",
        "toggleSidebarMenu": "Toggle Sidebar",
        "minimizeMenu": "Minimize",
        "zoomMenu": "Zoom",
        "fileMenu": "File",
        "viewMenu": "View",
        "windowMenu": "Window",
        "aboutMenu": "About BH-V3",
        "hideMenu": "Hide BH-V3",
        "quitMenu": "Quit BH-V3",
        "dropTitle": "Drop a bugreport file here",
        "dropSubtitle": "Supports .zip or .txt. Processed locally only.",
        "pickFile": "Choose File…",
        "selectedPlaceholder": "No file selected",
        "remove": "Remove",
        "change": "Change",
        "vendorToggle": "Include vendor power data",
        "vendorHint": "Automatically detects supported private logs; failures do not affect the main report",
        "traceToggle": "Attach Kernel Trace",
        "upcomingBadge": "Coming soon",
        "vendorUpcomingHint": "Planned: select a vendor data file to attach when enabled. Currently unavailable.",
        "traceUpcomingHint": "Planned: attach a Trace file and device codename when enabled. Currently unavailable.",
        "checkingDuplicate": "Checking existing reports…",
        "duplicateTitle": "This log has already been analyzed",
        "duplicateBody": "An identical completed report was found. You can open it directly or generate a new report.\nDeleting the existing report removes this prompt.",
        "duplicateOpenExisting": "Open Existing Report",
        "duplicateReanalyze": "Analyze Again",
        "traceFileLabel": "Trace file",
        "traceFilePick": "Choose…",
        "traceDeviceLabel": "Device codename",
        "traceDevicePlaceholder": "Select codename",
        "traceHint": "Trace file and codename must be provided together for supported legacy devices only",
        "startAnalysis": "Analyze",
        "privacyNote": "Offline on-device analysis · Built for Android 12–16 (with legacy checkin support)",
        "errorSelectZipTxt": "Please choose a bugreport file in .zip or .txt format",
        "errorFileUnreadable": "Cannot read this file. Please check its permissions.",
        "errorFileTooLarge": "File exceeds the 8192 MB size limit",
        "errorTraceInvalid": "Unsupported Kernel Trace file (expected '# tracer: nop' on the first line)",
        "errorTracePair": "Please provide both a Kernel Trace file and a device codename",
        "uploadingMain": "Uploading bugreport…",
        "uploadingTrace": "Uploading Kernel Trace…",
        "creatingJob": "Creating analysis job…",
        "stagePrepare": "Prepare",
        "stageParse": "Parse",
        "stageExport": "Export",
        "stageDetailQueued": "Job created, starting shortly",
        "stageDetailVendor": "Detecting and converting vendor power data",
        "stageDetailAnalyze": "Parsing battery and background activity logs",
        "stageDetailExport": "Generating self-contained HTML report",
        "statusRunning": "Analyzing",
        "statusDone": "Completed",
        "statusFailed": "Failed",
        "preparingTask": "Preparing analysis",
        "elapsedPrefix": "Elapsed",
        "backgroundHint": "You can switch to other reports in the sidebar while this job continues",
        "stopOnQuitHint": "Quitting the app stops unfinished analysis jobs",
        "viewDetails": "Details",
        "loadingReport": "Loading report…",
        "retryAnalysis": "Analyze Again",
        "backToHome": "New Analysis",
        "tryAgain": "Try Again",
        "cancel": "Cancel",
        "deleteTitle": "Delete this report copy?",
        "deleteBody": "Only generated reports and cached data are removed. Your original bugreport file is untouched.",
        "deleteConfirm": "Delete",
        "deleteRunningError": "A running or queued analysis cannot be deleted",
        "deleteFailed": "Delete failed",
        "exportSuccess": "Report exported",
        "exportFailed": "Export failed",
        "openReport": "Open Report",
        "openInNewWindow": "Open in New Window",
        "deleteItem": "Delete…",
        "contextOpenReport": "Open",
        "serviceRestart": "Restart Service",
        "serviceRestartedMessage": "The local service connection was lost. Previously generated reports are still saved on disk.",
        "ok": "OK",
        "busyServer409": "Another analysis is already running. Please wait for it to finish.",
        "exportDefaultPrefix": "BH-V3-Report",
        "recordsUnit": "records",
        "kernelUnsupportedDevice": "Unsupported device codename"
    ]

    static func t(_ key: String) -> String {
        let table = isChinese ? zh : en
        return table[key] ?? zh[key] ?? key
    }
}

struct AppFailure: LocalizedError {
    let message: String
    var errorDescription: String? { message }
}

struct JobItem {
    let id: String
    let filename: String
    let status: String
    let stage: String
    let detail: String
    let reportPath: String?
    let error: String?
    let recordCount: Int64
    let elapsedMs: Double
    let date: Date

    var isRunning: Bool { status == "running" }

    static func fromAPI(_ dict: [String: Any]) -> JobItem? {
        guard let id = dict["job_id"] as? String, !id.isEmpty else { return nil }
        let number: (String) -> Double = { key in
            if let n = dict[key] as? NSNumber { return n.doubleValue }
            return 0
        }
        return JobItem(
            id: id,
            filename: (dict["filename"] as? String).flatMap { $0.isEmpty ? nil : $0 } ?? id,
            status: (dict["status"] as? String) ?? "unknown",
            stage: (dict["stage"] as? String) ?? "",
            detail: (dict["detail"] as? String) ?? "",
            reportPath: dict["report_url"] as? String,
            error: dict["error"] as? String,
            recordCount: Int64(number("record_count")),
            elapsedMs: number("elapsed_ms"),
            date: Date()
        )
    }

    static func fromDisk(jobDir: URL) -> JobItem? {
        let id = jobDir.lastPathComponent
        guard id.hasPrefix("job-") else { return nil }
        let fm = FileManager.default
        let resultURL = jobDir.appendingPathComponent("job-result.json")
        let htmlURL = jobDir.appendingPathComponent("html").appendingPathComponent("report.html")
        guard fm.fileExists(atPath: resultURL.path) || fm.fileExists(atPath: htmlURL.path) else { return nil }

        var dict: [String: Any] = [:]
        if let data = try? Data(contentsOf: resultURL),
           let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] {
            dict = obj
        }
        let attrs = try? fm.attributesOfItem(atPath: (fm.fileExists(atPath: htmlURL.path) ? htmlURL : resultURL).path)
        let modified = attrs?[.modificationDate] as? Date ?? Date.distantPast

        let inputDir = jobDir.appendingPathComponent("input")
        var name = id
        if let entries = try? fm.contentsOfDirectory(at: inputDir, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles]) {
            let mainFile = entries.first { url in
                let n = url.lastPathComponent
                return !n.hasPrefix("pm_input") && !n.hasPrefix("kt_input") && !n.hasPrefix("snap_")
            }
            if let mainFile = mainFile { name = mainFile.lastPathComponent }
        }

        let status = (dict["status"] as? String) ?? (fm.fileExists(atPath: htmlURL.path) ? "done" : "error")
        let recordCount = (dict["record_count"] as? NSNumber)?.int64Value ?? 0
        let elapsed = (dict["elapsed_ms"] as? NSNumber)?.doubleValue ?? 0
        return JobItem(
            id: id,
            filename: name,
            status: status,
            stage: status == "done" ? "done" : "",
            detail: "",
            reportPath: fm.fileExists(atPath: htmlURL.path) ? "/cases/\(id)/report.html" : nil,
            error: dict["error"] as? String,
            recordCount: recordCount,
            elapsedMs: elapsed,
            date: modified
        )
    }
}

extension NSLayoutConstraint {
    func withPriority(_ priority: NSLayoutConstraint.Priority) -> NSLayoutConstraint {
        self.priority = priority
        return self
    }
}

func formatByteCount(_ bytes: UInt64) -> String {
    ByteCountFormatter.string(fromByteCount: Int64(bytes), countStyle: .file)
}

func reportHTMLFile(reportsRoot: URL, jobID: String) -> URL {
    reportsRoot.appendingPathComponent(jobID, isDirectory: true)
        .appendingPathComponent("html", isDirectory: true)
        .appendingPathComponent("report.html", isDirectory: false)
}

func symbolImage(_ name: String, fallback: String? = nil, pointSize: CGFloat = 16, weight: NSFont.Weight = .regular) -> NSImage? {
    let config = NSImage.SymbolConfiguration(pointSize: pointSize, weight: weight)
    if let img = NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(config) {
        return img
    }
    if let fallback = fallback {
        return NSImage(systemSymbolName: fallback, accessibilityDescription: nil)?.withSymbolConfiguration(config)
    }
    return nil
}

final class StatusDotView: NSView {
    var dotColor: NSColor = .systemGray { didSet { needsDisplay = true } }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        var ancestor = superview
        var rowSelected = false
        var depth = 0
        while let current = ancestor, depth < 5 {
            if let row = current as? NSTableRowView {
                rowSelected = row.isSelected
                break
            }
            ancestor = current.superview
            depth += 1
        }
        let effectiveColor: NSColor = (rowSelected && dotColor != .systemRed) ? .white : dotColor
        effectiveColor.setFill()
        NSBezierPath(ovalIn: bounds.insetBy(dx: 3, dy: 3)).fill()
    }
}
