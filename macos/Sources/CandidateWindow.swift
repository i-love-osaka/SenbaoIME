// CandidateWindow.swift — 候选窗：苹果味的一行横排候选窗。
//
// 无边框 NSPanel + 毛玻璃材质（NSVisualEffectView .popover，随系统深浅色），
// 每个候选是独立的「药丸」：选中项用系统强调色圆角底，未选透明；
// 数字序号小字在词前。临时拼音时行首加一个灰色「拼」字提示。
// 不抢焦点（nonactivatingPanel），位置由控制器按光标处矩形计算后传入。

import AppKit

final class CandidateWindow {
    private let panel: NSPanel
    private let effectView: NSVisualEffectView
    private let stack: NSStackView

    private let font = NSFont.systemFont(ofSize: 16)
    private let panelHeight: CGFloat = 38

    init() {
        effectView = NSVisualEffectView()
        effectView.material = .popover
        effectView.blendingMode = .behindWindow
        effectView.state = .active
        effectView.wantsLayer = true
        effectView.layer?.cornerRadius = 10
        effectView.layer?.masksToBounds = true
        effectView.layer?.borderWidth = 0.5
        effectView.layer?.borderColor = NSColor.separatorColor.cgColor

        stack = NSStackView()
        stack.orientation = .horizontal
        stack.alignment = .centerY
        stack.spacing = 6
        stack.translatesAutoresizingMaskIntoConstraints = false
        effectView.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: effectView.leadingAnchor, constant: 8),
            stack.trailingAnchor.constraint(equalTo: effectView.trailingAnchor, constant: -8),
            stack.topAnchor.constraint(equalTo: effectView.topAnchor, constant: 5),
            stack.bottomAnchor.constraint(equalTo: effectView.bottomAnchor, constant: -5),
        ])

        panel = NSPanel(
            contentRect: NSRect(x: 0, y: 0, width: 200, height: 38),
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: true)
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.level = .popUpMenu
        panel.isFloatingPanel = true
        panel.hidesOnDeactivate = false
        panel.contentView = effectView
    }

    var isVisible: Bool { panel.isVisible }

    /// 一个候选药丸：序号（小字、弱色）+ 词 + 五笔码（小字、弱色，
    /// 在词后）；选中时强调色底白字。五笔码由引擎给出（用户 2026-12-02 定：
    /// 每个候选都标码，方便记码），无码时候选不带这一段。
    private func pill(index: Int, text: String, wubi: String, selected: Bool) -> NSView {
        let box = NSView()
        box.wantsLayer = true
        box.layer?.cornerRadius = 7
        box.layer?.backgroundColor = selected
            ? NSColor.controlAccentColor.cgColor : NSColor.clear.cgColor

        let num = NSTextField(labelWithString: "\(index + 1)")
        num.font = NSFont.systemFont(ofSize: 11)
        num.textColor = selected ? NSColor.white.withAlphaComponent(0.75)
                                 : NSColor.secondaryLabelColor
        let word = NSTextField(labelWithString: text)
        word.font = font
        word.textColor = selected ? NSColor.white : NSColor.labelColor

        var rowViews: [NSView] = [num, word]
        if !wubi.isEmpty {
            let code = NSTextField(labelWithString: wubi)
            code.font = NSFont.systemFont(ofSize: 13)
            code.textColor = selected ? NSColor.white.withAlphaComponent(0.75)
                                      : NSColor.secondaryLabelColor
            rowViews.append(code)
        }
        let row = NSStackView(views: rowViews)
        row.orientation = .horizontal
        row.alignment = .centerY
        row.spacing = 3
        row.translatesAutoresizingMaskIntoConstraints = false
        box.addSubview(row)
        NSLayoutConstraint.activate([
            row.leadingAnchor.constraint(equalTo: box.leadingAnchor, constant: 7),
            row.trailingAnchor.constraint(equalTo: box.trailingAnchor, constant: -7),
            row.topAnchor.constraint(equalTo: box.topAnchor, constant: 3),
            row.bottomAnchor.constraint(equalTo: box.bottomAnchor, constant: -3),
        ])
        return box
    }

    private func plainLabel(_ text: String, font: NSFont, color: NSColor) -> NSTextField {
        let l = NSTextField(labelWithString: text)
        l.font = font
        l.textColor = color
        return l
    }

    private func rebuild(_ views: [NSView]) {
        for v in stack.arrangedSubviews {
            stack.removeArrangedSubview(v)
            v.removeFromSuperview()
        }
        for v in views { stack.addArrangedSubview(v) }
        stack.layoutSubtreeIfNeeded()
    }

    /// 显示一页候选。anchorTopLeft 为候选窗左上角（屏幕坐标）；
    /// flipY 为下方放不下、翻到上方时窗底的 y（字行上沿，翻上去不压字）。
    func show(items: [(text: String, wubi: String)], selected: Int, tempPinyin: Bool, anchorTopLeft: NSPoint, flipY: CGFloat) {
        var views: [NSView] = []
        if tempPinyin {
            views.append(plainLabel("拼", font: NSFont.systemFont(ofSize: 13),
                                    color: .secondaryLabelColor))
        }
        for (i, item) in items.enumerated() {
            views.append(pill(index: i, text: item.text, wubi: item.wubi, selected: i == selected))
        }
        rebuild(views)
        place(width: stack.fittingSize.width + 16, anchorTopLeft: anchorTopLeft, flipY: flipY)
        senbaoLog("cand show n=\(items.count) anchor=(\(Int(anchorTopLeft.x)),\(Int(anchorTopLeft.y))) frame=\(NSStringFromRect(panel.frame)) visible=\(panel.isVisible) screen=\(NSStringFromRect(NSScreen.main?.frame ?? .zero))")
    }

    /// 显示一小块纯文本（如中/英切换的「英」「中」指示牌），定位规则同候选窗。
    func showText(_ text: String, anchorTopLeft: NSPoint, flipY: CGFloat) {
        rebuild([plainLabel(text, font: font, color: .labelColor)])
        place(width: stack.fittingSize.width + 16, anchorTopLeft: anchorTopLeft, flipY: flipY)
    }

    /// 把面板放到锚点处：anchorTopLeft 是左上点，换算为左下原点并做屏幕钳制。
    private func place(width: CGFloat, anchorTopLeft: NSPoint, flipY: CGFloat) {
        let height = panelHeight
        var origin = NSPoint(x: anchorTopLeft.x, y: anchorTopLeft.y - height)
        if let screen = NSScreen.screens.first(where: { $0.frame.contains(anchorTopLeft) })
            ?? NSScreen.main {
            let maxX = screen.visibleFrame.maxX - width - 4
            if origin.x > maxX { origin.x = maxX }
            // 下方放不下就翻到字行上方：窗底落在字行上沿（flipY），不压正在打的字
            if origin.y < screen.visibleFrame.minY { origin.y = flipY }
            // 最后防线：整窗必须与某个屏幕可见区相交，否则挪到主屏左下角附近，
            // 保证候选窗永远不会飞到屏幕外（曾被客户端假坐标坑到 y≈67613）。
            let frame = NSRect(origin: origin, size: NSSize(width: width, height: height))
            if !NSScreen.screens.contains(where: { $0.visibleFrame.intersects(frame) }) {
                let vf = (NSScreen.main ?? screen).visibleFrame
                origin = NSPoint(x: vf.minX + 20, y: vf.minY + 40)
            }
        }
        panel.setFrame(NSRect(origin: origin, size: NSSize(width: width, height: height)),
                       display: true)
        panel.orderFront(nil)
    }

    func hide() {
        if panel.isVisible { senbaoLog("cand hide") }
        panel.orderOut(nil)
    }
}
