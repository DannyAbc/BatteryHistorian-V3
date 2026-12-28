// Copyright 2026 CXL
// SPDX-License-Identifier: Apache-2.0
import AppKit
import WebKit

final class AppDelegate: NSObject, NSApplicationDelegate, ServerManagerDelegate, MainWindowControllerDelegate {
    private let serverManager = ServerManager()
    private var windows: [MainWindowController] = []
    private var pendingOpenFiles: [URL] = []
    private var isTerminating = false
    private var isRestartingService = false

    override init() {
        super.init()
        serverManager.delegate = self
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        buildMainMenu()
        openNewWindow()
        serverManager.start()
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        if !flag || windows.isEmpty {
            openNewWindow()
        } else if let front = windows.first {
            front.window?.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
        }
        return true
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        let valid = urls.filter { ["zip", "txt"].contains($0.pathExtension.lowercased()) }
        guard let file = valid.first else {
            showSimpleAlert(title: "BH-V3", message: L10n.t("errorSelectZipTxt"))
            return
        }
        if serverManager.isReady, let target = windows.first {
            target.startExternalAnalysis(mainURL: file)
        } else {
            pendingOpenFiles.append(file)
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        return false
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        if isTerminating { return .terminateNow }
        isTerminating = true
        serverManager.stop()
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.2) {
            NSApp.reply(toApplicationShouldTerminate: true)
        }
        return .terminateLater
    }

    func applicationWillTerminate(_ notification: Notification) {
        serverManager.stop()
    }

    // MARK: Window management

    @discardableResult
    private func openNewWindow(cascadeFrom: NSWindow? = nil) -> MainWindowController {
        let autosave = windows.isEmpty ? "BH-V3-MainWindow" : nil
        let controller = MainWindowController(server: serverManager, frameAutosaveName: autosave)
        controller.coordinator = self
        windows.append(controller)

        if let base = cascadeFrom?.frame {
            controller.window?.setFrameOrigin(NSPoint(x: base.minX + 36, y: base.maxY - base.height - 36))
        } else if windows.count == 1 {
            controller.window?.center()
        }

        controller.showWindow(nil)
        controller.window?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        return controller
    }

    func mainWindowDidClose(_ controller: MainWindowController) {
        windows.removeAll { $0 === controller }
    }

    func mainWindowDidRequestNewWindow(_ controller: MainWindowController) {
        let newController = openNewWindow(cascadeFrom: controller.window)
        newController.showHome()
    }

    func mainWindow(_ controller: MainWindowController, openReportInNewWindow item: JobItem) {
        let newController = openNewWindow(cascadeFrom: controller.window)
        if item.id.isEmpty {
            newController.showHome()
        } else {
            newController.showJob(item: item)
        }
    }

    func mainWindow(_ controller: MainWindowController, createWebViewFor url: URL) -> WKWebView {
        let newController = openNewWindow(cascadeFrom: controller.window)
        newController.showExternalReportURL(url, autoLoad: false)
        return newController.webViewForNewHost
    }

    // MARK: ServerManagerDelegate

    func serverManagerDidBecomeReady(_ manager: ServerManager) {
        isRestartingService = false
        windows.forEach { $0.setServerConnectionState(.ready) }
        if let firstFile = pendingOpenFiles.first, let target = windows.first {
            pendingOpenFiles.removeAll()
            target.startExternalAnalysis(mainURL: firstFile)
        }
    }

    func serverManager(_ manager: ServerManager, didFailWithMessage message: String) {
        windows.forEach { $0.setServerConnectionState(.offline) }
        presentServiceRecoveryAlert(message: message)
    }

    func serverManager(_ manager: ServerManager, didExitUnexpectedly code: Int32) {
        windows.forEach { $0.setServerConnectionState(.offline) }
        presentServiceRecoveryAlert(message: "\(L10n.t("serviceRestartedMessage"))\n(Exit code: \(code))")
    }

    private func presentServiceRecoveryAlert(message: String) {
        if isRestartingService || isTerminating { return }
        isRestartingService = true
        let alert = NSAlert()
        alert.messageText = "BH-V3"
        alert.informativeText = message
        alert.alertStyle = .warning
        alert.addButton(withTitle: L10n.t("serviceRestart"))
        alert.addButton(withTitle: L10n.t("ok"))

        let finish: (NSApplication.ModalResponse) -> Void = { [weak self] response in
            guard let self = self else { return }
            if response == .alertFirstButtonReturn {
                self.windows.forEach { $0.setServerConnectionState(.starting) }
                self.serverManager.restart()
            } else {
                self.isRestartingService = false
            }
        }
        if let window = NSApp.keyWindow ?? windows.first?.window {
            alert.beginSheetModal(for: window, completionHandler: finish)
        } else {
            finish(alert.runModal())
        }
    }

    // MARK: Menus

    private func buildMainMenu() {
        let mainMenu = NSMenu()

        let appMenuItem = NSMenuItem()
        mainMenu.addItem(appMenuItem)
        let appMenu = NSMenu(title: "BH-V3")
        appMenuItem.submenu = appMenu
        appMenu.addItem(withTitle: L10n.t("aboutMenu"), action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)), keyEquivalent: "").target = nil
        appMenu.addItem(.separator())
        appMenu.addItem(withTitle: L10n.t("hideMenu"), action: #selector(NSApplication.hide(_:)), keyEquivalent: "h").target = nil
        let hideOthers = appMenu.addItem(withTitle: L10n.isChinese ? "隐藏其他" : "Hide Others", action: #selector(NSApplication.hideOtherApplications(_:)), keyEquivalent: "h")
        hideOthers.keyEquivalentModifierMask = [.command, .option]
        hideOthers.target = nil
        appMenu.addItem(withTitle: L10n.isChinese ? "全部显示" : "Show All", action: #selector(NSApplication.unhideAllApplications(_:)), keyEquivalent: "").target = nil
        appMenu.addItem(.separator())
        appMenu.addItem(withTitle: L10n.t("quitMenu"), action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q").target = nil

        let fileMenuItem = NSMenuItem()
        mainMenu.addItem(fileMenuItem)
        let fileMenu = NSMenu(title: L10n.t("fileMenu"))
        fileMenuItem.submenu = fileMenu

        let newWindowItem = fileMenu.addItem(withTitle: L10n.t("newWindowMenu"), action: #selector(menuNewWindow(_:)), keyEquivalent: "n")
        newWindowItem.target = self
        let openItem = fileMenu.addItem(withTitle: L10n.t("openMenu"), action: #selector(menuOpenFile(_:)), keyEquivalent: "o")
        openItem.target = self
        fileMenu.addItem(.separator())
        let exportItem = fileMenu.addItem(withTitle: L10n.t("exportMenu"), action: #selector(menuExport(_:)), keyEquivalent: "s")
        exportItem.keyEquivalentModifierMask = [.command, .shift]
        exportItem.target = self
        let revealItem = fileMenu.addItem(withTitle: L10n.t("revealMenu"), action: #selector(menuReveal(_:)), keyEquivalent: "")
        revealItem.target = self
        let browserItem = fileMenu.addItem(withTitle: L10n.t("browserMenu"), action: #selector(menuBrowser(_:)), keyEquivalent: "")
        browserItem.target = self
        fileMenu.addItem(.separator())
        fileMenu.addItem(withTitle: L10n.isChinese ? "关闭窗口" : "Close Window", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w").target = nil

        let viewMenuItem = NSMenuItem()
        mainMenu.addItem(viewMenuItem)
        let viewMenu = NSMenu(title: L10n.t("viewMenu"))
        viewMenuItem.submenu = viewMenu
        let homeItem = viewMenu.addItem(withTitle: L10n.t("newAnalysis"), action: #selector(menuHome(_:)), keyEquivalent: "h")
        homeItem.keyEquivalentModifierMask = [.command, .shift]
        homeItem.target = self
        let reloadItem = viewMenu.addItem(withTitle: L10n.t("reloadMenu"), action: #selector(menuReload(_:)), keyEquivalent: "r")
        reloadItem.target = self
        viewMenu.addItem(.separator())
        let sidebarItem = viewMenu.addItem(withTitle: L10n.t("toggleSidebarMenu"), action: #selector(menuToggleSidebar(_:)), keyEquivalent: "s")
        sidebarItem.keyEquivalentModifierMask = [.command, .option]
        sidebarItem.target = self

        let windowMenuItem = NSMenuItem()
        mainMenu.addItem(windowMenuItem)
        let windowMenu = NSMenu(title: L10n.t("windowMenu"))
        windowMenuItem.submenu = windowMenu
        NSApp.windowsMenu = windowMenu
        windowMenu.addItem(withTitle: L10n.t("minimizeMenu"), action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m").target = nil
        windowMenu.addItem(withTitle: L10n.t("zoomMenu"), action: #selector(NSWindow.performZoom(_:)), keyEquivalent: "").target = nil
        windowMenu.addItem(.separator())
        let fullScreen = windowMenu.addItem(withTitle: L10n.isChinese ? "进入全屏" : "Enter Full Screen", action: #selector(NSWindow.toggleFullScreen(_:)), keyEquivalent: "f")
        fullScreen.keyEquivalentModifierMask = [.command, .control]
        fullScreen.target = nil

        NSApp.mainMenu = mainMenu
    }

    private var frontWindowController: MainWindowController? {
        if let key = NSApp.keyWindow?.windowController as? MainWindowController { return key }
        if let main = NSApp.mainWindow?.windowController as? MainWindowController { return main }
        return windows.first
    }

    @objc private func menuNewWindow(_ sender: Any?) {
        let controller = openNewWindow(cascadeFrom: frontWindowController?.window)
        controller.showHome()
    }

    @objc private func menuOpenFile(_ sender: Any?) { frontWindowController?.openFileAction(sender) }
    @objc private func menuExport(_ sender: Any?) { frontWindowController?.exportAction(sender) }
    @objc private func menuReveal(_ sender: Any?) { frontWindowController?.revealAction(sender) }
    @objc private func menuBrowser(_ sender: Any?) { frontWindowController?.browserAction(sender) }
    @objc private func menuHome(_ sender: Any?) { frontWindowController?.showHome() }
    @objc private func menuReload(_ sender: Any?) { frontWindowController?.reloadAction(sender) }
    @objc private func menuToggleSidebar(_ sender: Any?) { frontWindowController?.toggleSidebarAction(sender) }

    private func showSimpleAlert(title: String, message: String) {
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = message
        alert.runModal()
    }
}
