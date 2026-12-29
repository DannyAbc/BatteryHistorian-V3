// Copyright 2026 CXL
// SPDX-License-Identifier: Apache-2.0
import Foundation
import AppKit

private var bhv3ManagedPGID: pid_t = 0

private func bhv3SignalCleanup(_ signalNumber: Int32) {
    let pgid = bhv3ManagedPGID
    if pgid > 0 { kill(-pgid, SIGKILL) }
    _exit(128 + signalNumber)
}

protocol ServerManagerDelegate: AnyObject {
    func serverManagerDidBecomeReady(_ manager: ServerManager)
    func serverManager(_ manager: ServerManager, didFailWithMessage message: String)
    func serverManager(_ manager: ServerManager, didExitUnexpectedly code: Int32)
}

final class ServerManager: NSObject {
    weak var delegate: ServerManagerDelegate?

    private(set) var baseURL: URL?
    private(set) var token: String?
    private(set) var isReady = false
    private(set) var isRunning = false

    let supportURL: URL
    let reportsURL: URL
    let logURL: URL

    private var process: Process?
    private var stdoutPipe: Pipe?
    private var stderrPipe: Pipe?
    private var logHandle: FileHandle?
    private let ioQueue = DispatchQueue(label: "io.github.dannyabc.bhv3.server-io")
    private var capturedText = ""
    private var foundLaunchURL = false
    private var readinessDeadline = Date.distantPast
    private var isStopping = false
    private var managedGroupID: pid_t?
    private var hasNotifiedFailure = false

    private lazy var session: URLSession = {
        let cfg = URLSessionConfiguration.default
        cfg.timeoutIntervalForRequest = 180
        cfg.timeoutIntervalForResource = 1800
        cfg.requestCachePolicy = .reloadIgnoringLocalCacheData
        return URLSession(configuration: cfg)
    }()

    init(supportDirectory: URL? = nil, reportsDirectory: URL? = nil, logDirectory: URL? = nil) {
        let fm = FileManager.default
        let base = fm.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
        let support = supportDirectory ?? base.appendingPathComponent("BH-V3", isDirectory: true)
        supportURL = support
        reportsURL = reportsDirectory ?? support.appendingPathComponent("reports", isDirectory: true)

        let logsBase = fm.urls(for: .libraryDirectory, in: .userDomainMask).first!
            .appendingPathComponent("Logs", isDirectory: true)
        let logsDir = logDirectory ?? logsBase.appendingPathComponent("BH-V3", isDirectory: true)
        logURL = logsDir.appendingPathComponent("serve.log")
        super.init()

        try? fm.createDirectory(at: supportURL, withIntermediateDirectories: true)
        try? fm.createDirectory(at: reportsURL, withIntermediateDirectories: true)
        try? fm.createDirectory(at: logsDir, withIntermediateDirectories: true)
        signal(SIGTERM, bhv3SignalCleanup)
        signal(SIGINT, bhv3SignalCleanup)
    }

    func start() {
        guard !isRunning else { return }
        isStopping = false
        hasNotifiedFailure = false
        foundLaunchURL = false
        isReady = false
        capturedText = ""

        guard let bhURL = locateBackendBinary() else {
            notifyFailure("找不到内置 bhistorian 程序，请检查 BH-V3.app 是否完整。")
            return
        }

        ioQueue.sync {
            FileManager.default.createFile(atPath: logURL.path, contents: nil)
            logHandle = try? FileHandle(forWritingTo: logURL)
            _ = try? logHandle?.seekToEnd()
        }

        let proc = Process()
        proc.executableURL = bhURL
        proc.arguments = [
            "serve",
            "--port", "0",
            "--bind", "127.0.0.1",
            "--no-open",
            "--out-dir", reportsURL.path,
            "--max-upload-mb", "8192",
            "--max-uncompressed-mb", "8192"
        ]
        proc.currentDirectoryURL = supportURL

        var env = ProcessInfo.processInfo.environment
        let rustDir = bhURL.deletingLastPathComponent()
        let vendorInBundle = rustDir.appendingPathComponent("bh-vendor-convert")
        if FileManager.default.isExecutableFile(atPath: vendorInBundle.path) {
            env["BH_VENDOR_CONVERT"] = vendorInBundle.path
        }
        if (env["PATH"] ?? "").isEmpty {
            env["PATH"] = "/usr/bin:/bin:/usr/sbin:/sbin"
        }
        proc.environment = env

        let outPipe = Pipe()
        let errPipe = Pipe()
        proc.standardOutput = outPipe
        proc.standardError = errPipe
        stdoutPipe = outPipe
        stderrPipe = errPipe

        outPipe.fileHandleForReading.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            if data.isEmpty {
                handle.readabilityHandler = nil
                return
            }
            self?.consume(data, isStderr: false)
        }
        errPipe.fileHandleForReading.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            if data.isEmpty {
                handle.readabilityHandler = nil
                return
            }
            self?.consume(data, isStderr: true)
        }

        proc.terminationHandler = { [weak self] finished in
            let status = finished.terminationStatus
            DispatchQueue.main.async {
                self?.handleTermination(process: finished, exitCode: status)
            }
        }

        do {
            try proc.run()
            process = proc
            isRunning = true
            let pid = proc.processIdentifier
            if setpgid(pid, pid) == 0 {
                managedGroupID = pid
                bhv3ManagedPGID = pid
            } else {
                managedGroupID = nil
                bhv3ManagedPGID = pid
            }
            readinessDeadline = Date().addingTimeInterval(30)
            scheduleHealthCheck()
        } catch {
            ioQueue.sync { closeLogHandleLocked() }
            notifyFailure("无法启动本地分析服务：\(error.localizedDescription)")
        }
    }

    func stop() {
        isStopping = true
        isReady = false
        let target = process
        guard let proc = target, proc.isRunning else { return }

        let pgid = managedGroupID
        let pid = proc.processIdentifier
        if let pgid = pgid {
            kill(-pgid, SIGTERM)
        } else {
            proc.terminate()
        }

        DispatchQueue.global().asyncAfter(deadline: .now() + 1.5) { [weak self] in
            guard let self = self else { return }
            let stillRunning = proc.isRunning
            if stillRunning {
                if let pgid = self.managedGroupID {
                    kill(-pgid, SIGKILL)
                } else {
                    kill(pid, SIGKILL)
                }
                if proc.isRunning { proc.terminate() }
            }
        }
    }

    func restart() {
        stop()
        waitForExitThenStart(attempt: 0)
    }

    func startJob(
        mainURL: URL,
        vendor: Bool,
        traceURL: URL?,
        traceDevice: String?,
        progress: @escaping (String) -> Void,
        completion: @escaping (Result<String, Error>) -> Void
    ) {
        progress(L10n.t("uploadingMain"))
        uploadFile(mainURL) { [weak self] result in
            guard let self = self else { return }
            switch result {
            case .failure(let error):
                completion(.failure(error))
            case .success(let mainUploadID):
                let createJob: (String?) -> Void = { traceUploadID in
                    progress(L10n.t("creatingJob"))
                    self.createJob(mainUpload: mainUploadID, vendor: vendor, traceUpload: traceUploadID, traceDevice: traceDevice) { jobResult in
                        switch jobResult {
                        case .success(let jobID):
                            completion(.success(jobID))
                        case .failure(let error):
                            completion(.failure(error))
                        }
                    }
                }

                if let traceURL = traceURL {
                    DispatchQueue.main.async { progress(L10n.t("uploadingTrace")) }
                    self.uploadFile(traceURL) { traceResult in
                        switch traceResult {
                        case .success(let id):
                            createJob(id)
                        case .failure(let error):
                            completion(.failure(error))
                        }
                    }
                } else {
                    createJob(nil)
                }
            }
        }
    }

    func fetchJobList(completion: @escaping ([JobItem]?) -> Void) {
        guard let url = endpointURL(path: "api/jobs"), let token = token, isReady else {
            completion(nil)
            return
        }
        var request = URLRequest(url: url)
        request.setValue(token, forHTTPHeaderField: "X-BH-Token")
        session.dataTask(with: request) { data, response, _ in
            let items: [JobItem]?
            if let data = data,
               (response as? HTTPURLResponse)?.statusCode == 200,
               let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
               let list = json["jobs"] as? [[String: Any]] {
                items = list.compactMap { JobItem.fromAPI($0) }
            } else {
                items = nil
            }
            DispatchQueue.main.async { completion(items) }
        }.resume()
    }

    func deleteJob(jobID: String, completion: @escaping (Result<Void, Error>) -> Void) {
        guard let base = baseURL, let token = token, isReady else {
            completion(.failure(AppFailure(message: L10n.t("serverStopped"))))
            return
        }
        let url = base.appendingPathComponent("api").appendingPathComponent("jobs").appendingPathComponent(jobID)
        var request = URLRequest(url: url)
        request.httpMethod = "DELETE"
        request.setValue(token, forHTTPHeaderField: "X-BH-Token")
        session.dataTask(with: request) { data, response, error in
            let result: Result<Void, Error>
            if let error = error {
                result = .failure(error)
            } else {
                let status = (response as? HTTPURLResponse)?.statusCode ?? 0
                let json = (try? JSONSerialization.jsonObject(with: data ?? Data())) as? [String: Any]
                if (200..<300).contains(status), json?["status"] as? String == "deleted" {
                    result = .success(())
                } else {
                    let message = (json?["error"] as? String).flatMap { $0.isEmpty ? nil : $0 } ?? "HTTP \(status)"
                    result = .failure(AppFailure(message: message))
                }
            }
            DispatchQueue.main.async { completion(result) }
        }.resume()
    }

    func reportURL(jobID: String, path: String? = nil) -> URL? {
        guard let base = baseURL, let token = token else { return nil }
        let rel = (path ?? "/cases/\(jobID)/report.html").trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        var components = URLComponents(url: base.appendingPathComponent(rel), resolvingAgainstBaseURL: false)
        var items = components?.queryItems ?? []
        items.append(URLQueryItem(name: "t", value: token))
        components?.queryItems = items
        return components?.url
    }

    // MARK: - Private

    private func locateBackendBinary() -> URL? {
        if let custom = ProcessInfo.processInfo.environment["BHISTORIAN_BIN"], !custom.isEmpty {
            let url = URL(fileURLWithPath: custom)
            if FileManager.default.isExecutableFile(atPath: url.path) { return url }
        }
        if let exe = Bundle.main.executableURL {
            let sibling = exe.deletingLastPathComponent().appendingPathComponent("bhistorian")
            if FileManager.default.isExecutableFile(atPath: sibling.path) { return sibling }
        }
        return nil
    }

    private func consume(_ data: Data, isStderr: Bool) {
        ioQueue.async { [weak self] in
            guard let self = self else { return }
            try? self.logHandle?.write(contentsOf: data)
            if isStderr, !self.foundLaunchURL, let text = String(data: data, encoding: .utf8) {
                self.capturedText.append(text)
                if self.capturedText.count > 262_144 {
                    self.capturedText = String(self.capturedText.suffix(131_072))
                }
                self.extractLaunchURLIfNeeded()
            }
        }
    }

    private func extractLaunchURLIfNeeded() {
        let pattern = "http://127\\.0\\.0\\.1:[0-9]+/\\?t=[0-9a-f]{32}"
        guard let regex = try? NSRegularExpression(pattern: pattern) else { return }
        let range = NSRange(capturedText.startIndex..<capturedText.endIndex, in: capturedText)
        guard let match = regex.firstMatch(in: capturedText, range: range),
              let swiftRange = Range(match.range, in: capturedText) else { return }
        let full = String(capturedText[swiftRange])
        guard let comps = URLComponents(string: full),
              let host = comps.host,
              let port = comps.port,
              let tokenValue = comps.queryItems?.first(where: { $0.name == "t" })?.value else { return }

        foundLaunchURL = true
        let rootURL = URL(string: "\(comps.scheme ?? "http")://\(host):\(port)")!
        DispatchQueue.main.async { [weak self] in
            guard let self = self, self.isRunning, !self.isStopping else { return }
            self.baseURL = rootURL
            self.token = tokenValue
            self.pollHealthIfNeeded()
        }
    }

    private func scheduleHealthCheck() {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { [weak self] in
            guard let self = self, self.isRunning, !self.isStopping else { return }
            self.pollHealthIfNeeded()
        }
    }

    private func pollHealthIfNeeded() {
        guard !isReady, let baseURL = baseURL, isRunning, !isStopping else {
            if isRunning, !isStopping, baseURL == nil {
                scheduleHealthCheck()
            }
            return
        }
        if Date() > readinessDeadline {
            notifyFailure("本地分析服务启动超时。详情见日志：\(logURL.path)")
            stop()
            return
        }
        let health = baseURL.appendingPathComponent("api").appendingPathComponent("health")
        var request = URLRequest(url: health)
        request.timeoutInterval = 2
        session.dataTask(with: request) { [weak self] data, response, _ in
            let ok = (response as? HTTPURLResponse)?.statusCode == 200 &&
                ((try? JSONSerialization.jsonObject(with: data ?? Data())) as? [String: Any])?["ok"] as? Bool == true
            DispatchQueue.main.async {
                guard let self = self, self.isRunning, !self.isStopping, !self.isReady else { return }
                if ok {
                    self.isReady = true
                    self.delegate?.serverManagerDidBecomeReady(self)
                } else {
                    self.scheduleHealthCheck()
                }
            }
        }.resume()
    }

    private func waitForExitThenStart(attempt: Int) {
        if process == nil || !isRunning || attempt >= 20 {
            process = nil
            start()
        } else {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) { [weak self] in
                self?.waitForExitThenStart(attempt: attempt + 1)
            }
        }
    }

    private func handleTermination(process finished: Process, exitCode: Int32) {
        guard self.process === finished else { return }
        let wasIntentional = isStopping
        let wasReady = isReady
        isRunning = false
        isReady = false
        self.process = nil
        stdoutPipe?.fileHandleForReading.readabilityHandler = nil
        stderrPipe?.fileHandleForReading.readabilityHandler = nil
        stdoutPipe = nil
        stderrPipe = nil
        managedGroupID = nil
        bhv3ManagedPGID = 0
        ioQueue.sync { closeLogHandleLocked() }

        if !wasIntentional {
            if !wasReady {
                notifyFailure("本地分析服务异常退出（代码 \(exitCode)）。详情见日志：\(logURL.path)")
            } else {
                delegate?.serverManager(self, didExitUnexpectedly: exitCode)
            }
        }
    }

    private func closeLogHandleLocked() {
        try? logHandle?.close()
        logHandle = nil
    }

    private func notifyFailure(_ message: String) {
        DispatchQueue.main.async {
            guard !self.hasNotifiedFailure else { return }
            self.hasNotifiedFailure = true
            self.delegate?.serverManager(self, didFailWithMessage: message)
        }
    }

    private func endpointURL(path: String) -> URL? {
        guard let base = baseURL else { return nil }
        return base.appendingPathComponent(path)
    }

    private func uploadFile(_ fileURL: URL, completion: @escaping (Result<String, Error>) -> Void) {
        guard let base = baseURL, let token = token, isReady else {
            completion(.failure(AppFailure(message: L10n.t("serverStopped"))))
            return
        }
        guard let size = (try? FileManager.default.attributesOfItem(atPath: fileURL.path))?[.size] as? NSNumber else {
            completion(.failure(AppFailure(message: L10n.t("errorFileUnreadable"))))
            return
        }
        if size.uint64Value == 0 {
            completion(.failure(AppFailure(message: L10n.t("errorFileUnreadable"))))
            return
        }
        if size.uint64Value > 8192 * 1024 * 1024 {
            completion(.failure(AppFailure(message: L10n.t("errorFileTooLarge"))))
            return
        }

        var components = URLComponents(url: base.appendingPathComponent("api").appendingPathComponent("uploads"), resolvingAgainstBaseURL: false)
        components?.queryItems = [URLQueryItem(name: "name", value: fileURL.lastPathComponent)]
        guard let url = components?.url else { return }
        var request = URLRequest(url: url)
        request.httpMethod = "POST"
        request.setValue(token, forHTTPHeaderField: "X-BH-Token")
        request.setValue("application/octet-stream", forHTTPHeaderField: "Content-Type")

        session.uploadTask(with: request, fromFile: fileURL) { [weak self] data, response, error in
            let result: Result<String, Error>
            if let error = error {
                result = .failure(error)
            } else {
                result = self?.decodeJSONResponse(data: data, response: response, key: "upload_id") ?? .failure(AppFailure(message: "Upload failed"))
            }
            DispatchQueue.main.async { completion(result) }
        }.resume()
    }

    private func createJob(mainUpload: String, vendor: Bool, traceUpload: String?, traceDevice: String?, completion: @escaping (Result<String, Error>) -> Void) {
        guard let url = endpointURL(path: "api/jobs"), let token = token else {
            completion(.failure(AppFailure(message: L10n.t("serverStopped"))))
            return
        }
        var body: [String: Any] = ["main_upload": mainUpload, "vendor": vendor]
        if let traceUpload = traceUpload { body["kt_upload"] = traceUpload }
        if let traceDevice = traceDevice { body["kdev"] = traceDevice }

        var request = URLRequest(url: url)
        request.httpMethod = "POST"
        request.setValue(token, forHTTPHeaderField: "X-BH-Token")
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = try? JSONSerialization.data(withJSONObject: body)

        session.dataTask(with: request) { [weak self] data, response, error in
            let result: Result<String, Error>
            if let error = error {
                result = .failure(error)
            } else {
                result = self?.decodeJSONResponse(data: data, response: response, key: "job_id") ?? .failure(AppFailure(message: "Request failed"))
            }
            DispatchQueue.main.async { completion(result) }
        }.resume()
    }

    private func decodeJSONResponse(data: Data?, response: URLResponse?, key: String) -> Result<String, Error> {
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        let json = (try? JSONSerialization.jsonObject(with: data ?? Data())) as? [String: Any]
        if (200..<300).contains(status), let value = json?[key] as? String {
            return .success(value)
        }
        if status == 409 {
            return .failure(AppFailure(message: L10n.t("busyServer409")))
        }
        let serverMessage = (json?["error"] as? String).flatMap { $0.isEmpty ? nil : $0 }
        return .failure(AppFailure(message: serverMessage ?? "HTTP \(status)"))
    }
}
