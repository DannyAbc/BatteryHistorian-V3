// Copyright 2026 CXL
// SPDX-License-Identifier: Apache-2.0
import AppKit
import WebKit
import UniformTypeIdentifiers

protocol MainWindowControllerDelegate: AnyObject {
    func mainWindowDidClose(_ controller: MainWindowController)
    func mainWindowDidRequestNewWindow(_ controller: MainWindowController)
    func mainWindow(_ controller: MainWindowController, openReportInNewWindow item: JobItem)
    func mainWindow(_ controller: MainWindowController, createWebViewFor url: URL) -> WKWebView
}

private final class ContentContainerViewController: NSViewController {
    private var currentChild: NSViewController?

    override func loadView() {
        view = NSView()
        view.wantsLayer = true
        view.layer?.backgroundColor = NSColor.windowBackgroundColor.cgColor
    }

    func show(_ child: NSViewController) {
        if currentChild === child { return }
        if let old = currentChild {
            old.view.removeFromSuperview()
            old.removeFromParent()
        }
        addChild(child)
        child.view.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(child.view)
        NSLayoutConstraint.activate([
            child.view.topAnchor.constraint(equalTo: view.topAnchor),
            child.view.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            child.view.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            child.view.bottomAnchor.constraint(equalTo: view.bottomAnchor)
        ])
        currentChild = child
    }
}

private extension NSToolbarItem.Identifier {
    static let bhSidebar = NSToolbarItem.Identifier("io.github.dannyabc.bhv3.sidebar")
    static let bhHome = NSToolbarItem.Identifier("io.github.dannyabc.bhv3.home")
    static let bhOpen = NSToolbarItem.Identifier("io.github.dannyabc.bhv3.open")
    static let bhExport = NSToolbarItem.Identifier("io.github.dannyabc.bhv3.export")
    static let bhReveal = NSToolbarItem.Identifier("io.github.dannyabc.bhv3.reveal")
    static let bhBrowser = NSToolbarItem.Identifier("io.github.dannyabc.bhv3.browser")
}

final class MainWindowController: NSWindowController, NSWindowDelegate, NSToolbarDelegate,
    SidebarViewControllerDelegate, ReportViewControllerDelegate {

    weak var coordinator: MainWindowControllerDelegate?

    private enum State: Equatable {
        case home
        case preparing(UUID)
        case job(String)
        case report(String)
    }

    let server: ServerManager

    private let splitController = NSSplitViewController()
    private let sidebarItem: NSSplitViewItem
    private let sidebarVC = SidebarViewController()
    private let containerVC = ContentContainerViewController()
    private lazy var homeVC: HomeViewController = {
        let vc = HomeViewController()
        vc.onStart = { [weak self] main in
            self?.requestAnalysis(main: main)
        }
        return vc
    }()

    private var progressVC: ProgressViewController?
    private var reportVC: ReportViewController?

    private var state: State = .home
    private let duplicateQueue = DispatchQueue(label: "io.github.dannyabc.bhv3.duplicate-check", qos: .userInitiated)
    private var mainHashCache: [String: String] = [:]
    private var isCheckingDuplicate = false
    private var liveJobs: [String: JobItem] = [:]
    private var stableDates: [String: Date] = [:]
    private var mergedItems: [JobItem] = []
    private var pollTimer: Timer?
    private var pollInFlight = false
    private var sideSelectionJobID: String?

    init(server: ServerManager, frameAutosaveName: String? = "BH-V3-MainWindow") {
        self.server = server
        let sideItem = NSSplitViewItem(sidebarWithViewController: sidebarVC)
        sideItem.minimumThickness = 190
        sideItem.maximumThickness = 310
        sideItem.canCollapse = true
        sideItem.canCollapseFromWindowResize = false
        sidebarItem = sideItem

        let contentItem = NSSplitViewItem(viewController: containerVC)
        contentItem.minimumThickness = 560
        splitController.addSplitViewItem(sideItem)
        splitController.addSplitViewItem(contentItem)

        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1340, height: 840),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false
        )
        window.title = L10n.t("appName")
        window.subtitle = L10n.t("appSubtitle")
        window.contentViewController = splitController
        window.contentMinSize = NSSize(width: 1020, height: 680)
        window.isReleasedWhenClosed = false
        window.toolbarStyle = .unified
        super.init(window: window)

        window.delegate = self
        sidebarVC.delegate = self
        buildToolbar()
        var hasSavedFrame = false
        if let name = frameAutosaveName {
            hasSavedFrame = UserDefaults.standard.string(forKey: "NSWindow Frame \(name)") != nil
            window.setFrameAutosaveName(name)
        }
        if !hasSavedFrame {
            window.setContentSize(NSSize(width: 1280, height: 800))
            DispatchQueue.main.async { [weak window] in
                window?.setContentSize(NSSize(width: 1280, height: 800))
            }
        }

        containerVC.show(homeVC)
        _ = sidebarVC.view

        pollTimer = Timer.scheduledTimer(withTimeInterval: 1.2, repeats: true) { [weak self] _ in
            self?.pollJobs()
        }
        if let timer = pollTimer { RunLoop.main.add(timer, forMode: .common) }
        DispatchQueue.main.async { [weak self] in
            self?.scanAndMergeDiskJobs(live: nil)
        }
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    deinit {
        pollTimer?.invalidate()
    }

    func windowWillClose(_ notification: Notification) {
        pollTimer?.invalidate()
        pollTimer = nil
        coordinator?.mainWindowDidClose(self)
    }

    // MARK: Public navigation entry points

    func showHome() {
        state = .home
        sideSelectionJobID = nil
        window?.title = L10n.t("appName")
        window?.subtitle = L10n.t("appSubtitle")
        containerVC.show(homeVC)
        refreshSidebarSelection()
        window?.toolbar?.validateVisibleItems()
    }

    func showJob(item: JobItem) {
        if item.status == "done", reportHTMLExists(jobID: item.id) {
            showReport(jobID: item.id, filename: item.filename)
            return
        }
        state = .job(item.id)
        sideSelectionJobID = item.id
        window?.title = item.filename
        window?.subtitle = item.status == "running" ? L10n.t("statusRunning") : L10n.t("statusFailed")

        let vc = ensureProgressVC()
        vc.onRetry = { [weak self] in self?.retryJob(id: item.id) }
        if item.status == "running" {
            vc.update(with: item)
        } else {
            vc.configureFailure(filename: item.filename, message: item.error ?? L10n.t("statusFailed"))
        }
        containerVC.show(vc)
        refreshSidebarSelection()
        window?.toolbar?.validateVisibleItems()
    }

    func showReport(jobID: String, filename: String, forceReload: Bool = false) {
        guard let url = server.reportURL(jobID: jobID) else {
            showHome()
            return
        }
        let previous = state
        state = .report(jobID)
        sideSelectionJobID = jobID
        window?.title = filename
        window?.subtitle = "BH-V3 · \(jobID)"

        let vc = ensureReportVC()
        if forceReload || !containerVCIsReport(vc) || previous != .report(jobID) {
            vc.load(url: url)
        }
        containerVC.show(vc)
        refreshSidebarSelection()
        window?.toolbar?.validateVisibleItems()
    }

    func showExternalReportURL(_ url: URL, autoLoad: Bool) {
        let jobID = extractJobID(from: url) ?? "external-\(UUID().uuidString.prefix(6))"
        state = .report(jobID)
        sideSelectionJobID = jobID.hasPrefix("job-") ? jobID : nil
        window?.title = L10n.t("openReport")
        window?.subtitle = "BH-V3"
        let vc = ensureReportVC()
        if autoLoad { vc.load(url: url) }
        containerVC.show(vc)
        window?.toolbar?.validateVisibleItems()
    }

    func startExternalAnalysis(mainURL: URL) {
        let ext = mainURL.pathExtension.lowercased()
        guard ext == "zip" || ext == "txt" else {
            showAlert(L10n.t("errorSelectZipTxt"))
            return
        }
        requestAnalysis(main: mainURL)
    }

    func setServerConnectionState(_ state: ServerConnectionState) {
        sidebarVC.setServerStatus(state: state)
        if state != .ready { window?.toolbar?.validateVisibleItems() }
        else { window?.toolbar?.validateVisibleItems() }
    }

    func reloadCurrentView() {
        switch state {
        case .home:
            homeVC.view.layoutSubtreeIfNeeded()
        case .job, .preparing:
            pollJobs()
        case .report:
            reportVC?.reload()
        }
    }

    // MARK: Analysis workflow

    private func requestAnalysis(main: URL) {
        guard !isCheckingDuplicate else { return }
        isCheckingDuplicate = true
        homeVC.setCheckingDuplicate(true)

        duplicateQueue.async { [weak self] in
            guard let self = self else { return }
            let hash = sha256Hex(of: main)
            let matches = hash.map { findCompletedReportsBySHA256(reportsRoot: self.server.reportsURL, matching: $0, cache: &self.mainHashCache) } ?? []
            DispatchQueue.main.async { [weak self] in
                guard let self = self else { return }
                self.isCheckingDuplicate = false
                self.homeVC.setCheckingDuplicate(false)
                guard hash != nil else {
                    self.showAlert(L10n.t("errorFileUnreadable"))
                    return
                }
                if matches.isEmpty {
                    self.performAnalysis(main: main)
                } else {
                    self.presentDuplicatePrompt(main: main, matches: matches)
                }
            }
        }
    }

    private func presentDuplicatePrompt(main: URL, matches: [JobItem]) {
        guard let first = matches.first else {
            performAnalysis(main: main)
            return
        }
        let alert = NSAlert()
        alert.messageText = L10n.t("duplicateTitle")
        alert.informativeText = L10n.t("duplicateBody")
        alert.addButton(withTitle: L10n.t("duplicateOpenExisting"))
        alert.addButton(withTitle: L10n.t("duplicateReanalyze"))
        alert.addButton(withTitle: L10n.t("cancel"))

        let handle: (NSApplication.ModalResponse) -> Void = { [weak self] response in
            guard let self = self else { return }
            if response == .alertFirstButtonReturn {
                self.showReport(jobID: first.id, filename: first.filename)
            } else if response == .alertSecondButtonReturn {
                self.performAnalysis(main: main)
            }
        }
        if let window = window {
            alert.beginSheetModal(for: window, completionHandler: handle)
        } else {
            handle(alert.runModal())
        }
    }

    private func performAnalysis(main: URL) {
        let token = UUID()
        state = .preparing(token)
        sideSelectionJobID = nil
        window?.title = main.lastPathComponent
        window?.subtitle = L10n.t("preparingTask")

        let vc = ensureProgressVC()
        vc.configurePreparing(filename: main.lastPathComponent, message: L10n.t("uploadingMain"))
        vc.onRetry = { [weak self] in self?.performAnalysis(main: main) }
        containerVC.show(vc)
        refreshSidebarSelection()

        guard server.isReady else {
            vc.showFailure(L10n.t("serverStopped"), detail: "")
            return
        }

        server.startJob(mainURL: main, vendor: homeVC.vendorEnabled, traceURL: nil, traceDevice: nil, progress: { [weak self] message in
            guard let self = self, self.state == .preparing(token) else { return }
            self.progressVC?.updatePreparingMessage(message)
        }) { [weak self] result in
            guard let self = self else { return }
            switch result {
            case .success(let jobID):
                let optimistic = JobItem(
                    id: jobID, filename: main.lastPathComponent, status: "running",
                    stage: "queued", detail: L10n.t("preparingTask"), reportPath: nil,
                    error: nil, recordCount: 0, elapsedMs: 0, date: Date()
                )
                self.liveJobs[jobID] = optimistic
                self.stableDates[jobID] = Date()
                if self.state == .preparing(token) {
                    self.state = .job(jobID)
                    self.sideSelectionJobID = jobID
                    self.window?.title = main.lastPathComponent
                    self.window?.subtitle = L10n.t("statusRunning")
                    self.progressVC?.update(with: optimistic)
                    self.refreshSidebarSelection()
                } else {
                    self.refreshSidebarSelection()
                }
            case .failure(let error):
                if self.state == .preparing(token) {
                    self.progressVC?.showFailure(error.localizedDescription)
                } else {
                    self.showAlert(error.localizedDescription)
                }
            }
        }
    }

    private func retryJob(id: String) {
        let inputDir = server.reportsURL.appendingPathComponent(id, isDirectory: true).appendingPathComponent("input", isDirectory: true)
        guard let files = try? FileManager.default.contentsOfDirectory(at: inputDir, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles]),
              let main = files.sorted(by: { $0.lastPathComponent < $1.lastPathComponent }).first(where: { candidate in
                  let name = candidate.lastPathComponent
                  return !["pm_input", "kt_input", "snap_"].contains(where: { prefix in name.hasPrefix(prefix) })
              }) else {
            showHome()
            return
        }
        performAnalysis(main: main)
    }

    // MARK: Polling and disk history

    private func pollJobs() {
        guard server.isReady, !pollInFlight else { return }
        pollInFlight = true
        server.fetchJobList { [weak self] items in
            guard let self = self else { return }
            self.pollInFlight = false
            var nextLive = self.liveJobs.filter { key, value in
                value.isRunning && !key.hasPrefix("persisted-")
            }
            for item in items ?? [] {
                if let existingDate = self.stableDates[item.id] {
                    nextLive[item.id] = JobItem(
                        id: item.id, filename: item.filename, status: item.status,
                        stage: item.stage, detail: item.detail, reportPath: item.reportPath,
                        error: item.error, recordCount: item.recordCount, elapsedMs: item.elapsedMs,
                        date: existingDate
                    )
                } else {
                    self.stableDates[item.id] = item.date
                    nextLive[item.id] = item
                }
            }
            self.liveJobs = nextLive
            self.scanAndMergeDiskJobs(live: nextLive)
            self.updateCurrentProgressIfNeeded()
        }
    }

    private func scanAndMergeDiskJobs(live: [String: JobItem]?) {
        let fm = FileManager.default
        guard let dirs = try? fm.contentsOfDirectory(at: server.reportsURL, includingPropertiesForKeys: [.contentModificationDateKey], options: [.skipsHiddenFiles]) else { return }
        var disk: [String: JobItem] = [:]
        for url in dirs where url.lastPathComponent.hasPrefix("job-") {
            var isDir: ObjCBool = false
            guard fm.fileExists(atPath: url.path, isDirectory: &isDir), isDir.boolValue else { continue }
            if let item = JobItem.fromDisk(jobDir: url) { disk[item.id] = item }
        }

        var merged = disk
        let currentLive = live ?? liveJobs
        for (key, item) in currentLive {
            if item.status == "done" || item.status == "running" || item.error != nil {
                merged[key] = item
            }
        }

        for id in merged.keys { stableDates[id] = merged[id]?.date ?? stableDates[id] }
        mergedItems = merged.values.sorted { lhs, rhs in
            let ls = jobSortTime(lhs.id)
            let rs = jobSortTime(rhs.id)
            if ls != rs { return ls > rs }
            return lhs.date > rhs.date
        }
        refreshSidebarSelection()
        updateCurrentProgressIfNeeded()
    }

    private func updateCurrentProgressIfNeeded() {
        guard case .job(let jobID) = state, let item = mergedItems.first(where: { $0.id == jobID }) else { return }
        let vc = ensureProgressVC()
        if item.status == "done" && reportHTMLExists(jobID: jobID) {
            showReport(jobID: jobID, filename: item.filename)
        } else {
            vc.update(with: item)
        }
    }

    private func refreshSidebarSelection() {
        sidebarVC.updateItems(mergedItems, selectedID: sideSelectionJobID, preserveSelection: true)
    }

    // MARK: Helpers

    private func ensureProgressVC() -> ProgressViewController {
        if let existing = progressVC { return existing }
        let vc = ProgressViewController()
        vc.onBack = { [weak self] in self?.showHome() }
        progressVC = vc
        return vc
    }

    private func ensureReportVC() -> ReportViewController {
        if let existing = reportVC { return existing }
        let vc = ReportViewController()
        vc.reportDelegate = self
        _ = vc.view
        reportVC = vc
        return vc
    }

    private func containerVCIsReport(_ vc: ReportViewController) -> Bool {
        return containerVC.children.contains(vc) && vc.view.superview != nil
    }

    private func reportHTMLExists(jobID: String) -> Bool {
        FileManager.default.fileExists(atPath: reportHTMLFile(reportsRoot: server.reportsURL, jobID: jobID).path)
    }

    private func extractJobID(from url: URL) -> String? {
        let parts = url.pathComponents.filter { $0 != "/" }
        if parts.count >= 2, parts[0] == "cases", parts[1].hasPrefix("job-") { return parts[1] }
        return nil
    }

    private func jobSortTime(_ id: String) -> TimeInterval {
        let parts = id.split(separator: "-")
        if parts.count >= 2, let ms = TimeInterval(parts[1]) { return ms / 1000.0 }
        return 0
    }

    private func showAlert(_ message: String) {
        let alert = NSAlert()
        alert.messageText = "BH-V3"
        alert.informativeText = message
        alert.alertStyle = .warning
        if let window = window {
            alert.beginSheetModal(for: window, completionHandler: nil)
        } else {
            alert.runModal()
        }
    }

    // MARK: Actions

    @objc func goHomeAction(_ sender: Any?) { showHome() }

    @objc func openFileAction(_ sender: Any?) {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.canChooseFiles = true
        panel.allowedContentTypes = ["zip", "txt"].compactMap { UTType(filenameExtension: $0) }
        if let win = window {
            panel.beginSheetModal(for: win) { [weak self] result in
                guard result == .OK, let url = panel.url, let self = self else { return }
                self.homeVC.setMainFile(url)
                self.showHome()
            }
        } else if panel.runModal() == .OK, let url = panel.url {
            homeVC.setMainFile(url)
            showHome()
        }
    }

    @objc func toggleSidebarAction(_ sender: Any?) {
        sidebarItem.isCollapsed.toggle()
    }

    @objc func exportAction(_ sender: Any?) {
        guard let jobID = currentExportableJobID() else { return }
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "\(L10n.t("exportDefaultPrefix"))-\(jobID.suffix(8)).html"
        panel.allowedContentTypes = [.html]
        panel.canCreateDirectories = true
        panel.beginSheetModal(for: window!) { [weak self] result in
            guard let self = self, result == .OK, let url = panel.url else { return }
            do {
                let source = reportHTMLFile(reportsRoot: self.server.reportsURL, jobID: jobID)
                if FileManager.default.fileExists(atPath: url.path) {
                    try FileManager.default.removeItem(at: url)
                }
                try FileManager.default.copyItem(at: source, to: url)
                self.reportVC?.showToast(L10n.t("exportSuccess"))
            } catch {
                self.showAlert("\(L10n.t("exportFailed"))：\(error.localizedDescription)")
            }
        }
    }

    @objc func revealAction(_ sender: Any?) {
        if let jobID = currentJobIDForActions() {
            let folder = server.reportsURL.appendingPathComponent(jobID, isDirectory: true)
            if FileManager.default.fileExists(atPath: folder.path) {
                NSWorkspace.shared.activateFileViewerSelecting([folder])
                return
            }
        }
        NSWorkspace.shared.open(server.reportsURL)
    }

    @objc func browserAction(_ sender: Any?) {
        if let vc = reportVC, let url = vc.webView.url, containerVCIsReport(vc) {
            NSWorkspace.shared.open(url)
            return
        }
        if let jobID = currentJobIDForActions(), let url = server.reportURL(jobID: jobID) {
            NSWorkspace.shared.open(url)
        }
    }

    @objc func reloadAction(_ sender: Any?) { reloadCurrentView() }

    func newWindowAction(_ sender: Any?) {
        coordinator?.mainWindowDidRequestNewWindow(self)
    }

    var webViewForNewHost: WKWebView {
        return ensureReportVC().webView
    }

    private func currentJobIDForActions() -> String? {
        switch state {
        case .job(let id), .report(let id): return id
        case .home, .preparing: return nil
        }
    }

    private func currentExportableJobID() -> String? {
        guard let jobID = currentJobIDForActions(), reportHTMLExists(jobID: jobID) else { return nil }
        return jobID
    }

    // MARK: SidebarViewControllerDelegate

    func sidebarDidRequestNewAnalysis(_ sidebar: SidebarViewController) {
        showHome()
    }

    func sidebar(_ sidebar: SidebarViewController, didSelect item: JobItem, openInNewWindow: Bool) {
        if openInNewWindow {
            coordinator?.mainWindow(self, openReportInNewWindow: item)
        } else {
            showJob(item: item)
        }
    }

    func sidebar(_ sidebar: SidebarViewController, didRequestReveal item: JobItem) {
        let url = server.reportsURL.appendingPathComponent(item.id, isDirectory: true)
        if FileManager.default.fileExists(atPath: url.path) {
            NSWorkspace.shared.activateFileViewerSelecting([url])
        }
    }

    func sidebar(_ sidebar: SidebarViewController, didRequestOpenInBrowser item: JobItem) {
        if let url = server.reportURL(jobID: item.id) { NSWorkspace.shared.open(url) }
    }

    func sidebar(_ sidebar: SidebarViewController, didRequestDelete item: JobItem) {
        guard !item.isRunning else {
            showAlert(L10n.t("deleteRunningError"))
            return
        }
        let alert = NSAlert()
        alert.messageText = L10n.t("deleteTitle")
        alert.informativeText = "\(item.filename)\n\(L10n.t("deleteBody"))"
        alert.alertStyle = .warning
        alert.addButton(withTitle: L10n.t("deleteConfirm")).hasDestructiveAction = true
        alert.addButton(withTitle: L10n.t("cancel"))
        alert.beginSheetModal(for: window!, completionHandler: { [weak self] response in
            guard let self = self, response == .alertFirstButtonReturn else { return }
            self.server.deleteJob(jobID: item.id) { [weak self] result in
                guard let self = self else { return }
                switch result {
                case .success:
                    self.liveJobs.removeValue(forKey: item.id)
                    self.stableDates.removeValue(forKey: item.id)
                    self.mainHashCache.removeValue(forKey: item.id)
                    if self.sideSelectionJobID == item.id { self.showHome() }
                    self.scanAndMergeDiskJobs(live: self.liveJobs)
                case .failure(let error):
                    self.showAlert("\(L10n.t("deleteFailed"))：\(error.localizedDescription)")
                }
            }
        })
    }

    // MARK: ReportViewControllerDelegate

    func reportView(_ controller: ReportViewController, openInNewWindow url: URL) -> WKWebView? {
        return coordinator?.mainWindow(self, createWebViewFor: url)
    }

    func reportViewDidChangeNavigation(_ controller: ReportViewController, url: URL?, title: String?) {
        guard state == .report(controller.currentJobID ?? "") || containerVCIsReport(controller) else { return }
        if let jobID = controller.currentJobID, state != .report(jobID) {
            state = .report(jobID)
            sideSelectionJobID = jobID
            if let found = mergedItems.first(where: { $0.id == jobID }) {
                window?.title = found.filename
            }
        }
        if let title = title, !title.isEmpty, controller.currentJobID == nil {
            window?.title = title
        }
        window?.toolbar?.validateVisibleItems()
    }

    func reportView(_ controller: ReportViewController, didFailToLoad error: Error) {
        let nsError = error as NSError
        if nsError.domain == NSURLErrorDomain && nsError.code == NSURLErrorCancelled { return }
        showAlert(error.localizedDescription)
    }

    // MARK: Toolbar

    private func buildToolbar() {
        let toolbar = NSToolbar(identifier: "io.github.dannyabc.bhv3.toolbar")
        toolbar.delegate = self
        toolbar.displayMode = .iconOnly
        toolbar.allowsUserCustomization = true
        window?.toolbar = toolbar
    }

    func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        [.bhSidebar, .bhHome, .bhOpen, .flexibleSpace, .bhExport, .bhReveal, .bhBrowser]
    }

    func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        toolbarDefaultItemIdentifiers(toolbar)
    }

    func toolbar(_ toolbar: NSToolbar, itemForItemIdentifier itemIdentifier: NSToolbarItem.Identifier, willBeInsertedIntoToolbar flag: Bool) -> NSToolbarItem? {
        let item = NSToolbarItem(itemIdentifier: itemIdentifier)
        switch itemIdentifier {
        case .bhSidebar:
            item.label = L10n.t("toggleSidebarMenu")
            item.toolTip = L10n.t("toggleSidebarMenu")
            item.image = symbolImage("sidebar.left", pointSize: 15)
            item.target = self
            item.action = #selector(toggleSidebarAction(_:))
        case .bhHome:
            item.label = L10n.t("newAnalysis")
            item.toolTip = L10n.t("newAnalysis")
            item.image = symbolImage("house", pointSize: 15)
            item.target = self
            item.action = #selector(goHomeAction(_:))
        case .bhOpen:
            item.label = L10n.t("openMenu")
            item.toolTip = L10n.t("openMenu")
            item.image = symbolImage("folder.badge.plus", fallback: "folder", pointSize: 15)
            item.target = self
            item.action = #selector(openFileAction(_:))
        case .bhExport:
            item.label = L10n.t("exportMenu")
            item.toolTip = L10n.t("exportMenu")
            item.image = symbolImage("square.and.arrow.up", pointSize: 15)
            item.target = self
            item.action = #selector(exportAction(_:))
        case .bhReveal:
            item.label = L10n.t("revealMenu")
            item.toolTip = L10n.t("revealMenu")
            item.image = symbolImage("folder", pointSize: 15)
            item.target = self
            item.action = #selector(revealAction(_:))
        case .bhBrowser:
            item.label = L10n.t("browserMenu")
            item.toolTip = L10n.t("browserMenu")
            item.image = symbolImage("safari", fallback: "arrow.up.right.square", pointSize: 15)
            item.target = self
            item.action = #selector(browserAction(_:))
        default:
            return nil
        }
        return item
    }

    func validateToolbarItem(_ item: NSToolbarItem) -> Bool {
        switch item.itemIdentifier {
        case .bhExport:
            return currentExportableJobID() != nil
        case .bhBrowser, .bhReveal:
            return currentJobIDForActions() != nil
        default:
            return true
        }
    }
}
