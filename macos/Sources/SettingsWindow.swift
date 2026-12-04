// SettingsWindow.swift — 森宝设置窗（进程内单例，简单表单）。
//
// 从输入法菜单「设置…」打开。所有项改完即时生效：写 UserDefaults
// （与控制器共用同一批键）+ 同步引擎模式/字形。窗口只建一次，重复打开复用。
// 设置项（克制版）：输入方式、输出字形、每页候选数、Shift 临时英文、
// 中文标点、自学习；底部列快捷键一览与版本。

import AppKit

final class SettingsWindow {
    static let shared = SettingsWindow()

    // 与 SenbaoInputController 共用的 UserDefaults 键（改名需两处同步）
    private enum Key {
        static let mode = "SenbaoMode"             // 0 混打 / 1 纯拼音
        static let script = "SenbaoScript"         // 0 简体 / 1 繁体
        static let punctuation = "SenbaoPunctuation" // Bool，默认 true
        static let shiftEnglish = "SenbaoShiftEnglish" // Bool，默认 false（勾选时才申请输入监控）
        static let learning = "SenbaoLearning"     // Bool，默认 true
        static let pageSize = "SenbaoPageSize"     // Int，默认 9
    }

    private var window: NSWindow?
    private var modePopup: NSPopUpButton!
    private var scriptPopup: NSPopUpButton!
    private var pageSizePopup: NSPopUpButton!
    private var shiftCheckbox: NSButton!
    private var punctCheckbox: NSButton!
    private var learnCheckbox: NSButton!
    private var dictVerButton: NSButton!
    private var checkStatus: NSTextField!

    private init() {}

    func show() {
        if window == nil { build() }
        refresh()
        NSApp.activate(ignoringOtherApps: true)
        window?.center()
        window?.makeKeyAndOrderFront(nil)
    }

    private func boolDefault(_ key: String) -> Bool {
        UserDefaults.standard.object(forKey: key) == nil
            ? true : UserDefaults.standard.bool(forKey: key)
    }

    private func refresh() {
        modePopup.selectItem(withTag: UserDefaults.standard.integer(forKey: Key.mode))
        scriptPopup.selectItem(withTag: UserDefaults.standard.integer(forKey: Key.script))
        let ps = UserDefaults.standard.integer(forKey: Key.pageSize)
        pageSizePopup.selectItem(withTag: [5, 6, 7, 8, 9].contains(ps) ? ps : 9)
        // Shift 项：勾选状态跟着系统授权走（2026-12-02 用户定）。存的
        // 值是「开」但授权已不在（在系统设置里被关/登记被清）时，显示
        // 不勾，并把存值一并改正——永不出现「这边勾着、那边没允许」。
        let wantShift = UserDefaults.standard.object(forKey: Key.shiftEnglish) as? Bool ?? false
        let shiftEffective = wantShift && ShiftTapMonitor.listenAccessGranted
        if wantShift && !shiftEffective {
            UserDefaults.standard.set(false, forKey: Key.shiftEnglish)
            senbaoLog("settings: shift pref corrected to off (listen access not granted)")
        }
        shiftCheckbox.state = shiftEffective ? .on : .off
        punctCheckbox.state = boolDefault(Key.punctuation) ? .on : .off
        learnCheckbox.state = boolDefault(Key.learning) ? .on : .off
        // 词库版本每次打开都刷新（自动更新换代后重开即可见新号）
        dictVerButton?.title = "词库版本 \(DictUpdater.currentDictVersion)"
    }

    // MARK: - 建窗

    private func label(_ text: String) -> NSTextField {
        let l = NSTextField(labelWithString: text)
        l.font = NSFont.systemFont(ofSize: 13)
        l.alignment = .right
        return l
    }

    private func popup(items: [(String, Int)], action: Selector) -> NSPopUpButton {
        let p = NSPopUpButton(frame: .zero, pullsDown: false)
        for (title, tag) in items {
            p.addItem(withTitle: title)
            p.lastItem?.tag = tag
        }
        p.target = self
        p.action = action
        return p
    }

    private func checkbox(_ title: String, action: Selector) -> NSButton {
        let b = NSButton(checkboxWithTitle: title, target: self, action: action)
        b.font = NSFont.systemFont(ofSize: 13)
        return b
    }

    private func row(_ name: String, _ control: NSView) -> NSStackView {
        let l = label(name)
        l.widthAnchor.constraint(equalToConstant: 76).isActive = true
        let r = NSStackView(views: [l, control])
        r.orientation = .horizontal
        r.alignment = .centerY
        r.spacing = 10
        return r
    }

    private func build() {
        modePopup = popup(items: [("五笔＋拼音混打", 0), ("纯拼音", 1)],
                          action: #selector(modeChanged))
        scriptPopup = popup(items: [("简体", 0), ("繁体", 1)],
                            action: #selector(scriptChanged))
        pageSizePopup = popup(items: [("5 个", 5), ("6 个", 6), ("7 个", 7), ("8 个", 8), ("9 个", 9)],
                              action: #selector(pageSizeChanged))
        shiftCheckbox = checkbox("Shift 单击临时切换英文（再按一次回中文）",
                                 action: #selector(shiftChanged))
        punctCheckbox = checkbox("中文标点（，。？！：；等）",
                                 action: #selector(punctChanged))
        learnCheckbox = checkbox("自学习：按我的习惯调整候选顺序（仅存本机）",
                                 action: #selector(learnChanged))

        // 使用提示放在左列勾选区下方（用户 2026-12-02 定：不再放窗口底部；
        // 文案为用户 2026-12-01 定稿）
        let tips = NSTextField(wrappingLabelWithString:
            "快捷键：临时英文（Shift）；临时拼音（；）；繁/简切换（Ctrl+Shift+F）；输入模式切换（Ctrl+Shift+P）；候选列表翻页（-、+）")
        tips.font = NSFont.systemFont(ofSize: 12)
        tips.textColor = .secondaryLabelColor
        tips.preferredMaxLayoutWidth = 400

        let sep = NSBox()
        sep.boxType = .separator

        let form = NSStackView(views: [
            row("输入方式", modePopup),
            row("输出字形", scriptPopup),
            row("每页候选", pageSizePopup),
            row("", shiftCheckbox),
            row("", punctCheckbox),
            row("", learnCheckbox),
            sep,
            tips,
        ])
        form.orientation = .vertical
        form.alignment = .leading
        form.spacing = 12
        form.translatesAutoresizingMaskIntoConstraints = false
        sep.widthAnchor.constraint(equalTo: form.widthAnchor).isActive = true

        // 右列：森宝头像（应用图标）＋ GitHub / 确定按钮（原「关于」窗口并入此处，
        // 用户 2026-12-01 定：去掉关于窗口）
        let icon = NSImageView()
        if let url = Bundle.main.url(forResource: "Senbao", withExtension: "icns"),
           let img = NSImage(contentsOf: url) {
            icon.image = img
        }
        icon.imageScaling = .scaleProportionallyUpOrDown
        icon.widthAnchor.constraint(equalToConstant: 120).isActive = true
        icon.heightAnchor.constraint(equalToConstant: 120).isActive = true

        // 版本号放头像正下方（原在「关于」窗口，窗口去掉后归到这里）
        let shortVersion = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "?"
        let ver = NSTextField(labelWithString: "版本 \(shortVersion)")
        ver.font = NSFont.systemFont(ofSize: 12)
        ver.textColor = .secondaryLabelColor
        ver.alignment = .center

        // 词库版本（YYYYMM，用户 2026-12-02 定）：显示在用词库的版本，
        // 词库自动更新换代后随之变化。检查更新就做在这行文字上（用户定）：
        // 点击版本号即立即查更新，不另设按钮；结果写在下方小字里
        // （先占一行高，免得窗口跳动）。
        let dictVer = NSButton(title: "词库版本 \(DictUpdater.currentDictVersion)",
                               target: self, action: #selector(checkDictUpdate))
        dictVer.isBordered = false
        dictVer.font = NSFont.systemFont(ofSize: 12)
        dictVer.contentTintColor = .secondaryLabelColor
        dictVer.toolTip = "点击检查词库更新"
        dictVerButton = dictVer

        let status = NSTextField(labelWithString: " ")
        status.font = NSFont.systemFont(ofSize: 11)
        status.textColor = .secondaryLabelColor
        status.alignment = .center
        status.maximumNumberOfLines = 1
        status.lineBreakMode = .byTruncatingTail
        status.preferredMaxLayoutWidth = 170
        checkStatus = status

        // 网址（用户 2026-12-02 定：可点跳 mrben.net；署名 By Mr.Ben 已移入窗口标题）
        let site = NSButton(title: "mrben.net", target: self, action: #selector(openWebsite))
        site.isBordered = false
        site.contentTintColor = .linkColor
        site.font = NSFont.systemFont(ofSize: 12)

        let github = NSButton(title: "GitHub", target: self, action: #selector(openGitHub))
        github.bezelStyle = .rounded
        let ok = NSButton(title: "确定", target: self, action: #selector(closeWindow))
        ok.bezelStyle = .rounded
        ok.keyEquivalent = "\r"
        let buttons = NSStackView(views: [github, ok])
        buttons.orientation = .horizontal
        buttons.spacing = 10

        // 顺序（用户 2026-12-02 定）：头像→版本→网址→词库版本→状态→按钮
        let side = NSStackView(views: [icon, ver, site, dictVer, status, buttons])
        side.orientation = .vertical
        side.alignment = .centerX
        side.spacing = 10

        // 头像列推到最右：中间放一个可伸缩的空挡，顶行撑满整窗宽，
        // 左右各留 20 边距（用户定：头像移到右边好看的位置）
        let spacer = NSView()
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        spacer.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let top = NSStackView(views: [form, spacer, side])
        top.orientation = .horizontal
        top.alignment = .top
        top.spacing = 28

        let content = NSStackView(views: [top])
        content.orientation = .vertical
        content.alignment = .leading
        content.spacing = 14
        content.translatesAutoresizingMaskIntoConstraints = false
        top.widthAnchor.constraint(equalTo: content.widthAnchor).isActive = true

        let w = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 430, height: 300),
            styleMask: [.titled, .closable],
            backing: .buffered, defer: false)
        w.title = "森宝输入法设置 By Mr.Ben"
        w.isReleasedWhenClosed = false
        let cv = NSView()
        cv.addSubview(content)
        NSLayoutConstraint.activate([
            content.leadingAnchor.constraint(equalTo: cv.leadingAnchor, constant: 20),
            content.trailingAnchor.constraint(equalTo: cv.trailingAnchor, constant: -20),
            content.topAnchor.constraint(equalTo: cv.topAnchor, constant: 18),
            content.bottomAnchor.constraint(equalTo: cv.bottomAnchor, constant: -16),
        ])
        w.contentView = cv
        w.setContentSize(cv.fittingSize)
        window = w
    }

    // MARK: - 变更（即时生效）

    @objc private func modeChanged() {
        let v = modePopup.selectedItem?.tag ?? 0
        senbaoLog("settings modeChanged -> \(v)")
        UserDefaults.standard.set(v, forKey: Key.mode)
        PureIME.shared.setMode(v)
    }

    @objc private func scriptChanged() {
        let v = scriptPopup.selectedItem?.tag ?? 0
        senbaoLog("settings scriptChanged -> \(v)")
        UserDefaults.standard.set(v, forKey: Key.script)
        PureIME.shared.setScript(v)
    }

    @objc private func pageSizeChanged() {
        UserDefaults.standard.set(pageSizePopup.selectedItem?.tag ?? 9,
                                  forKey: Key.pageSize)
    }

    @objc private func shiftChanged() {
        if shiftCheckbox.state == .on {
            // 勾选的这一刻才拉起监听并（未授权时）向系统申请输入监控。
            ShiftTapMonitor.shared.start(requestAccess: true)
            // 授权没到位（还没在系统设置里允许）→ 弹回不勾、存值也存
            // 关，不留「勾着却不生效」的假开（2026-12-02 用户定）。
            // 用户在系统设置里允许之后，再勾一次即生效。
            guard ShiftTapMonitor.shared.isActive else {
                shiftCheckbox.state = .off
                UserDefaults.standard.set(false, forKey: Key.shiftEnglish)
                senbaoLog("settings: shift reverted to off (listen access not granted)")
                return
            }
            UserDefaults.standard.set(true, forKey: Key.shiftEnglish)
        } else {
            UserDefaults.standard.set(false, forKey: Key.shiftEnglish)
            ShiftTapMonitor.shared.stop()
        }
    }

    @objc private func punctChanged() {
        UserDefaults.standard.set(punctCheckbox.state == .on, forKey: Key.punctuation)
    }

    @objc private func learnChanged() {
        UserDefaults.standard.set(learnCheckbox.state == .on, forKey: Key.learning)
    }

    @objc private func openWebsite() {
        if let url = URL(string: "https://mrben.net") {
            NSWorkspace.shared.open(url)
        }
    }

    @objc private func openGitHub() {
        if let url = URL(string: "https://github.com/i-love-osaka/SenbaoIME") {
            NSWorkspace.shared.open(url)
        }
    }

    @objc private func closeWindow() {
        window?.close()
    }

    /// 点击「词库版本」文字：立即检查词库更新（不等月度节奏）。
    /// 检查中禁用该行防重复点；回来后刷新版本号并在下方小字报结果。
    @objc private func checkDictUpdate() {
        dictVerButton?.isEnabled = false
        checkStatus?.stringValue = "检查中…"
        DictUpdater.checkNow { [weak self] outcome in
            DispatchQueue.main.async {
                guard let self else { return }
                self.dictVerButton?.isEnabled = true
                self.dictVerButton?.title = "词库版本 \(DictUpdater.currentDictVersion)"
                switch outcome {
                case .upToDate:
                    self.checkStatus?.stringValue = "已是最新版本"
                case .updated:
                    self.checkStatus?.stringValue = "更新成功，已生效"
                case .failed:
                    self.checkStatus?.stringValue = "检查失败，请稍后再试"
                }
            }
        }
    }
}
