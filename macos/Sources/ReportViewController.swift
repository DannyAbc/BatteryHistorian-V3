// Copyright 2026 CXL
// SPDX-License-Identifier: Apache-2.0
import AppKit
import WebKit
import UniformTypeIdentifiers

protocol ReportViewControllerDelegate: AnyObject {
    func reportView(_ controller: ReportViewController, openInNewWindow url: URL) -> WKWebView?
    func reportViewDidChangeNavigation(_ controller: ReportViewController, url: URL?, title: String?)
    func reportView(_ controller: ReportViewController, didFailToLoad error: Error)
}

final class ReportViewController: NSViewController, WKUIDelegate, WKNavigationDelegate, WKDownloadDelegate {
    weak var reportDelegate: ReportViewControllerDelegate?

    let webView: WKWebView
    private(set) var currentJobID: String?

    private var downloads: [ObjectIdentifier: WKDownload] = [:]
    private var downloadTargets: [ObjectIdentifier: URL] = [:]
    private var observations: [NSKeyValueObservation] = []
    private let loadingOverlay = NSVisualEffectView()
    private let loadingSpinner = NSProgressIndicator()
    private var loadingHideWork: DispatchWorkItem?
    private let toastContainer = NSVisualEffectView()
    private let toastLabel = NSTextField(labelWithString: "")
    private var toastGeneration = 0

    override init(nibName nibNameOrNil: NSNib.Name?, bundle nibBundleOrNil: Bundle?) {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = WKWebsiteDataStore.default()
        webView = WKWebView(frame: .zero, configuration: config)
        super.init(nibName: nibNameOrNil, bundle: nibBundleOrNil)
    }

    convenience init() {
        self.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func loadView() {
        view = NSView()
        webView.translatesAutoresizingMaskIntoConstraints = false
        webView.uiDelegate = self
        webView.navigationDelegate = self
        webView.allowsMagnification = true
        webView.allowsBackForwardNavigationGestures = false
        webView.setValue(false, forKey: "drawsBackground")
        view.addSubview(webView)

        toastContainer.material = .hudWindow
        toastContainer.blendingMode = .withinWindow
        toastContainer.state = .active
        toastContainer.wantsLayer = true
        toastContainer.layer?.cornerRadius = 8
        toastLabel.font = NSFont.systemFont(ofSize: 12.5, weight: .medium)
        toastLabel.textColor = .white
        toastLabel.translatesAutoresizingMaskIntoConstraints = false
        toastContainer.addSubview(toastLabel)
        toastContainer.translatesAutoresizingMaskIntoConstraints = false
        toastContainer.alphaValue = 0
        view.addSubview(toastContainer)

        NSLayoutConstraint.activate([
            webView.topAnchor.constraint(equalTo: view.topAnchor),
            webView.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            webView.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            webView.bottomAnchor.constraint(equalTo: view.bottomAnchor),

            toastContainer.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            toastContainer.bottomAnchor.constraint(equalTo: view.bottomAnchor, constant: -22),
            toastLabel.centerXAnchor.constraint(equalTo: toastContainer.centerXAnchor),
            toastLabel.centerYAnchor.constraint(equalTo: toastContainer.centerYAnchor),
            toastLabel.leadingAnchor.constraint(equalTo: toastContainer.leadingAnchor, constant: 16),
            toastLabel.trailingAnchor.constraint(equalTo: toastContainer.trailingAnchor, constant: -16),
            toastLabel.topAnchor.constraint(equalTo: toastContainer.topAnchor, constant: 8),
            toastLabel.bottomAnchor.constraint(equalTo: toastContainer.bottomAnchor, constant: -8)
        ])

        loadingOverlay.material = .contentBackground
        loadingOverlay.blendingMode = .withinWindow
        loadingOverlay.state = .active
        loadingOverlay.translatesAutoresizingMaskIntoConstraints = false
        loadingSpinner.style = .spinning
        loadingSpinner.controlSize = .regular
        loadingSpinner.isIndeterminate = true
        let loadingText = NSTextField(labelWithString: L10n.t("loadingReport"))
        loadingText.font = NSFont.systemFont(ofSize: 14)
        loadingText.textColor = .secondaryLabelColor
        let loadingStack = NSStackView(views: [loadingSpinner, loadingText])
        loadingStack.orientation = .horizontal
        loadingStack.alignment = .centerY
        loadingStack.spacing = 10
        loadingStack.translatesAutoresizingMaskIntoConstraints = false
        loadingOverlay.addSubview(loadingStack)
        loadingOverlay.isHidden = true
        view.addSubview(loadingOverlay)
        NSLayoutConstraint.activate([
            loadingOverlay.topAnchor.constraint(equalTo: view.topAnchor),
            loadingOverlay.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            loadingOverlay.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            loadingOverlay.bottomAnchor.constraint(equalTo: view.bottomAnchor),
            loadingStack.centerXAnchor.constraint(equalTo: loadingOverlay.centerXAnchor),
            loadingStack.centerYAnchor.constraint(equalTo: loadingOverlay.centerYAnchor)
        ])

        observations.append(webView.observe(\.url, options: [.new]) { [weak self] wv, _ in
            DispatchQueue.main.async {
                self?.updateCurrentJob(from: wv.url)
                if let self = self { self.reportDelegate?.reportViewDidChangeNavigation(self, url: wv.url, title: wv.title) }
            }
        })
        observations.append(webView.observe(\.title, options: [.new]) { [weak self] wv, _ in
            DispatchQueue.main.async {
                if let self = self { self.reportDelegate?.reportViewDidChangeNavigation(self, url: wv.url, title: wv.title) }
            }
        })
    }

    func load(url: URL) {
        if !isViewLoaded { _ = view }
        showLoadingOverlay()
        updateCurrentJob(from: url)
        webView.load(URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 60))
    }

    private func showLoadingOverlay() {
        loadingHideWork?.cancel()
        loadingOverlay.isHidden = false
        loadingOverlay.alphaValue = 1
        loadingSpinner.startAnimation(nil)
        view.addSubview(loadingOverlay)
    }

    private func hideLoadingOverlay() {
        loadingHideWork?.cancel()
        loadingSpinner.stopAnimation(nil)
        NSAnimationContext.runAnimationGroup({ context in
            context.duration = 0.2
            loadingOverlay.animator().alphaValue = 0
        }, completionHandler: { [weak self] in
            guard let self = self, self.loadingOverlay.alphaValue < 0.05 else { return }
            self.loadingOverlay.isHidden = true
        })
    }

    func reload() {
        webView.reload()
    }

    func exportCurrentReport(to destination: URL, reportsRoot: URL) throws {
        guard let jobID = currentJobID else {
            throw AppFailure(message: "当前页面不是可导出的报告")
        }
        let source = reportHTMLFile(reportsRoot: reportsRoot, jobID: jobID)
        guard FileManager.default.fileExists(atPath: source.path) else {
            throw AppFailure(message: "报告文件尚未生成完成")
        }
        if FileManager.default.fileExists(atPath: destination.path) {
            try FileManager.default.removeItem(at: destination)
        }
        try FileManager.default.copyItem(at: source, to: destination)
    }

    func showToast(_ message: String) {
        if !isViewLoaded { return }
        toastGeneration += 1
        let generation = toastGeneration
        toastLabel.stringValue = message
        NSAnimationContext.runAnimationGroup { context in
            context.duration = 0.2
            toastContainer.animator().alphaValue = 1
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 3.5) { [weak self] in
            guard let self = self, self.toastGeneration == generation else { return }
            NSAnimationContext.runAnimationGroup { context in
                context.duration = 0.3
                self.toastContainer.animator().alphaValue = 0
            }
        }
    }

    private func updateCurrentJob(from url: URL?) {
        guard let url = url else { return }
        let parts = url.pathComponents.filter { $0 != "/" }
        if parts.count >= 2, parts[0] == "cases", parts[1].hasPrefix("job-") {
            currentJobID = parts[1]
        }
    }

    // MARK: WKNavigationDelegate

    func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        guard let url = navigationAction.request.url else {
            decisionHandler(.allow)
            return
        }
        if let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https" {
            let host = url.host ?? ""
            if host == "127.0.0.1" || host == "localhost" || host == "::1" || host == "0:0:0:0:0:0:0:1" {
                decisionHandler(.allow)
            } else {
                NSWorkspace.shared.open(url)
                decisionHandler(.cancel)
            }
            return
        }
        if url.absoluteString == "about:blank" {
            decisionHandler(.allow)
        } else {
            NSWorkspace.shared.open(url)
            decisionHandler(.cancel)
        }
    }

    func webView(_ webView: WKWebView, decidePolicyFor navigationResponse: WKNavigationResponse, decisionHandler: @escaping (WKNavigationResponsePolicy) -> Void) {
        if let http = navigationResponse.response as? HTTPURLResponse,
           let disposition = http.value(forHTTPHeaderField: "Content-Disposition"),
           disposition.lowercased().contains("attachment") {
            decisionHandler(.download)
            return
        }
        decisionHandler(.allow)
    }

    func webView(_ webView: WKWebView, navigationAction: WKNavigationAction, didBecome download: WKDownload) {
        adoptDownload(download)
    }

    func webView(_ webView: WKWebView, navigationResponse: WKNavigationResponse, didBecome download: WKDownload) {
        adoptDownload(download)
    }

    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        showLoadingOverlay()
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        hideLoadingOverlay()
        reportDelegate?.reportViewDidChangeNavigation(self, url: webView.url, title: webView.title)
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        hideLoadingOverlay()
        reportDelegate?.reportView(self, didFailToLoad: error)
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        hideLoadingOverlay()
        reportDelegate?.reportView(self, didFailToLoad: error)
    }

    // MARK: WKUIDelegate

    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for navigationAction: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
        guard let url = navigationAction.request.url else { return nil }
        if let host = url.host, host == "127.0.0.1" || host == "localhost" || host == "::1" {
            return reportDelegate?.reportView(self, openInNewWindow: url)
        }
        NSWorkspace.shared.open(url)
        return nil
    }

    func webView(_ webView: WKWebView, runOpenPanelWith parameters: WKOpenPanelParameters, initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping ([URL]?) -> Void) {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = parameters.allowsMultipleSelection
        panel.canChooseDirectories = parameters.allowsDirectories
        panel.canChooseFiles = true
        if let window = view.window {
            panel.beginSheetModal(for: window) { response in
                completionHandler(response == .OK ? panel.urls : nil)
            }
        } else {
            completionHandler(panel.runModal() == .OK ? panel.urls : nil)
        }
    }

    // MARK: WKDownloadDelegate

    private func adoptDownload(_ download: WKDownload) {
        download.delegate = self
        downloads[ObjectIdentifier(download)] = download
    }

    func download(_ download: WKDownload, decideDestinationUsing response: URLResponse, suggestedFilename: String, completionHandler: @escaping (URL?) -> Void) {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = sanitizeFilename(suggestedFilename)
        panel.canCreateDirectories = true
        let completionOnce: (URL?) -> Void = { [weak self] url in
            if let url = url {
                self?.downloadTargets[ObjectIdentifier(download)] = url
            }
            completionHandler(url)
        }

        if let window = view.window {
            panel.beginSheetModal(for: window) { result in
                completionOnce(result == .OK ? panel.url : nil)
            }
        } else {
            completionOnce(panel.runModal() == .OK ? panel.url : nil)
        }
    }

    func downloadDidFinish(_ download: WKDownload) {
        let key = ObjectIdentifier(download)
        downloads.removeValue(forKey: key)
        let target = downloadTargets.removeValue(forKey: key)
        if let target = target {
            showToast(L10n.t("exportSuccess"))
            NSWorkspace.shared.activateFileViewerSelecting([target])
        }
    }

    func download(_ download: WKDownload, didFailWithError error: Error, resumeData: Data?) {
        let key = ObjectIdentifier(download)
        downloads.removeValue(forKey: key)
        downloadTargets.removeValue(forKey: key)
        let nsError = error as NSError
        if nsError.domain == NSURLErrorDomain && nsError.code == NSUserCancelledError { return }
        let alert = NSAlert()
        alert.messageText = L10n.t("exportFailed")
        alert.informativeText = error.localizedDescription
        alert.runModal()
    }

    private func sanitizeFilename(_ name: String) -> String {
        let cleaned = name.replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: ":", with: "_")
        return cleaned.isEmpty ? "report.html" : cleaned
    }
}
