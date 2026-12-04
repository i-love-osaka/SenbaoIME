// SenbaoInputController.swift — 森宝输入法主控制器（InputMethodKit）。
//
// 每个输入会话一个实例，只维护组字状态；引擎（词库/模式/字形/临时拼音）
// 是全局单例 PureIME.shared。按键习惯按主流输入法：
// 字母 组字并刷新候选
// 数字 1-9 选本页第 n 个候选（组字为空时放行）
// 空格 选当前高亮候选
// 回车 组字原文（字母串）直接上屏
// Esc 取消组字（并退出临时拼音）
// - / = 上一页 / 下一页（PageUp/PageDown 同）
// 方向键 移动高亮（跨页自动翻页）
//; 组字为空：进入临时拼音；临时拼音中再按：上屏「；」并退出；
// 组字中：选第 2 个候选（Rime/主流习惯）
// 标点 中文标点开时转全角；组字中先上屏首选再出标点
// Ctrl+Shift+P 混打/纯拼音切换；Ctrl+Shift+F 简/繁切换（另有输入法菜单可点）
//
// 选词完成后：若处于临时拼音，自动退出回混打（规格：打完一个字自动回混打）。

import AppKit
import ApplicationServices
import Carbon
import InputMethodKit

@objc(SenbaoInputController)
final class SenbaoInputController: IMKInputController {
// 组字状态（本会话）
private var composition: String = ""
private var page: Int = 0
private var pageCandidates: [IMECandidate] = []
private var total: Int = 0
private var selectedIndex: Int = 0 // 本页内下标
private var lastEnglishState = false // 本会话已同步的全局中/英状态（真源在 EnglishModeState）
private var indicatorWork: DispatchWorkItem? = nil

private let candidateWindow = CandidateWindow()

/// 每页候选数（设置项，5/7/9，默认 9）：每次查询现读，改完即时生效。
private var pageSize: Int {
let v = UserDefaults.standard.integer(forKey: DefaultsKey.pageSize)
return [5, 6, 7, 8, 9].contains(v) ? v : 9
}

private enum DefaultsKey {
static let mode = "SenbaoMode" // 0 混打 / 1 纯拼音
static let script = "SenbaoScript" // 0 简体 / 1 繁体
static let punctuation = "SenbaoPunctuation" // Bool，默认 true
static let shiftEnglish = "SenbaoShiftEnglish" // Bool，默认 false（勾选时才申请）
static let learning = "SenbaoLearning" // Bool，默认 true
static let pageSize = "SenbaoPageSize" // Int，默认 9
}

private func boolDefault(_ key: String) -> Bool {
UserDefaults.standard.object(forKey: key) == nil
? true : UserDefaults.standard.bool(forKey: key)
}

private var chinesePunctuation: Bool {
get {
if UserDefaults.standard.object(forKey: DefaultsKey.punctuation) == nil {
return true
}
return UserDefaults.standard.bool(forKey: DefaultsKey.punctuation)
}
set { UserDefaults.standard.set(newValue, forKey: DefaultsKey.punctuation)}
}

override init!(server: IMKServer!, delegate: Any!, client inputClient: Any!) {
super.init(server: server, delegate: delegate, client: inputClient)
senbaoLog("controller init, engine available: \(PureIME.shared.available)")
applySettingsToEngine()
}

/// 告诉 IMK 我们要哪些事件：默认只给 keyDown，flagsChanged 必须明说，
private func applySettingsToEngine() {
PureIME.shared.setMode(UserDefaults.standard.integer(forKey: DefaultsKey.mode))
PureIME.shared.setScript(UserDefaults.standard.integer(forKey: DefaultsKey.script))
}

// MARK: - 会话生命周期

override func activateServer(_ sender: Any!) {
super.activateServer(sender)
applySettingsToEngine()
}

override func deactivateServer(_ sender: Any!) {
candidateWindow.hide()
super.deactivateServer(sender)
}

/// 系统要求提交组字时（切换输入源等）：有候选上首选，否则原文上屏。
override func commitComposition(_ sender: Any!) {
guard let client = sender as? IMKTextInput, !composition.isEmpty else { return}
if let first = pageCandidates.first {
commit(text: first.text, client: client)
} else {
commitRaw(client: client)
}
}

// MARK: - 按键处理

override func handle(_ event: NSEvent!, client sender: Any!) -> Bool {
guard let event = event else { return false}
senbaoLog("handle entry type=\(event.type.rawValue) keyCode=\(event.keyCode) senderOK=\(sender is IMKTextInput)")
// flagsChanged 本系统从不投递（实测 484 个事件全是 keyDown）：
// Shift 单击改由 ShiftTapMonitor 的全局事件监听负责，这里直接放行。
if event.type == .flagsChanged { return false }
guard let client = sender as? IMKTextInput else { return false}
guard event.type == .keyDown else { return false}
let engine = PureIME.shared
senbaoLog("handle keyCode=\(event.keyCode) chars=\(event.characters ?? "?") available=\(engine.available)")
guard engine.available else { return false}

// 全局中/英状态（Shift 监听维护）与本会话同步：刚切到英文且有组字时，
// 先把首选上屏收尾（与标点行为一致），并闪一下「英/中」牌。
if EnglishModeState.on != lastEnglishState {
lastEnglishState = EnglishModeState.on
if EnglishModeState.on && !composition.isEmpty {
if let first = pageCandidates.first {
commit(text: first.text, client: client)
} else {
cancelComposition(client: client)
}
}
flashModeIndicator(client: client)
}

let flags = event.modifierFlags

// 本输入法自己的快捷键：Ctrl+Shift+P 模式、Ctrl+Shift+F 简繁
if flags.contains([.control,.shift]),
let ch = event.charactersIgnoringModifiers?.lowercased() {
if ch == "p" {
setMode(engine.getMode() == 0 ? 1 : 0)
return true
}
if ch == "f" {
setScript(engine.getScript() == 0 ? 1 : 0)
return true
}
}
// 其余带 Cmd/Ctrl/Option 的组合键一律放行给系统/应用
if flags.contains(.command) || flags.contains(.control) || flags.contains(.option) {
return false
}

// Shift 临时英文模式：其余按键全部直通（自家 Ctrl+Shift 快捷键在上面已处理）
if EnglishModeState.on { return false}

switch Int(event.keyCode) {
case kVK_Escape:
if !composition.isEmpty || engine.tempPinyinActive {
cancelComposition(client: client)
return true
}
return false
case kVK_Delete: // 退格
if !composition.isEmpty {
composition.removeLast()
page = 0
selectedIndex = 0
if composition.isEmpty {
clearMarkedText(client: client)
candidateWindow.hide()
} else {
refreshCandidates(client: client)
}
return true
}
if engine.tempPinyinActive {
engine.tempEnd()
candidateWindow.hide()
return false // 退格继续删正文
}
return false
case kVK_Return, kVK_ANSI_KeypadEnter:
if !composition.isEmpty {
commitRaw(client: client)
return true
}
if engine.tempPinyinActive {
engine.tempEnd()
candidateWindow.hide()
}
return false
case kVK_Space:
if !composition.isEmpty {
selectCandidate(at: selectedIndex, client: client)
return true
}
return false
case kVK_PageUp:
if !composition.isEmpty { flipPage(delta: -1, client: client); return true}
return false
case kVK_PageDown:
if !composition.isEmpty { flipPage(delta: 1, client: client); return true}
return false
case kVK_LeftArrow, kVK_UpArrow:
if !composition.isEmpty { moveSelection(delta: -1, client: client); return true}
return false
case kVK_RightArrow, kVK_DownArrow:
if !composition.isEmpty { moveSelection(delta: 1, client: client); return true}
return false
default:
break
}

guard let chars = event.characters, chars.count == 1, let ch = chars.first else {
return false
}

// Shift+字母：大写字母直通（组字中先上首选）
if flags.contains(.shift), ch.isLetter {
if !composition.isEmpty, let first = pageCandidates.first {
commit(text: first.text, client: client)
}
return false
}

// 分号：临时拼音入口/出口，或组字中选第 2 候选
if ch == ";" {
return handleSemicolon(client: client)
}

// 字母组字
if ch >= "a" && ch <= "z" {
composition.append(ch)
page = 0
selectedIndex = 0
refreshCandidates(client: client)
senbaoLog("key \(ch) comp=\(composition) total=\(total) page0=\(pageCandidates.first?.text ?? "-") temp=\(engine.tempPinyinActive) mode=\(engine.getMode())")
return true
}

// 数字选词
if ch >= "1" && ch <= "9" {
if composition.isEmpty { return false}
let idx = Int(String(ch))! - 1
if idx < pageCandidates.count {
selectCandidate(at: idx, client: client)
}
return true
}

// 翻页键 - / =
if !composition.isEmpty && (ch == "-" || ch == "=") {
flipPage(delta: ch == "-" ? -1 : 1, client: client)
return true
}

// 标点
if let full = fullwidthPunctuation(ch) {
if !composition.isEmpty, let first = pageCandidates.first {
commit(text: first.text, client: client)
}
client.insertText(full, replacementRange: NSRange(location: NSNotFound, length: 0))
return true
}
if !composition.isEmpty, ",.?!:;()[]<>\\".contains(ch) {
// 中文标点关时：先上首选，标点本身放行出半角
if let first = pageCandidates.first {
commit(text: first.text, client: client)
}
return false
}

return false
}

// MARK: - Shift 单击中/英切换
// 机制在 ShiftTapMonitor（全局事件监听）：它维护 EnglishModeState，
// 本类在 handle 开头察觉变化并同步（见 handle 内的同步段）。

/// 在光标处闪一下「英」/「中」小牌，0.7 秒后自动收起（组字中不收候选窗）。
private func flashModeIndicator(client: IMKTextInput) {
indicatorWork?.cancel()
let anchor = anchorPoint(client: client)
candidateWindow.showText(EnglishModeState.on ? "英" : "中",
anchorTopLeft: anchor.topLeft, flipY: anchor.flipY)
let work = DispatchWorkItem { [weak self] in
guard let self = self, self.composition.isEmpty else { return}
self.candidateWindow.hide()
}
indicatorWork = work
DispatchQueue.main.asyncAfter(deadline: .now() + 0.7, execute: work)
}

private func handleSemicolon(client: IMKTextInput) -> Bool {
let engine = PureIME.shared
if composition.isEmpty {
if engine.tempPinyinActive {
// 连敲两下 `；` = 真输入一个分号，并退出临时拼音
let text = chinesePunctuation ? "；" : ";"
client.insertText(text, replacementRange: NSRange(location: NSNotFound, length: 0))
engine.tempEnd()
candidateWindow.hide()
} else {
engine.tempBegin()
showTempIndicator(client: client)
}
return true
}
// 组字中：选第 2 个候选（没有第 2 个就吞掉此键，不污染组字）
if pageCandidates.count >= 2 {
selectCandidate(at: 1, client: client)
}
return true
}

// MARK: - 候选刷新与窗口

private func refreshCandidates(client: IMKTextInput) {
let result = PureIME.shared.query(input: composition, page: page, pageSize: pageSize)
total = result.total
pageCandidates = result.candidates
if pageCandidates.isEmpty && page > 0 && total > 0 {
page = max(0, (total - 1) / pageSize)
return refreshCandidates(client: client)
}
if selectedIndex >= pageCandidates.count {
selectedIndex = max(0, pageCandidates.count - 1)
}
updateMarkedText(client: client)
if pageCandidates.isEmpty {
candidateWindow.hide()
} else {
let anchor = anchorPoint(client: client)
candidateWindow.show(
items: pageCandidates.map { (text: $0.text, wubi: $0.wubi) },
selected: selectedIndex,
tempPinyin: PureIME.shared.tempPinyinActive,
anchorTopLeft: anchor.topLeft, flipY: anchor.flipY)
}
}

private func updateMarkedText(client: IMKTextInput) {
let attrs: [NSAttributedString.Key: Any] = [
.underlineStyle: NSUnderlineStyle.single.rawValue,
]
let marked = NSAttributedString(string: composition, attributes: attrs)
client.setMarkedText(
marked,
selectionRange: NSRange(location: composition.count, length: 0),
replacementRange: currentMarkedRange(client: client))
}

private func clearMarkedText(client: IMKTextInput) {
client.setMarkedText(
"",
selectionRange: NSRange(location: 0, length: 0),
replacementRange: currentMarkedRange(client: client))
}

private func currentMarkedRange(client: IMKTextInput) -> NSRange {
let range = client.markedRange()
return range.location == NSNotFound
? NSRange(location: NSNotFound, length: 0) : range
}

/// 候选窗锚点：topLeft 为组字矩形左下角（正常时窗顶贴这里、窗挂在字行下方）；
/// flipY 为字行上沿＋4（下方放不下、翻到上方时窗底贴这里，不压字）。
/// 拿不到矩形时用鼠标位置兜底。
/// —— 按应用的学习表（UserDefaults 持久化，跨重启生效）——
/// 记住每个应用哪条定位通道好使、AX 是不是坑（axBad 记 7 天，
/// 应用更新后留一次重探机会）。怪应用只需第一次摸索，之后直走对路。
private func anchorProfile(for bid: String) -> (chan: String, axBad: Bool) {
    let all = UserDefaults.standard.dictionary(forKey: "SenbaoAppProfiles")
        as? [String: [String: Any]] ?? [:]
    guard let d = all[bid] else { return ("", false) }
    var bad = false
    if let t = d["axBadAt"] as? Double,
       Date().timeIntervalSince(Date(timeIntervalSince1970: t)) < 7 * 86400 {
        bad = true
    }
    return (d["chan"] as? String ?? "", bad)
}

private func saveAnchorProfile(_ bid: String, chan: String? = nil,
                               axBad: Bool = false) {
    guard !bid.isEmpty else { return }
    var all = UserDefaults.standard.dictionary(forKey: "SenbaoAppProfiles")
        as? [String: [String: Any]] ?? [:]
    var d = all[bid] ?? [:]
    var changed = false
    if let chan = chan, d["chan"] as? String != chan {
        d["chan"] = chan
        changed = true
    }
    if axBad {
        d["axBadAt"] = Date().timeIntervalSince1970
        changed = true
    }
    guard changed else { return }
    all[bid] = d
    UserDefaults.standard.set(all, forKey: "SenbaoAppProfiles")
}

/// 光标矩形可信度校验：行高应在 5~60 之间（Chrome 的近零尘埃矩形
/// 高度为 0、Muse 应用的假矩形高度为 1，都过不了），左端不在屏幕
/// 最左 0.5 点内（尘埃 x≈0.4），且落在某块屏幕范围内。
private func caretRectSane(_ r: NSRect) -> Bool {
guard r.height >= 5, r.height <= 60, r.minX > 0.5 else { return false }
let p = NSPoint(x: r.minX, y: r.minY - 2)
return NSScreen.screens.contains {
$0.frame.insetBy(dx: -80, dy: -80).contains(p)
}
}

/// 【诊断】给慢调用计时：超过 50ms 才记一行，定位哪个客户端调用在卡。
private func timed<T>(_ label: String, _ body: () -> T) -> T {
let t0 = CACurrentMediaTime()
let r = body()
let ms = (CACurrentMediaTime() - t0) * 1000
if ms > 50 { senbaoLog("slow \(label): \(Int(ms))ms") }
return r
}

private func anchorPoint(client: IMKTextInput) -> (topLeft: NSPoint, flipY: CGFloat) {
let bid = NSWorkspace.shared.frontmostApplication?.bundleIdentifier ?? ""
let prof = anchorProfile(for: bid)
let axOK = !prof.axBad
var range = client.markedRange()
if range.location == NSNotFound { range = client.selectedRange()}
if range.location != NSNotFound {
if prof.chan == "lineRect" {
var plr = NSRect.zero
_ = timed("lineRect") { client.attributes(forCharacterIndex: range.location, lineHeightRectangle: &plr) }
if caretRectSane(plr) {
senbaoLog("anchor via lineRect (learned)")
return (NSPoint(x: plr.minX, y: plr.minY - 2), plr.maxY + 4)
}
}
let rect = timed("firstRect") { client.firstRect(forCharacterRange: range, actualRange: nil) }
let appName = NSWorkspace.shared.frontmostApplication?.localizedName ?? "?"
senbaoLog("anchor firstRect app=\(appName) marked=\(client.markedRange().location),\(client.markedRange().length) sel=\(client.selectedRange().location),\(client.selectedRange().length) rect=(\(Int(rect.minX)),\(Int(rect.minY)),\(Int(rect.width))x\(Int(rect.height)))")
if caretRectSane(rect) {
saveAnchorProfile(bid, chan: "firstRect")
senbaoLog("anchor via firstRect")
return (NSPoint(x: rect.minX, y: rect.minY - 2), rect.maxY + 4)
}
// firstRect 不可信时问「行高矩形」这条备用通道：实测 Muse 应用
// （firstRect 给文档坐标 (0,65117)）与 Chrome（firstRect 给近零尘埃）
// 都在 attributes(forCharacterIndex:lineHeightRectangle:) 里给真坐标。
var lr = NSRect.zero
_ = timed("lineRect") { client.attributes(forCharacterIndex: range.location, lineHeightRectangle: &lr) }
senbaoLog("anchor lineRect app=\(appName) idx=\(range.location) rect=(\(Int(lr.minX)),\(Int(lr.minY)),\(Int(lr.width))x\(Int(lr.height)))")
if caretRectSane(lr) {
saveAnchorProfile(bid, chan: "lineRect")
senbaoLog("anchor via lineRect")
return (NSPoint(x: lr.minX, y: lr.minY - 2), lr.maxY + 4)
}
// 有的应用（如 QQ 聊天框）只肯回答索引 0 处：组字不在文档开头时，
// 退而问文档首字的位置。仅限短文档（聊天框/搜索框这类，≤500 字），
// 长文档编辑器里首字可能离光标很远，不能这么锚。
if range.location > 0, client.length() <= 500 {
var lr0 = NSRect.zero
_ = timed("lineRect0") { client.attributes(forCharacterIndex: 0, lineHeightRectangle: &lr0) }
senbaoLog("anchor lineRect0 rect=(\(Int(lr0.minX)),\(Int(lr0.minY)),\(Int(lr0.width))x\(Int(lr0.height)))")
if caretRectSane(lr0) {
// 防串台：QQ 在聊天框刚打第一个字时，会把搜索框的位置当作
// 文档首字位置报回来。刚点过鼠标（30 秒内、同应用）时，首字矩形
// 的 y 与点击点差超过 100 点就不可信，宁可掉到点击兜底。
var accept = true
if let ct = LastClickState.time, let cp = LastClickState.point,
   Date().timeIntervalSince(ct) < 30,
   NSWorkspace.shared.frontmostApplication?.processIdentifier
       == LastClickState.pid,
   abs(lr0.minY - cp.y) > 100 {
    senbaoLog("anchor lineRect0 rejected: rect y=\(Int(lr0.minY)) vs click y=\(Int(cp.y))")
    accept = false
}
if accept {
saveAnchorProfile(bid, chan: "lineRect0")
senbaoLog("anchor via lineRect0")
return (NSPoint(x: lr0.minX, y: lr0.minY - 2), lr0.maxY + 4)
}
}
}
if rect != .zero {
let p = NSPoint(x: rect.minX, y: rect.minY - 2)
let onScreen = NSScreen.screens.contains(where: {
$0.frame.insetBy(dx: -80, dy: -80).contains(p)
})
if onScreen && rect.minX == 0 {
if axOK, let ax = timed("ax") { axCaretRect() } {
senbaoLog("anchor via AX: (\(Int(ax.minX)),\(Int(ax.minY)))")
return (NSPoint(x: ax.minX, y: ax.minY - 2), ax.maxY + 4)
}
let mouse = NSEvent.mouseLocation
senbaoLog("anchor x=0 suspect -> keep y, mouse x=\(Int(mouse.x))")
return (NSPoint(x: mouse.x, y: p.y), rect.maxY + 4)
}
senbaoLog("anchor rejected: (\(Int(p.x)),\(Int(p.y)))")
}
}
if axOK, let ax = timed("ax") { axCaretRect() } {
senbaoLog("anchor via AX (no rect): (\(Int(ax.minX)),\(Int(ax.minY)))")
saveAnchorProfile(bid, chan: "ax")
return (NSPoint(x: ax.minX, y: ax.minY - 2), ax.maxY + 4)
}
if let click = lastClickAnchor() {
senbaoLog("anchor via last click: (\(Int(click.topLeft.x)),\(Int(click.topLeft.y)))")
return click
}
let mouse = NSEvent.mouseLocation
return (NSPoint(x: mouse.x, y: mouse.y - 20), mouse.y + 16)
}

/// 最近点击兜底：给既不给真 firstRect、编辑器又不在无障碍树里的
/// 应用（如 Muse 桌面端）定位候选框。用户点进输入框的那一下，
/// 点击点就在光标附近。只认同一应用、30 分钟内的点击。
private func lastClickAnchor() -> (topLeft: NSPoint, flipY: CGFloat)? {
guard let t = LastClickState.time, let p = LastClickState.point else {
    senbaoLog("anchor click: none recorded")
    return nil
}
let age = Date().timeIntervalSince(t)
let frontPid = NSWorkspace.shared.frontmostApplication?.processIdentifier ?? -1
guard age < 1800, frontPid == LastClickState.pid else {
    senbaoLog("anchor click rejected: age=\(Int(age))s clickPid=\(LastClickState.pid) frontPid=\(frontPid) point=(\(Int(p.x)),\(Int(p.y)))")
    return nil
}
return (NSPoint(x: p.x, y: p.y - 26), p.y + 20)
}

/// 无障碍（AX）真光标矩形，给 firstRect 靠不住的客户端兜底：
/// Chromium 的 AX 树里，聚焦文本元素的选区边界就是屏幕上的真光标位置。
/// 坐标转换：AX 是主屏左上原点、y 向下；AppKit 是左下原点、y 向上。
/// 需要「辅助功能」授权（AXIsProcessTrusted），没授权或取不到返回 nil。
private var axCachedElement: AXUIElement? = nil
private var axCachedPid: pid_t = 0
/// 整树搜索无果的应用与时间：30 秒内不再重复整树遍历，
/// 免得在 AX 盲区应用里每个按键都白走几百个节点。
private var axFruitlessAt: [pid_t: Date] = [:]
/// AX 整体失败过的应用与时间：60 秒内不再碰 AX。有些应用（如 QQ）
/// 对 AX 查询不回应，单次调用会撞满约 3 秒的系统超时，逐键触发
/// 就会把输入卡死；失败一次就长时间绕行，靠 lineRect/点击兜底。
private var axFailedAt: [pid_t: Date] = [:]
private var axDumpedPid: pid_t = 0

/// AX 取真光标矩形，三级尝试：
/// 1) 缓存的文本元素（同应用内上次找到的）直接问选区边界；
/// 2) 应用报告的「聚焦元素」走标准路径（原生应用一般在这一步就成）；
/// 3) 遍历聚焦窗口的子树找真正的文本元素——有些应用（如 Muse 桌面端）
///    报告的聚焦元素是按钮/分组，编辑器并不在那条链上，只能自己找：
///    找到支持选区的元素用其光标边界，只找到文本框本体就用它的边框底沿。
private func axCaretRect() -> NSRect? {
    guard let app = NSWorkspace.shared.frontmostApplication else { return nil }
    let pid = app.processIdentifier
    if let last = axFailedAt[pid],
       Date().timeIntervalSince(last) < 60 {
        return nil
    }
    let r = axCaretRectImpl()
    if r == nil {
        axFailedAt[pid] = Date()
        if AXIsProcessTrusted(), let bid = app.bundleIdentifier {
            saveAnchorProfile(bid, axBad: true)
        }
    }
    return r
}

private func axCaretRectImpl() -> NSRect? {
    guard AXIsProcessTrusted() else { return nil }
    guard let app = NSWorkspace.shared.frontmostApplication else { return nil }
    let pid = app.processIdentifier
    if axCachedPid == pid, let el = axCachedElement,
       let r = axBounds(of: el) {
        return r
    }
    let appEl = AXUIElementCreateApplication(pid)
    // 把单次 AX 调用的等待上限从系统默认约 3 秒压到 0.25 秒：
    // 对方主线程不回应时，最多卡一下而不是把输入冻住数秒。
    AXUIElementSetMessagingTimeout(appEl, 0.25)
    var focusedRef: CFTypeRef?
    if AXUIElementCopyAttributeValue(appEl, kAXFocusedUIElementAttribute as CFString,
                                     &focusedRef) == .success,
       let focused = focusedRef {
        let el = focused as! AXUIElement
        if let r = axBounds(of: el) {
            axCachedElement = el
            axCachedPid = pid
            return r
        }
        senbaoLog("ax: focused element has no caret bounds, searching tree")
    }
    var winRef: CFTypeRef?
    guard AXUIElementCopyAttributeValue(appEl, "AXFocusedWindow" as CFString,
                                        &winRef) == .success,
          let win = winRef else {
        senbaoLog("ax: no focused window")
        return nil
    }
    if let last = axFruitlessAt[pid],
       Date().timeIntervalSince(last) < 30 {
        return nil
    }
    if let (el, r) = axSearchText(root: win as! AXUIElement, pid: pid) {
        axCachedElement = el
        axCachedPid = pid
        axFruitlessAt[pid] = nil
        return r
    }
    axFruitlessAt[pid] = Date()
    return nil
}

/// 问元素的选区边界（真光标矩形），AX 坐标转 AppKit 坐标；失败返回 nil。
/// 元素的当前选区（AX 原始 CFRange），不支持选区的元素返回 nil。
private func axSelectedRange(of el: AXUIElement) -> CFRange? {
    var rangeRef: CFTypeRef?
    guard AXUIElementCopyAttributeValue(el, kAXSelectedTextRangeAttribute as CFString,
                                        &rangeRef) == .success,
          let rangeRef = rangeRef else { return nil }
    var range = CFRange(location: 0, length: 0)
    guard AXValueGetValue(rangeRef as! AXValue, .cfRange, &range) else { return nil }
    return range
}

/// 元素的文本值（编辑器里装着的字），没有文本值的元素返回 nil。
private func axValue(of el: AXUIElement) -> String? {
    var ref: CFTypeRef?
    guard AXUIElementCopyAttributeValue(el, kAXValueAttribute as CFString,
                                        &ref) == .success else { return nil }
    return ref as? String
}

/// 问元素的选区边界（真光标矩形），AX 坐标转 AppKit 坐标；失败返回 nil。
/// 注意拒绝退化矩形：WebKit 对没在用的文本框会返回高度 0 的假边界
/// （实测 (0,1073,0,0)），真光标行高不会小于 2。
private func axBounds(of el: AXUIElement) -> NSRect? {
    guard let range = axSelectedRange(of: el) else { return nil }
    var query = CFRange(location: range.location, length: max(range.length, 1))
    guard let queryValue = AXValueCreate(.cfRange, &query) else { return nil }
    var boundsRef: CFTypeRef?
    guard AXUIElementCopyParameterizedAttributeValue(el,
          kAXBoundsForRangeParameterizedAttribute as CFString,
          queryValue, &boundsRef) == .success,
          let boundsRef = boundsRef else { return nil }
    var rect = CGRect.zero
    guard AXValueGetValue(boundsRef as! AXValue, .cgRect, &rect),
          rect.height >= 2 else { return nil }
    guard let main = NSScreen.screens.first else { return nil }
    return NSRect(x: rect.origin.x,
                  y: main.frame.height - rect.origin.y - rect.height,
                  width: rect.width, height: rect.height)
}

/// 元素的边框（AX 坐标）转 AppKit 坐标。
private func axFrame(of el: AXUIElement) -> NSRect? {
    var posRef: CFTypeRef?
    var sizeRef: CFTypeRef?
    guard AXUIElementCopyAttributeValue(el, "AXPosition" as CFString, &posRef) == .success,
          let posRef = posRef,
          AXUIElementCopyAttributeValue(el, "AXSize" as CFString, &sizeRef) == .success,
          let sizeRef = sizeRef else { return nil }
    var pos = CGPoint.zero
    var size = CGSize.zero
    guard AXValueGetValue(posRef as! AXValue, .cgPoint, &pos),
          AXValueGetValue(sizeRef as! AXValue, .cgSize, &size),
          size.width > 0, size.height > 0 else { return nil }
    guard let main = NSScreen.screens.first else { return nil }
    return NSRect(x: pos.x,
                  y: main.frame.height - pos.y - size.height,
                  width: size.width, height: size.height)
}

/// 深度遍历子树找文本元素：支持选区的最优先（真光标），
/// 其次用「获得焦点的文本框」边框。每应用只完整记录一次树形速写。
private struct AxCand {
    let el: AXUIElement
    let role: String
    let frame: NSRect?
    let bounds: NSRect?
    let valueLen: Int
    let rangeLoc: Int
    let focused: Bool
    var score: Int
}

/// 遍历子树收集所有「像编辑器」的元素并打分，挑出真正的那个。
/// 教训（v2/v3）：页面里可以有多个文本框（侧栏搜索框也在），
/// WebKit 还会把整页容器链都打上焦点标记，「在链内」区分不了谁是谁。
/// 真编辑器有个谁也冒充不了的特征：组字时它里面装着当前组字串，
/// 且选区位置随打字推进。据此打分：值含组字串 ≫ 值非空 ≫ 选区>0 ≫ 有真边界，
/// 同分比边框面积（编辑器总是大的那个）。
private func axSearchText(root: AXUIElement, pid: pid_t) -> (AXUIElement, NSRect)? {
    let dump = axDumpedPid != pid
    if dump { axDumpedPid = pid }
    var sketch: [String] = []
    var cands: [AxCand] = []
    var stack: [(AXUIElement, Int)] = [(root, 0)]
    var visited = 0
    while let (el, depth) = stack.popLast() {
        visited += 1
        if visited > 800 { break }
        var role = "?"
        var roleRef: CFTypeRef?
        if AXUIElementCopyAttributeValue(el, kAXRoleAttribute as CFString, &roleRef) == .success,
           let r = roleRef as? String { role = r }
        var focused = false
        var focRef: CFTypeRef?
        if AXUIElementCopyAttributeValue(el, "AXFocused" as CFString, &focRef) == .success,
           let f = focRef as? Bool { focused = f }
        if dump && sketch.count < 60 {
            sketch.append(String(repeating: " ", count: depth) + role + (focused ? "*" : ""))
        }
        let textish = (role == "AXTextArea" || role == "AXTextField")
        let range = axSelectedRange(of: el)
        if textish || range != nil {
            let bounds = axBounds(of: el)
            if textish || bounds != nil {
                let value = axValue(of: el)
                var score = 0
                if textish { score += 5 }
                if focused { score += 20 }
                if let v = value, !v.isEmpty {
                    score += 100
                    if !composition.isEmpty && v.contains(composition) { score += 1000 }
                }
                if let r = range, r.location > 0 { score += 50 }
                if bounds != nil { score += 10 }
                let cand = AxCand(el: el, role: role,
                                  frame: axFrame(of: el), bounds: bounds,
                                  valueLen: value?.count ?? -1,
                                  rangeLoc: range?.location ?? -1,
                                  focused: focused,
                                  score: score)
                senbaoLog("ax: cand#\(cands.count) role=\(role) frame=\(String(describing: cand.frame)) bounds=\(String(describing: bounds)) valLen=\(cand.valueLen) rangeLoc=\(cand.rangeLoc) score=\(score)")
                cands.append(cand)
            }
        }
        if depth < 20 {
            var kidsRef: CFTypeRef?
            if AXUIElementCopyAttributeValue(el, "AXChildren" as CFString, &kidsRef) == .success,
               let kids = kidsRef as? [AXUIElement] {
                for k in kids.reversed() { stack.append((k, depth + 1)) }
            }
        }
    }
    if dump { senbaoLog("ax tree sketch (visited=\(visited)):\n" + sketch.joined(separator: "\n")) }
    guard !cands.isEmpty else {
        senbaoLog("ax: tree search found nothing (visited=\(visited))")
        return nil
    }
    let credible = cands.filter { $0.bounds != nil || $0.score >= 100 || $0.focused }
    guard !credible.isEmpty else {
        senbaoLog("ax: no credible candidate among \(cands.count), falling through")
        return nil
    }
    let best = credible.max { a, b in
        if a.score != b.score { return a.score < b.score }
        let aa = (a.frame?.width ?? 0) * (a.frame?.height ?? 0)
        let bb = (b.frame?.width ?? 0) * (b.frame?.height ?? 0)
        return aa < bb
    }!
    if let b = best.bounds {
        senbaoLog("ax: tree winner role=\(best.role) by bounds \(b)")
        return (best.el, b)
    }
    if let f = best.frame {
        senbaoLog("ax: tree winner role=\(best.role) by frame \(f)")
        return (best.el, f)
    }
    senbaoLog("ax: tree winner has neither bounds nor frame")
    return nil
}

private func showTempIndicator(client: IMKTextInput) {
let anchor = anchorPoint(client: client)
candidateWindow.show(
items: [], selected: 0, tempPinyin: true,
anchorTopLeft: anchor.topLeft, flipY: anchor.flipY)
}

// MARK: - 选词 / 上屏 / 取消

private func selectCandidate(at index: Int, client: IMKTextInput) {
guard index >= 0 && index < pageCandidates.count else { return}
commit(text: pageCandidates[index].text, client: client)
}

/// 上屏一个候选并触发学习；临时拼音中则选后自动退出（回混打）。
private func commit(text: String, client: IMKTextInput) {
let input = composition
client.insertText(text, replacementRange: currentMarkedRange(client: client))
if boolDefault(DefaultsKey.learning) {
PureIME.shared.learn(input: input, text: text)
}
resetComposition()
if PureIME.shared.tempPinyinActive {
PureIME.shared.tempEnd()
}
candidateWindow.hide()
}

/// 回车行为：组字字母串原文上屏。
private func commitRaw(client: IMKTextInput) {
client.insertText(composition, replacementRange: currentMarkedRange(client: client))
resetComposition()
if PureIME.shared.tempPinyinActive {
PureIME.shared.tempEnd()
}
candidateWindow.hide()
}

private func cancelComposition(client: IMKTextInput) {
clearMarkedText(client: client)
resetComposition()
if PureIME.shared.tempPinyinActive {
PureIME.shared.tempEnd()
}
candidateWindow.hide()
}

private func resetComposition() {
composition = ""
page = 0
pageCandidates = []
total = 0
selectedIndex = 0
}

// MARK: - 翻页与高亮移动

private func flipPage(delta: Int, client: IMKTextInput) {
guard total > 0 else { return}
let maxPage = (total - 1) / pageSize
let newPage = min(max(page + delta, 0), maxPage)
guard newPage != page else { return}
page = newPage
selectedIndex = 0
refreshCandidates(client: client)
}

private func moveSelection(delta: Int, client: IMKTextInput) {
guard total > 0 else { return}
var global = page * pageSize + selectedIndex + delta
if global < 0 { global = 0}
if global >= total { global = total - 1}
let newPage = global / pageSize
selectedIndex = global % pageSize
if newPage != page {
page = newPage
refreshCandidates(client: client)
} else if !pageCandidates.isEmpty {
let anchor = anchorPoint(client: client)
candidateWindow.show(
items: pageCandidates.map { (text: $0.text, wubi: $0.wubi) },
selected: selectedIndex,
tempPinyin: PureIME.shared.tempPinyinActive,
anchorTopLeft: anchor.topLeft, flipY: anchor.flipY)
}
}

// MARK: - 标点

/// 中文标点开时的全角映射（克制版：不做引号配对状态机）。
private func fullwidthPunctuation(_ ch: Character) -> String? {
guard chinesePunctuation else { return nil}
switch ch {
case ",": return "，"
case ".": return "。"
case "?": return "？"
case "!": return "！"
case ":": return "："
case "(": return "（"
case ")": return "）"
case "[": return ""
case "<": return "《"
case ">": return "》"
case "\\": return "、"
default: return nil
}
}

// MARK: - 输入法菜单（模式 / 简繁 / 标点）

override func menu() -> NSMenu! {
let engine = PureIME.shared
let menu = NSMenu(title: "森宝输入法")

// 不自加标题行：系统展开本输入法菜单时已自带一行「森宝输入法」，
// 自加会重复成两行（用户 2026-12-01 指出）。

let mixed = NSMenuItem(title: "五笔拼音混打", action: #selector(menuSetMixed(_:)), keyEquivalent: "")
mixed.tag = 0
mixed.target = self
mixed.state = engine.getMode() == 0 ? .on : .off
menu.addItem(mixed)
let pinyin = NSMenuItem(title: "纯拼音", action: #selector(menuSetPinyin(_:)), keyEquivalent: "")
pinyin.tag = 1
pinyin.target = self
pinyin.state = engine.getMode() == 1 ? .on : .off
menu.addItem(pinyin)
menu.addItem(NSMenuItem.separator())

let simplified = NSMenuItem(title: "简体输出", action: #selector(menuSetSimplified(_:)), keyEquivalent: "")
simplified.tag = 0
simplified.target = self
simplified.state = engine.getScript() == 0 ? .on : .off
menu.addItem(simplified)
let traditional = NSMenuItem(title: "繁体输出", action: #selector(menuSetTraditional(_:)), keyEquivalent: "")
traditional.tag = 1
traditional.target = self
traditional.state = engine.getScript() == 1 ? .on : .off
menu.addItem(traditional)
menu.addItem(NSMenuItem.separator())

let punct = NSMenuItem(title: "中文标点", action: #selector(menuTogglePunctuation(_:)), keyEquivalent: "")
punct.target = self
punct.state = chinesePunctuation ? .on : .off
menu.addItem(punct)
menu.addItem(NSMenuItem.separator())

let settings = NSMenuItem(title: "设置…", action: #selector(menuOpenSettings(_:)), keyEquivalent: "")
settings.target = self
menu.addItem(settings)
// 菜单到此为止：「关于」窗口已去掉（内容并入设置窗口），
// 使用提示也在设置窗口（用户定：菜单追求极致简洁）。
return menu
}

// 每个菜单项一个独立动作、值写死在方法里，完全不读 sender：
// IMK 跨进程派发菜单动作时 sender 不可靠（实测读 tag 的版本点击不到达），
// 与「设置…」同款的无状态派发才稳。
@objc private func menuSetMixed(_ sender: Any?) {
setMode(0)
}

@objc private func menuSetPinyin(_ sender: Any?) {
setMode(1)
}

@objc private func menuSetSimplified(_ sender: Any?) {
setScript(0)
}

@objc private func menuSetTraditional(_ sender: Any?) {
setScript(1)
}

@objc private func menuTogglePunctuation(_ sender: NSMenuItem) {
chinesePunctuation.toggle()
}

@objc private func menuOpenSettings(_ sender: NSMenuItem) {
SettingsWindow.shared.show()
}

private func setMode(_ mode: Int) {
senbaoLog("setMode -> \(mode)")
UserDefaults.standard.set(mode, forKey: DefaultsKey.mode)
PureIME.shared.setMode(mode)
}

private func setScript(_ script: Int) {
senbaoLog("setScript -> \(script)")
UserDefaults.standard.set(script, forKey: DefaultsKey.script)
PureIME.shared.setScript(script)
}
}
