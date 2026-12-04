// ShiftTapMonitor.swift — 全局 Shift 单击监听（CGEventTap）
//
// 本机（macOS 27）的 IMK 不给输入法投递 flagsChanged（实测 484 个按键
// 事件全是 keyDown），所以 Shift 单击在控制器里永远收不到。改走系统级
// 事件监听：listenOnly 只观察不拦截，监听 flagsChanged 与 keyDown。
// Shift 干净单击（按下到松开之间没按任何别的键、没混其它修饰键）→
// 翻转全局中/英状态 EnglishModeState；各会话控制器在下一次按键时察觉
// 变化并同步（收尾组字＋闪「英/中」牌，见控制器 handle 开头）。
//
// 权限：监听键盘事件需要「输入监控」授权（系统设置 → 隐私与安全性 →
// 输入监控里加 SenbaoIME）。申请时机（2026-12-02 用户定）：装好默认不
// 监听、不申请；用户在设置里勾选「Shift 单击临时切换英文」的那一刻才
// 申请。启动时只在「已勾选且已授权」时静默拉起。未授权时 tap 建不
// 起来：本功能静默关闭，其余输入功能完全不受影响。

import AppKit
import CoreGraphics

/// 进程级中/英状态：事件监听写、所有会话控制器读。
enum EnglishModeState {
    static var on = false
}

/// 最近一次鼠标左键点击（AppKit 屏幕坐标）：事件监听写、控制器读。
/// 用途：有些应用（如 Muse 桌面端）既不给 firstRect 真坐标、
/// 编辑器也不出现在无障碍树里，光标位置无从得知；但用户点进输入框
/// 的那一下，点击点就在光标附近——候选框定位的最后兜底（见控制器
/// anchorPoint）。注意监听只在 Shift 临时英文开启时存在，该功能
/// 关着时此状态为空，兜底自动退回鼠标当前位置。
enum LastClickState {
    static var point: NSPoint? = nil
    static var pid: pid_t = 0
    static var time: Date? = nil
}

private func senbaoTapCallback(proxy: CGEventTapProxy, type: CGEventType,
                               event: CGEvent, userInfo: UnsafeMutableRawPointer?) -> Unmanaged<CGEvent>? {
    ShiftTapMonitor.shared.handleTap(type: type, event: event)
    return nil
}

final class ShiftTapMonitor {
    static let shared = ShiftTapMonitor()

    /// 系统当前是否已授予「输入监控」（只查不申请、不弹窗）。
    static var listenAccessGranted: Bool { CGPreflightListenEventAccess() }

    /// 事件监听是否已建起来（功能实际生效中）。
    var isActive: Bool { tap != nil }

    private var tap: CFMachPort?
    private var runLoopSource: CFRunLoopSource?
    private var shiftDown = false
    private var tapClean = false // 本次 Shift 按下是否仍是「干净单击」

    /// requestAccess 为 true 时（用户刚在设置里勾选）未授权就向系统申请，
    /// 会弹系统的输入监控授权窗；为 false 时（启动时拉起）只静默检查，
    /// 已授权才建 tap，绝不弹窗。
    func start(requestAccess: Bool) {
        if tap != nil { return }
        if !CGPreflightListenEventAccess() {
            if requestAccess {
                senbaoLog("shiftTap: listen-event access not granted, requesting")
                CGRequestListenEventAccess()
            } else {
                senbaoLog("shiftTap: not granted, staying off (no prompt at launch)")
                return
            }
        }
        let mask: CGEventMask = (1 << CGEventType.flagsChanged.rawValue)
            | (1 << CGEventType.keyDown.rawValue)
            | (1 << CGEventType.leftMouseDown.rawValue)
        guard let t = CGEvent.tapCreate(tap: .cgSessionEventTap,
                                        place: .headInsertEventTap,
                                        options: .listenOnly,
                                        eventsOfInterest: mask,
                                        callback: senbaoTapCallback,
                                        userInfo: nil) else {
            senbaoLog("shiftTap: tapCreate failed (permission?)")
            return
        }
        tap = t
        let src = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, t, 0)
        runLoopSource = src
        CFRunLoopAddSource(CFRunLoopGetMain(), src, .commonModes)
        CGEvent.tapEnable(tap: t, enable: true)
        senbaoLog("shiftTap: event tap up")
    }

    /// 用户在设置里取消勾选时调用：摘掉 tap，停止监听。
    func stop() {
        guard let t = tap else { return }
        CGEvent.tapEnable(tap: t, enable: false)
        if let src = runLoopSource {
            CFRunLoopRemoveSource(CFRunLoopGetMain(), src, .commonModes)
            runLoopSource = nil
        }
        CFMachPortInvalidate(t)
        tap = nil
        shiftDown = false
        tapClean = false
        senbaoLog("shiftTap: event tap down")
    }

    fileprivate func handleTap(type: CGEventType, event: CGEvent) {
        // 监听被系统超时禁用时重新启用
        if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {
            if let t = tap { CGEvent.tapEnable(tap: t, enable: true) }
            return
        }
        if type == .leftMouseDown {
            let loc = event.location
            if let main = NSScreen.screens.first {
                LastClickState.point = NSPoint(x: loc.x,
                                               y: main.frame.height - loc.y)
                LastClickState.pid =
                    NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0
                LastClickState.time = Date()
            }
            return
        }
        if type == .keyDown {
            // Shift 按住期间按了任何别的键（Shift+字母等）→ 不是单击
            if shiftDown { tapClean = false }
            return
        }
        guard type == .flagsChanged else { return }
        let code = event.getIntegerValueField(.keyboardEventKeycode)
        let flags = event.flags
        if code == 56 || code == 60 { // 左 / 右 Shift
            if flags.contains(.maskShift) && !shiftDown {
                shiftDown = true
                tapClean = !flags.contains(.maskCommand) && !flags.contains(.maskControl)
                    && !flags.contains(.maskAlternate) && !flags.contains(.maskSecondaryFn)
            } else if !flags.contains(.maskShift) && shiftDown {
                shiftDown = false
                if tapClean { toggle() }
                tapClean = false
            }
        } else if shiftDown {
            // Shift 按住期间动了别的修饰键 → 组合键，不算单击
            tapClean = false
        }
    }

    private func toggle() {
        // 设置项「Shift 临时英文」关着时不切换（键名与控制器 DefaultsKey 一致）；
        // 未设置视为关（默认不开启，勾选时才申请授权并拉起监听）
        let enabled = UserDefaults.standard.object(forKey: "SenbaoShiftEnglish") as? Bool ?? false
        guard enabled else { return }
        EnglishModeState.on.toggle()
        senbaoLog("shiftTap: englishMode -> \(EnglishModeState.on)")
    }
}
