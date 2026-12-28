// Copyright 2026 CXL
// SPDX-License-Identifier: Apache-2.0
import AppKit

final class ProgressViewController: NSViewController {
    var onRetry: (() -> Void)?
    var onBack: (() -> Void)?

    private let titleLabel = NSTextField(labelWithString: "")
    private let statusLabel = NSTextField(labelWithString: "")
    private let spinner = NSProgressIndicator()
    private let elapsedLabel = NSTextField(labelWithString: "")
    private let detailLabel = NSTextField(labelWithString: "")
    private let stepLabels: [NSTextField] = (0..<3).map { _ in NSTextField(labelWithString: "") }
    private let stepIcons: [NSImageView] = (0..<3).map { _ in NSImageView() }
    private let retryButton = NSButton(title: L10n.t("retryAnalysis"), target: nil, action: nil)
    private let backButton = NSButton(title: L10n.t("backToHome"), target: nil, action: nil)
    private let detailsButton = NSButton(title: L10n.t("viewDetails"), target: nil, action: nil)
    private let detailsBox = NSTextView()
    private let detailsContainer = NSView()
    private var detailsText = ""
    private var detailsExpanded = false
    private var startDate = Date()

    override func loadView() {
        view = NSView()
        buildLayout()
    }

    private func buildLayout() {
        let stack = NSStackView()
        stack.translatesAutoresizingMaskIntoConstraints = false
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 16
        view.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            stack.centerYAnchor.constraint(equalTo: view.centerYAnchor),
            stack.widthAnchor.constraint(lessThanOrEqualToConstant: 620),
            stack.widthAnchor.constraint(equalTo: view.widthAnchor, constant: -100).withPriority(.defaultHigh)
        ])

        statusLabel.font = NSFont.systemFont(ofSize: 12.5, weight: .semibold)
        statusLabel.textColor = .controlAccentColor
        stack.addArrangedSubview(statusLabel)

        titleLabel.font = NSFont.systemFont(ofSize: 24, weight: .semibold)
        titleLabel.textColor = .labelColor
        titleLabel.lineBreakMode = .byTruncatingMiddle
        titleLabel.maximumNumberOfLines = 2
        stack.addArrangedSubview(titleLabel)
        titleLabel.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true

        let card = NSVisualEffectView()
        card.material = .contentBackground
        card.blendingMode = .withinWindow
        card.state = .active
        card.wantsLayer = true
        card.layer?.cornerRadius = 14
        card.layer?.borderWidth = 1
        card.layer?.borderColor = NSColor.separatorColor.cgColor

        spinner.style = .spinning
        spinner.controlSize = .regular
        spinner.isIndeterminate = true

        let stepTitles = [L10n.t("stagePrepare"), L10n.t("stageParse"), L10n.t("stageExport")]
        let stepRow = NSStackView()
        stepRow.orientation = .horizontal
        stepRow.distribution = .fillEqually
        stepRow.spacing = 14
        for index in 0..<3 {
            let icon = stepIcons[index]
            icon.image = symbolImage("circle", pointSize: 18)
            icon.contentTintColor = .tertiaryLabelColor
            let label = stepLabels[index]
            label.stringValue = stepTitles[index]
            label.font = NSFont.systemFont(ofSize: 13, weight: .medium)
            label.textColor = .secondaryLabelColor
            let cell = NSStackView(views: [icon, label])
            cell.orientation = .horizontal
            cell.alignment = .centerY
            cell.spacing = 8
            cell.widthAnchor.constraint(greaterThanOrEqualToConstant: 130).isActive = true
            stepRow.addArrangedSubview(cell)
        }

        elapsedLabel.font = NSFont.systemFont(ofSize: 12.5)
        elapsedLabel.textColor = .secondaryLabelColor

        detailLabel.font = NSFont.systemFont(ofSize: 13)
        detailLabel.textColor = .labelColor
        detailLabel.maximumNumberOfLines = 3
        detailLabel.lineBreakMode = .byWordWrapping

        let hint = NSTextField(labelWithString: L10n.t("backgroundHint"))
        hint.font = NSFont.systemFont(ofSize: 11.5)
        hint.textColor = .secondaryLabelColor

        retryButton.target = self
        retryButton.action = #selector(retryClicked)
        retryButton.bezelStyle = .rounded
        retryButton.bezelColor = .controlAccentColor
        retryButton.keyEquivalent = "\r"

        backButton.target = self
        backButton.action = #selector(backClicked)
        backButton.bezelStyle = .rounded

        detailsButton.target = self
        detailsButton.action = #selector(detailsClicked)
        detailsButton.bezelStyle = .inline

        let buttons = NSStackView(views: [retryButton, backButton, detailsButton])
        buttons.orientation = .horizontal
        buttons.alignment = .centerY
        buttons.spacing = 10

        let cardStack = NSStackView(views: [stepRow, elapsedLabel, detailLabel, hint, buttons])
        cardStack.translatesAutoresizingMaskIntoConstraints = false
        cardStack.orientation = .vertical
        cardStack.alignment = .leading
        cardStack.spacing = 16
        for view in [stepRow, hint, buttons] {
            view.widthAnchor.constraint(lessThanOrEqualTo: cardStack.widthAnchor).isActive = true
        }
        elapsedLabel.widthAnchor.constraint(equalTo: cardStack.widthAnchor).isActive = true
        detailLabel.widthAnchor.constraint(equalTo: cardStack.widthAnchor).isActive = true

        card.addSubview(spinner)
        spinner.translatesAutoresizingMaskIntoConstraints = false
        card.addSubview(cardStack)
        NSLayoutConstraint.activate([
            spinner.topAnchor.constraint(equalTo: card.topAnchor, constant: 24),
            spinner.trailingAnchor.constraint(equalTo: card.trailingAnchor, constant: -24),
            cardStack.leadingAnchor.constraint(equalTo: card.leadingAnchor, constant: 24),
            cardStack.trailingAnchor.constraint(equalTo: card.trailingAnchor, constant: -58),
            cardStack.topAnchor.constraint(equalTo: card.topAnchor, constant: 24),
            cardStack.bottomAnchor.constraint(equalTo: card.bottomAnchor, constant: -24)
        ])

        stack.addArrangedSubview(card)
        card.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true

        detailsContainer.wantsLayer = true
        detailsContainer.layer?.cornerRadius = 8
        detailsContainer.layer?.backgroundColor = NSColor.textBackgroundColor.cgColor
        detailsBox.isEditable = false
        detailsBox.isSelectable = true
        detailsBox.font = NSFont.monospacedSystemFont(ofSize: 11.5, weight: .regular)
        detailsBox.textColor = .labelColor
        detailsBox.backgroundColor = .clear
        detailsBox.drawsBackground = false
        detailsBox.textContainerInset = NSSize(width: 10, height: 10)
        let detailsScroll = NSScrollView()
        detailsScroll.documentView = detailsBox
        detailsScroll.hasVerticalScroller = true
        detailsScroll.borderType = .noBorder
        detailsScroll.drawsBackground = false
        detailsScroll.translatesAutoresizingMaskIntoConstraints = false
        detailsContainer.addSubview(detailsScroll)
        NSLayoutConstraint.activate([
            detailsScroll.topAnchor.constraint(equalTo: detailsContainer.topAnchor, constant: 4),
            detailsScroll.leadingAnchor.constraint(equalTo: detailsContainer.leadingAnchor, constant: 4),
            detailsScroll.trailingAnchor.constraint(equalTo: detailsContainer.trailingAnchor, constant: -4),
            detailsScroll.bottomAnchor.constraint(equalTo: detailsContainer.bottomAnchor, constant: -4),
            detailsContainer.heightAnchor.constraint(equalToConstant: 150)
        ])
        stack.addArrangedSubview(detailsContainer)
        detailsContainer.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        detailsContainer.isHidden = true
    }

    func configurePreparing(filename: String, message: String) {
        if !isViewLoaded { _ = view }
        titleLabel.stringValue = filename
        statusLabel.stringValue = L10n.t("preparingTask")
        statusLabel.textColor = .controlAccentColor
        detailLabel.stringValue = message
        detailLabel.textColor = .labelColor
        retryButton.isHidden = true
        detailsText = ""
        detailsButton.isHidden = true
        detailsContainer.isHidden = true
        startDate = Date()
        spinner.isHidden = false
        spinner.startAnimation(nil)
        highlightStep(index: -1, failed: false)
        updateElapsed()
    }

    func updatePreparingMessage(_ message: String) {
        detailLabel.stringValue = message
        updateElapsed()
    }

    func update(with item: JobItem) {
        if !isViewLoaded { _ = view }
        titleLabel.stringValue = item.filename
        updateElapsed(item.elapsedMs)
        if item.status == "running" {
            statusLabel.stringValue = L10n.t("statusRunning")
            statusLabel.textColor = .controlAccentColor
            detailLabel.stringValue = friendlyStageDetail(item.stage)
            detailLabel.textColor = .labelColor
            spinner.isHidden = false
            spinner.startAnimation(nil)
            retryButton.isHidden = true
            highlightStep(index: stageIndex(item.stage), failed: false)
        } else if item.status == "done" {
            statusLabel.stringValue = L10n.t("statusDone")
            statusLabel.textColor = .systemGreen
            spinner.stopAnimation(nil)
            spinner.isHidden = true
            highlightStep(index: 3, failed: false)
        } else {
            showFailure(item.error ?? L10n.t("statusFailed"), detail: item.detail)
        }
    }

    func configureFailure(filename: String, message: String) {
        if !isViewLoaded { _ = view }
        titleLabel.stringValue = filename
        showFailure(message)
    }

    func showFailure(_ message: String, detail: String = "") {
        if !isViewLoaded { _ = view }
        statusLabel.stringValue = L10n.t("statusFailed")
        statusLabel.textColor = .systemRed
        detailLabel.stringValue = message
        detailLabel.textColor = .systemRed
        spinner.stopAnimation(nil)
        spinner.isHidden = true
        retryButton.isHidden = false
        highlightStep(index: -1, failed: true)
        detailsText = detail
        detailsBox.string = detail
        detailsButton.isHidden = detail.isEmpty
        if !detail.isEmpty && detailsExpanded {
            detailsContainer.isHidden = false
        } else {
            detailsExpanded = false
            detailsContainer.isHidden = true
        }
        view.layoutSubtreeIfNeeded()
    }

    private func friendlyStageDetail(_ stage: String) -> String {
        switch stage {
        case "vendor": return L10n.t("stageDetailVendor")
        case "analyze": return L10n.t("stageDetailAnalyze")
        case "export": return L10n.t("stageDetailExport")
        default: return L10n.t("stageDetailQueued")
        }
    }

    private func stageIndex(_ stage: String) -> Int {
        switch stage {
        case "analyze": return 1
        case "export": return 2
        case "done": return 3
        default: return 0
        }
    }

    private func highlightStep(index: Int, failed: Bool) {
        for i in 0..<3 {
            if failed {
                stepIcons[i].image = symbolImage("xmark.circle.fill", pointSize: 18)
                stepIcons[i].contentTintColor = .systemRed
                stepLabels[i].textColor = .labelColor
            } else if i < index || index == 3 {
                stepIcons[i].image = symbolImage("checkmark.circle.fill", pointSize: 18)
                stepIcons[i].contentTintColor = .systemGreen
                stepLabels[i].textColor = .labelColor
            } else if i == index {
                stepIcons[i].image = symbolImage("circle.dotted", fallback: "circle.fill", pointSize: 18)
                stepIcons[i].contentTintColor = .controlAccentColor
                stepLabels[i].textColor = .labelColor
            } else {
                stepIcons[i].image = symbolImage("circle", pointSize: 18)
                stepIcons[i].contentTintColor = .tertiaryLabelColor
                stepLabels[i].textColor = .secondaryLabelColor
            }
        }
    }

    private func updateElapsed(_ serverMs: Double? = nil) {
        let seconds: Int
        if let serverMs = serverMs, serverMs > 0 {
            seconds = Int(serverMs / 1000.0)
        } else {
            seconds = max(0, Int(Date().timeIntervalSince(startDate)))
        }
        elapsedLabel.stringValue = String(format: "%@ %02d:%02d", L10n.t("elapsedPrefix"), seconds / 60, seconds % 60)
    }

    @objc private func retryClicked() { onRetry?() }
    @objc private func backClicked() { onBack?() }

    @objc private func detailsClicked() {
        detailsExpanded.toggle()
        detailsContainer.isHidden = !detailsExpanded
        view.layoutSubtreeIfNeeded()
    }
}
