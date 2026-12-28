// Copyright 2026 CXL
// SPDX-License-Identifier: Apache-2.0
import AppKit

protocol SidebarViewControllerDelegate: AnyObject {
    func sidebarDidRequestNewAnalysis(_ sidebar: SidebarViewController)
    func sidebar(_ sidebar: SidebarViewController, didSelect item: JobItem, openInNewWindow: Bool)
    func sidebar(_ sidebar: SidebarViewController, didRequestReveal item: JobItem)
    func sidebar(_ sidebar: SidebarViewController, didRequestOpenInBrowser item: JobItem)
    func sidebar(_ sidebar: SidebarViewController, didRequestDelete item: JobItem)
}

private final class JobCellView: NSTableCellView {
    let dot = StatusDotView(frame: .zero)
    let titleLabel = NSTextField(labelWithString: "")
    let subtitleLabel = NSTextField(labelWithString: "")

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        dot.translatesAutoresizingMaskIntoConstraints = false
        dot.widthAnchor.constraint(equalToConstant: 14).isActive = true
        dot.heightAnchor.constraint(equalToConstant: 14).isActive = true

        titleLabel.font = NSFont.systemFont(ofSize: 12.5, weight: .medium)
        titleLabel.lineBreakMode = .byTruncatingMiddle
        subtitleLabel.font = NSFont.systemFont(ofSize: 11)
        subtitleLabel.textColor = .secondaryLabelColor
        subtitleLabel.lineBreakMode = .byTruncatingTail

        let textStack = NSStackView(views: [titleLabel, subtitleLabel])
        textStack.orientation = .vertical
        textStack.alignment = .leading
        textStack.spacing = 3

        let row = NSStackView(views: [dot, textStack])
        row.translatesAutoresizingMaskIntoConstraints = false
        row.orientation = .horizontal
        row.alignment = .top
        row.spacing = 8
        addSubview(row)
        NSLayoutConstraint.activate([
            row.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 8),
            row.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -6),
            row.centerYAnchor.constraint(equalTo: centerYAnchor)
        ])
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
}

final class SidebarViewController: NSViewController, NSTableViewDataSource, NSTableViewDelegate {
    weak var delegate: SidebarViewControllerDelegate?

    private(set) var items: [JobItem] = []
    private let tableView = NSTableView()
    private let scrollView = NSScrollView()
    private let emptyLabel = NSTextField(labelWithString: L10n.t("emptyHistory"))
    private let serverStatusLabel = NSTextField(labelWithString: L10n.t("serverStarting"))
    private let serverDot = StatusDotView(frame: .zero)
    private var selectedJobID: String?
    private var isProgrammaticUpdate = false

    override func loadView() {
        view = NSVisualEffectView()
        if let visual = view as? NSVisualEffectView {
            visual.material = .sidebar
            visual.blendingMode = .behindWindow
            visual.state = .followsWindowActiveState
        }
        buildLayout()
    }

    private func buildLayout() {
        let newButton = NSButton(title: "＋  " + L10n.t("newAnalysis"), target: self, action: #selector(newClicked))
        newButton.bezelStyle = .rounded
        newButton.font = NSFont.systemFont(ofSize: 13, weight: .medium)
        newButton.translatesAutoresizingMaskIntoConstraints = false

        let recentLabel = NSTextField(labelWithString: L10n.t("recentReports"))
        recentLabel.font = NSFont.systemFont(ofSize: 11.5, weight: .semibold)
        recentLabel.textColor = .secondaryLabelColor
        recentLabel.translatesAutoresizingMaskIntoConstraints = false

        tableView.headerView = nil
        tableView.rowHeight = 54
        tableView.intercellSpacing = NSSize(width: 0, height: 4)
        tableView.backgroundColor = .clear
        tableView.selectionHighlightStyle = .regular
        tableView.dataSource = self
        tableView.delegate = self
        tableView.target = self
        tableView.doubleAction = #selector(rowDoubleClicked)
        tableView.addTableColumn(NSTableColumn(identifier: NSUserInterfaceItemIdentifier("job")))

        let menu = NSMenu()
        menu.delegate = self
        tableView.menu = menu

        scrollView.documentView = tableView
        scrollView.hasVerticalScroller = true
        scrollView.drawsBackground = false
        scrollView.borderType = .noBorder
        scrollView.translatesAutoresizingMaskIntoConstraints = false

        emptyLabel.font = NSFont.systemFont(ofSize: 12)
        emptyLabel.textColor = .tertiaryLabelColor
        emptyLabel.translatesAutoresizingMaskIntoConstraints = false

        serverDot.dotColor = .systemOrange
        serverDot.translatesAutoresizingMaskIntoConstraints = false
        serverStatusLabel.stringValue = L10n.t("serverStarting")
        serverStatusLabel.font = NSFont.systemFont(ofSize: 11)
        serverStatusLabel.textColor = .secondaryLabelColor
        serverStatusLabel.lineBreakMode = .byTruncatingTail

        let footer = NSStackView(views: [serverDot, serverStatusLabel])
        footer.orientation = .horizontal
        footer.alignment = .centerY
        footer.spacing = 6
        footer.translatesAutoresizingMaskIntoConstraints = false

        view.addSubview(newButton)
        view.addSubview(recentLabel)
        view.addSubview(scrollView)
        view.addSubview(emptyLabel)
        view.addSubview(footer)

        NSLayoutConstraint.activate([
            newButton.topAnchor.constraint(equalTo: view.topAnchor, constant: 16),
            newButton.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 12),
            newButton.trailingAnchor.constraint(lessThanOrEqualTo: view.trailingAnchor, constant: -12),

            recentLabel.topAnchor.constraint(equalTo: newButton.bottomAnchor, constant: 18),
            recentLabel.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 16),

            scrollView.topAnchor.constraint(equalTo: recentLabel.bottomAnchor, constant: 6),
            scrollView.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            scrollView.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            scrollView.bottomAnchor.constraint(equalTo: footer.topAnchor, constant: -8),

            emptyLabel.centerXAnchor.constraint(equalTo: scrollView.centerXAnchor),
            emptyLabel.topAnchor.constraint(equalTo: scrollView.topAnchor, constant: 24),

            footer.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 14),
            footer.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -10),
            footer.bottomAnchor.constraint(equalTo: view.bottomAnchor, constant: -12),
            serverDot.widthAnchor.constraint(equalToConstant: 14),
            serverDot.heightAnchor.constraint(equalToConstant: 14)
        ])
    }

    func updateItems(_ newItems: [JobItem], selectedID: String?, preserveSelection: Bool) {
        isProgrammaticUpdate = true
        items = newItems
        selectedJobID = selectedID
        tableView.reloadData()
        emptyLabel.isHidden = !items.isEmpty
        if preserveSelection, let selectedID = selectedID,
           let index = items.firstIndex(where: { $0.id == selectedID }) {
            tableView.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
        } else if selectedID == nil {
            tableView.deselectAll(nil)
        }
        isProgrammaticUpdate = false
    }

    func setServerStatus(state: ServerConnectionState) {
        switch state {
        case .starting:
            serverDot.dotColor = .systemOrange
            serverStatusLabel.stringValue = L10n.t("serverStarting")
        case .ready:
            serverDot.dotColor = .systemGreen
            serverStatusLabel.stringValue = L10n.t("serverReady")
        case .offline:
            serverDot.dotColor = .systemRed
            serverStatusLabel.stringValue = L10n.t("serverStopped")
        }
    }

    func numberOfRows(in tableView: NSTableView) -> Int { items.count }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        guard row >= 0, row < items.count else { return nil }
        let cell = JobCellView(frame: .zero)
        let item = items[row]
        cell.titleLabel.stringValue = item.filename
        cell.titleLabel.toolTip = "\(item.filename)\n\(item.id)"
        cell.toolTip = "\(item.filename)\n\(item.id)"

        if item.status == "running" {
            cell.dot.dotColor = .controlAccentColor
            cell.subtitleLabel.stringValue = L10n.t("statusRunning") + " · " + stageShortName(item.stage)
        } else if item.status == "done" {
            cell.dot.dotColor = .systemGreen
            let formatter = DateFormatter()
            formatter.dateFormat = "MM-dd HH:mm"
            cell.subtitleLabel.stringValue = "\(formatter.string(from: item.date)) · \(item.recordCount) \(L10n.t("recordsUnit"))"
        } else {
            cell.dot.dotColor = .systemRed
            cell.subtitleLabel.stringValue = L10n.t("statusFailed")
        }
        return cell
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        guard !isProgrammaticUpdate else { return }
        let row = tableView.selectedRow
        guard row >= 0, row < items.count else { return }
        selectedJobID = items[row].id
        delegate?.sidebar(self, didSelect: items[row], openInNewWindow: NSApp.currentEvent?.modifierFlags.contains(.shift) == true)
    }

    private func stageShortName(_ stage: String) -> String {
        switch stage {
        case "analyze": return L10n.t("stageParse")
        case "export": return L10n.t("stageExport")
        case "vendor": return L10n.t("stagePrepare")
        default: return L10n.t("statusRunning")
        }
    }

    @objc private func newClicked() { delegate?.sidebarDidRequestNewAnalysis(self) }

    @objc private func rowDoubleClicked() {
        let row = tableView.selectedRow
        guard row >= 0, row < items.count else { return }
        delegate?.sidebar(self, didSelect: items[row], openInNewWindow: true)
    }
}

extension SidebarViewController: NSMenuDelegate {
    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        let row = tableView.clickedRow
        guard row >= 0, row < items.count else { return }
        let item = items[row]

        let openItem = NSMenuItem(title: L10n.t("contextOpenReport"), action: #selector(contextOpen(_:)), keyEquivalent: "")
        openItem.representedObject = item
        openItem.target = self
        menu.addItem(openItem)

        let newWindowItem = NSMenuItem(title: L10n.t("openInNewWindow"), action: #selector(contextNewWindow(_:)), keyEquivalent: "")
        newWindowItem.representedObject = item
        newWindowItem.target = self
        menu.addItem(newWindowItem)

        menu.addItem(.separator())
        let browserItem = NSMenuItem(title: L10n.t("browserMenu"), action: #selector(contextBrowser(_:)), keyEquivalent: "")
        browserItem.representedObject = item
        browserItem.target = self
        browserItem.isEnabled = item.status == "done"
        menu.addItem(browserItem)

        let revealItem = NSMenuItem(title: L10n.t("revealMenu"), action: #selector(contextReveal(_:)), keyEquivalent: "")
        revealItem.representedObject = item
        revealItem.target = self
        menu.addItem(revealItem)

        menu.addItem(.separator())
        let deleteItem = NSMenuItem(title: L10n.t("deleteItem"), action: #selector(contextDelete(_:)), keyEquivalent: "")
        deleteItem.representedObject = item
        deleteItem.target = self
        deleteItem.isEnabled = !item.isRunning
        menu.addItem(deleteItem)
    }

    @objc private func contextOpen(_ sender: NSMenuItem) {
        guard let item = sender.representedObject as? JobItem else { return }
        delegate?.sidebar(self, didSelect: item, openInNewWindow: false)
    }

    @objc private func contextNewWindow(_ sender: NSMenuItem) {
        guard let item = sender.representedObject as? JobItem else { return }
        delegate?.sidebar(self, didSelect: item, openInNewWindow: true)
    }

    @objc private func contextBrowser(_ sender: NSMenuItem) {
        guard let item = sender.representedObject as? JobItem else { return }
        delegate?.sidebar(self, didRequestOpenInBrowser: item)
    }

    @objc private func contextReveal(_ sender: NSMenuItem) {
        guard let item = sender.representedObject as? JobItem else { return }
        delegate?.sidebar(self, didRequestReveal: item)
    }

    @objc private func contextDelete(_ sender: NSMenuItem) {
        guard let item = sender.representedObject as? JobItem else { return }
        delegate?.sidebar(self, didRequestDelete: item)
    }
}

enum ServerConnectionState {
    case starting
    case ready
    case offline
}
