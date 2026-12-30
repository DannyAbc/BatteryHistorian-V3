// Copyright 2026 CXL
// SPDX-License-Identifier: Apache-2.0
import AppKit
import UniformTypeIdentifiers

private final class DropZoneView: NSView {
    var onDrop: (([URL]) -> Void)?
    var isHighlighted: Bool = false { didSet { needsDisplay = true } }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        registerForDraggedTypes([.fileURL])
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 1, dy: 1), xRadius: 14, yRadius: 14)
        if isHighlighted {
            NSColor.controlAccentColor.withAlphaComponent(0.10).setFill()
        } else {
            NSColor.controlBackgroundColor.setFill()
        }
        path.fill()
        (isHighlighted ? NSColor.controlAccentColor : NSColor.separatorColor).setStroke()
        path.lineWidth = isHighlighted ? 2 : 1
        let dashes: [CGFloat] = [7, 5]
        path.setLineDash(dashes, count: dashes.count, phase: 0)
        path.stroke()
    }

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        isHighlighted = true
        return .copy
    }

    override func draggingExited(_ sender: NSDraggingInfo?) {
        isHighlighted = false
    }

    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        isHighlighted = false
        guard let urls = sender.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL], !urls.isEmpty else {
            return false
        }
        onDrop?(urls)
        return true
    }
}

private final class UpcomingBadgeView: NSView {
    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layer?.cornerRadius = 5
        layer?.backgroundColor = NSColor.controlAccentColor.withAlphaComponent(0.14).cgColor

        let label = NSTextField(labelWithString: L10n.t("upcomingBadge"))
        label.font = NSFont.systemFont(ofSize: 10.5, weight: .semibold)
        label.textColor = .controlAccentColor
        label.translatesAutoresizingMaskIntoConstraints = false
        addSubview(label)
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 7),
            label.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -7),
            label.topAnchor.constraint(equalTo: topAnchor, constant: 2),
            label.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -2)
        ])
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
}

final class HomeViewController: NSViewController {
    var onStart: ((URL) -> Void)?

    private let fileSizeMaxBytes: UInt64 = 8192 * 1024 * 1024
    private(set) var selectedURL: URL?
    private var isCheckingDuplicate = false

    private let dropZone = DropZoneView()
    private let selectedBox = NSVisualEffectView()
    private let selectedNameLabel = NSTextField(labelWithString: "")
    private let selectedSizeLabel = NSTextField(labelWithString: "")
    private let startButton = NSButton(title: L10n.t("startAnalysis"), target: nil, action: nil)
    private let vendorCheckbox = NSButton(checkboxWithTitle: L10n.t("vendorToggle"), target: nil, action: nil)
    private let errorLabel = NSTextField(labelWithString: "")

    var vendorEnabled: Bool {
        vendorCheckbox.state == .on
    }

    override func loadView() {
        view = NSView()
        buildLayout()
        refreshSelectionUI()
    }

    func setMainFile(_ url: URL) {
        selectedURL = url
        setError(nil)
        refreshSelectionUI()
        view.layoutSubtreeIfNeeded()
    }

    func setCheckingDuplicate(_ checking: Bool) {
        isCheckingDuplicate = checking
        if isViewLoaded {
            startButton.title = checking ? L10n.t("checkingDuplicate") : L10n.t("startAnalysis")
            refreshSelectionUI()
        }
    }

    private func buildLayout() {
        let scrollView = NSScrollView()
        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.hasVerticalScroller = true
        scrollView.drawsBackground = false
        scrollView.borderType = .noBorder
        view.addSubview(scrollView)

        let documentView = NSView()
        scrollView.documentView = documentView
        documentView.translatesAutoresizingMaskIntoConstraints = false

        NSLayoutConstraint.activate([
            scrollView.topAnchor.constraint(equalTo: view.topAnchor),
            scrollView.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            scrollView.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            scrollView.bottomAnchor.constraint(equalTo: view.bottomAnchor),

            documentView.topAnchor.constraint(equalTo: scrollView.contentView.topAnchor),
            documentView.widthAnchor.constraint(equalTo: scrollView.contentView.widthAnchor),
            documentView.bottomAnchor.constraint(equalTo: scrollView.contentView.bottomAnchor).withPriority(.defaultLow),
            documentView.heightAnchor.constraint(greaterThanOrEqualTo: scrollView.contentView.heightAnchor)
        ])

        let stack = NSStackView()
        stack.translatesAutoresizingMaskIntoConstraints = false
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 14
        documentView.addSubview(stack)

        NSLayoutConstraint.activate([
            stack.centerXAnchor.constraint(equalTo: documentView.centerXAnchor),
            stack.topAnchor.constraint(greaterThanOrEqualTo: documentView.topAnchor, constant: 28),
            stack.bottomAnchor.constraint(lessThanOrEqualTo: documentView.bottomAnchor, constant: -24),
            stack.centerYAnchor.constraint(equalTo: documentView.centerYAnchor).withPriority(.init(250)),
            stack.widthAnchor.constraint(lessThanOrEqualToConstant: 680),
            stack.widthAnchor.constraint(equalTo: documentView.widthAnchor, constant: -96).withPriority(.defaultHigh)
        ])

        let headerStack = NSStackView()
        headerStack.orientation = .vertical
        headerStack.alignment = .leading
        headerStack.spacing = 5
        let title = NSTextField(labelWithString: L10n.t("appName"))
        title.font = NSFont.systemFont(ofSize: 28, weight: .semibold)
        title.textColor = .labelColor
        let subtitle = NSTextField(labelWithString: L10n.t("appSubtitle"))
        subtitle.font = NSFont.systemFont(ofSize: 14)
        subtitle.textColor = .secondaryLabelColor
        headerStack.addArrangedSubview(title)
        headerStack.addArrangedSubview(subtitle)
        stack.addArrangedSubview(headerStack)

        buildDropZone()
        stack.addArrangedSubview(dropZone)
        dropZone.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        dropZone.heightAnchor.constraint(equalToConstant: 204).isActive = true

        buildSelectedBox()
        stack.addArrangedSubview(selectedBox)
        selectedBox.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true

        let optionsCard = buildOptionsCard()
        stack.addArrangedSubview(optionsCard)
        optionsCard.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true

        let bottomRow = NSStackView()
        bottomRow.orientation = .horizontal
        bottomRow.spacing = 14
        bottomRow.alignment = .centerY

        startButton.target = self
        startButton.action = #selector(startClicked)
        startButton.bezelStyle = .rounded
        startButton.keyEquivalent = "\r"
        startButton.font = NSFont.systemFont(ofSize: 14, weight: .semibold)
        startButton.bezelColor = .controlAccentColor
        startButton.heightAnchor.constraint(equalToConstant: 36).isActive = true
        startButton.widthAnchor.constraint(greaterThanOrEqualToConstant: 112).isActive = true
        bottomRow.addArrangedSubview(startButton)

        errorLabel.font = NSFont.systemFont(ofSize: 12.5)
        errorLabel.textColor = .systemRed
        errorLabel.lineBreakMode = .byWordWrapping
        errorLabel.maximumNumberOfLines = 3
        errorLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        bottomRow.addArrangedSubview(errorLabel)

        stack.addArrangedSubview(bottomRow)
        bottomRow.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true

        let privacy = NSTextField(labelWithString: L10n.t("privacyNote"))
        privacy.font = NSFont.systemFont(ofSize: 11.5)
        privacy.textColor = .tertiaryLabelColor
        stack.addArrangedSubview(privacy)

        dropZone.onDrop = { [weak self] urls in
            guard let url = urls.first else { return }
            self?.selectMainCandidate(url)
        }
    }

    private func buildDropZone() {
        let iconView = NSImageView()
        iconView.image = symbolImage("tray.and.arrow.down", fallback: "doc", pointSize: 38, weight: .light)
        iconView.contentTintColor = .controlAccentColor

        let dropTitle = NSTextField(labelWithString: L10n.t("dropTitle"))
        dropTitle.font = NSFont.systemFont(ofSize: 17, weight: .semibold)
        dropTitle.textColor = .labelColor

        let dropSub = NSTextField(labelWithString: L10n.t("dropSubtitle"))
        dropSub.font = NSFont.systemFont(ofSize: 12.5)
        dropSub.textColor = .secondaryLabelColor

        let pickButton = NSButton(title: L10n.t("pickFile"), target: self, action: #selector(pickMainFile))
        pickButton.bezelStyle = .rounded
        pickButton.controlSize = .large

        let inner = NSStackView(views: [iconView, dropTitle, dropSub, pickButton])
        inner.translatesAutoresizingMaskIntoConstraints = false
        inner.orientation = .vertical
        inner.alignment = .centerX
        inner.spacing = 9
        dropZone.addSubview(inner)
        NSLayoutConstraint.activate([
            inner.centerXAnchor.constraint(equalTo: dropZone.centerXAnchor),
            inner.centerYAnchor.constraint(equalTo: dropZone.centerYAnchor)
        ])
    }

    private func buildSelectedBox() {
        selectedBox.material = .contentBackground
        selectedBox.blendingMode = .withinWindow
        selectedBox.state = .active
        selectedBox.wantsLayer = true
        selectedBox.layer?.cornerRadius = 10
        selectedBox.layer?.borderWidth = 1
        selectedBox.layer?.borderColor = NSColor.separatorColor.cgColor

        let icon = NSImageView()
        icon.image = symbolImage("doc.text", pointSize: 22)
        icon.contentTintColor = .secondaryLabelColor

        selectedNameLabel.font = NSFont.systemFont(ofSize: 13.5, weight: .medium)
        selectedNameLabel.lineBreakMode = .byTruncatingMiddle
        selectedSizeLabel.font = NSFont.systemFont(ofSize: 11.5)
        selectedSizeLabel.textColor = .secondaryLabelColor

        let textStack = NSStackView(views: [selectedNameLabel, selectedSizeLabel])
        textStack.orientation = .vertical
        textStack.alignment = .leading
        textStack.spacing = 2

        let changeButton = NSButton(title: L10n.t("change"), target: self, action: #selector(pickMainFile))
        changeButton.bezelStyle = .rounded
        changeButton.controlSize = .small

        let removeButton = NSButton(title: L10n.t("remove"), target: self, action: #selector(clearSelection))
        removeButton.bezelStyle = .rounded
        removeButton.controlSize = .small

        let row = NSStackView(views: [icon, textStack, changeButton, removeButton])
        row.translatesAutoresizingMaskIntoConstraints = false
        row.orientation = .horizontal
        row.alignment = .centerY
        row.spacing = 12
        row.setCustomSpacing(16, after: textStack)
        selectedBox.addSubview(row)
        NSLayoutConstraint.activate([
            row.leadingAnchor.constraint(equalTo: selectedBox.leadingAnchor, constant: 14),
            row.trailingAnchor.constraint(equalTo: selectedBox.trailingAnchor, constant: -14),
            row.topAnchor.constraint(equalTo: selectedBox.topAnchor, constant: 10),
            row.bottomAnchor.constraint(equalTo: selectedBox.bottomAnchor, constant: -10)
        ])
    }

    private func buildOptionsCard() -> NSView {
        vendorCheckbox.state = .on
        let vendorRow = makeUpcomingRow(hint: L10n.t("vendorHint"), control: vendorCheckbox)
        let traceRow = makeUpcomingRow(title: L10n.t("traceToggle"), hint: L10n.t("traceUpcomingHint"))
        let sep = NSBox()
        sep.boxType = .separator

        let outerStack = NSStackView(views: [vendorRow, sep, traceRow])
        outerStack.translatesAutoresizingMaskIntoConstraints = false
        outerStack.orientation = .vertical
        outerStack.alignment = .leading
        outerStack.spacing = 12
        vendorRow.widthAnchor.constraint(equalTo: outerStack.widthAnchor).isActive = true
        traceRow.widthAnchor.constraint(equalTo: outerStack.widthAnchor).isActive = true
        sep.widthAnchor.constraint(equalTo: outerStack.widthAnchor).isActive = true

        let card = NSVisualEffectView()
        card.material = .contentBackground
        card.blendingMode = .withinWindow
        card.state = .active
        card.wantsLayer = true
        card.layer?.cornerRadius = 12
        card.layer?.borderWidth = 1
        card.layer?.borderColor = NSColor.separatorColor.cgColor

        card.addSubview(outerStack)
        NSLayoutConstraint.activate([
            outerStack.leadingAnchor.constraint(equalTo: card.leadingAnchor, constant: 18),
            outerStack.trailingAnchor.constraint(equalTo: card.trailingAnchor, constant: -18),
            outerStack.topAnchor.constraint(equalTo: card.topAnchor, constant: 16),
            outerStack.bottomAnchor.constraint(equalTo: card.bottomAnchor, constant: -14)
        ])
        return card
    }

    private func makeUpcomingRow(title: String? = nil, hint: String, control: NSButton? = nil) -> NSView {
        let row = NSView()
        let checkbox = control ?? NSButton(checkboxWithTitle: title ?? "", target: nil, action: nil)
        if control == nil {
            checkbox.isEnabled = false
            checkbox.state = .off
        }
        checkbox.font = NSFont.systemFont(ofSize: 13, weight: .medium)

        var topViews: [NSView] = [checkbox]
        if control == nil { topViews.append(UpcomingBadgeView()) }
        let topLine = NSStackView(views: topViews)
        topLine.orientation = .horizontal
        topLine.alignment = .centerY
        topLine.spacing = 8

        let hintLabel = NSTextField(labelWithString: hint)
        hintLabel.font = NSFont.systemFont(ofSize: 11.5)
        hintLabel.textColor = .secondaryLabelColor
        hintLabel.lineBreakMode = .byWordWrapping
        hintLabel.maximumNumberOfLines = 2

        topLine.translatesAutoresizingMaskIntoConstraints = false
        hintLabel.translatesAutoresizingMaskIntoConstraints = false
        row.addSubview(topLine)
        row.addSubview(hintLabel)
        NSLayoutConstraint.activate([
            topLine.leadingAnchor.constraint(equalTo: row.leadingAnchor),
            topLine.topAnchor.constraint(equalTo: row.topAnchor),

            hintLabel.leadingAnchor.constraint(equalTo: row.leadingAnchor, constant: 22),
            hintLabel.trailingAnchor.constraint(lessThanOrEqualTo: row.trailingAnchor),
            hintLabel.topAnchor.constraint(equalTo: topLine.bottomAnchor, constant: 4),
            hintLabel.bottomAnchor.constraint(equalTo: row.bottomAnchor, constant: -2)
        ])
        return row
    }

    private func selectMainCandidate(_ url: URL) {
        setError(nil)
        let ext = url.pathExtension.lowercased()
        guard ext == "zip" || ext == "txt" else {
            setError(L10n.t("errorSelectZipTxt"))
            return
        }
        guard isReadableNonEmptyFile(url) else {
            setError(currentFileError(url))
            return
        }
        setMainFile(url)
    }

    private func isReadableNonEmptyFile(_ url: URL) -> Bool {
        guard FileManager.default.isReadableFile(atPath: url.path) else { return false }
        guard let attrs = try? FileManager.default.attributesOfItem(atPath: url.path),
              let size = attrs[.size] as? NSNumber, size.uint64Value > 0 else { return false }
        return size.uint64Value <= fileSizeMaxBytes
    }

    private func currentFileError(_ url: URL) -> String {
        if let size = (try? FileManager.default.attributesOfItem(atPath: url.path))?[.size] as? NSNumber,
           size.uint64Value > fileSizeMaxBytes {
            return L10n.t("errorFileTooLarge")
        }
        return L10n.t("errorFileUnreadable")
    }

    @objc private func pickMainFile() {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.canChooseFiles = true
        panel.prompt = L10n.t("pickFile")
        panel.allowedContentTypes = ["zip", "txt"].compactMap { UTType(filenameExtension: $0) }
        guard panel.runModal() == .OK, let url = panel.url else { return }
        selectMainCandidate(url)
    }

    @objc private func clearSelection() {
        selectedURL = nil
        setError(nil)
        refreshSelectionUI()
    }

    private func refreshSelectionUI() {
        guard isViewLoaded else { return }
        selectedBox.isHidden = selectedURL == nil
        if let selectedURL = selectedURL {
            selectedNameLabel.stringValue = selectedURL.lastPathComponent
            let size = (try? FileManager.default.attributesOfItem(atPath: selectedURL.path))?[.size] as? NSNumber
            selectedSizeLabel.stringValue = size.map { formatByteCount($0.uint64Value) } ?? ""
        }
        startButton.isEnabled = selectedURL != nil && !isCheckingDuplicate
        if !isCheckingDuplicate { startButton.title = L10n.t("startAnalysis") }
    }

    private func setError(_ message: String?) {
        errorLabel.stringValue = message ?? ""
        errorLabel.isHidden = message == nil
    }

    @objc private func startClicked() {
        guard let selectedURL = selectedURL, !isCheckingDuplicate else { return }
        guard isReadableNonEmptyFile(selectedURL) else {
            setError(currentFileError(selectedURL))
            return
        }
        onStart?(selectedURL)
    }
}
