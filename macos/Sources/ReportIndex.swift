// Copyright 2026 CXL
// SPDX-License-Identifier: Apache-2.0
import CryptoKit
import Foundation

func sha256Hex(of fileURL: URL) -> String? {
    guard let handle = try? FileHandle(forReadingFrom: fileURL) else { return nil }
    defer { try? handle.close() }

    var hasher = SHA256()
    do {
        while let chunk = try handle.read(upToCount: 1024 * 1024), !chunk.isEmpty {
            hasher.update(data: chunk)
        }
    } catch {
        return nil
    }
    return hasher.finalize().map { String(format: "%02x", $0) }.joined()
}

func jobIDTimestampMillis(_ id: String) -> TimeInterval {
    let parts = id.split(separator: "-")
    if parts.count >= 2, let ms = TimeInterval(parts[1]) { return ms }
    return 0
}

private func mainInputFile(inJobDir jobDir: URL) -> URL? {
    let inputDir = jobDir.appendingPathComponent("input", isDirectory: true)
    guard let files = try? FileManager.default.contentsOfDirectory(at: inputDir, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles]) else {
        return nil
    }
    let prefixes = ["pm_input", "kt_input", "snap_"]
    let candidates = files.filter { candidate in
        var isDir: ObjCBool = false
        guard FileManager.default.fileExists(atPath: candidate.path, isDirectory: &isDir), !isDir.boolValue else { return false }
        let name = candidate.lastPathComponent
        return !prefixes.contains(where: { name.hasPrefix($0) })
    }.sorted { $0.lastPathComponent < $1.lastPathComponent }
    return candidates.first
}

func findCompletedReportsBySHA256(reportsRoot: URL, matching targetHash: String, cache: inout [String: String]) -> [JobItem] {
    let fm = FileManager.default
    guard let entries = try? fm.contentsOfDirectory(at: reportsRoot, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles]) else {
        return []
    }

    let jobDirs = entries.filter { url in
        guard url.lastPathComponent.hasPrefix("job-") else { return false }
        var isDir: ObjCBool = false
        return fm.fileExists(atPath: url.path, isDirectory: &isDir) && isDir.boolValue
    }
    let currentIDs = Set(jobDirs.map { $0.lastPathComponent })
    cache = cache.filter { currentIDs.contains($0.key) }

    var matches: [JobItem] = []
    for dir in jobDirs {
        guard let item = JobItem.fromDisk(jobDir: dir), item.status == "done", item.reportPath != nil else {
            continue
        }
        let hash: String?
        if let cached = cache[item.id] {
            hash = cached
        } else if let inputFile = mainInputFile(inJobDir: dir), let computed = sha256Hex(of: inputFile) {
            cache[item.id] = computed
            hash = computed
        } else {
            hash = nil
        }
        if hash == targetHash {
            matches.append(item)
        }
    }
    return matches.sorted { jobIDTimestampMillis($0.id) > jobIDTimestampMillis($1.id) }
}
