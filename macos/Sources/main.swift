// main.swift — 森宝输入法进程入口。
//
// 输入法不是普通 app：系统（Text Services Manager）按需拉起本进程，
// 这里建一个 IMKServer 等连接，然后跑 NSApplication 事件循环。
// 本 bundle 内有且仅有一个 IMKInputController 子类
// （SenbaoInputController），IMKServer 连接时自动实例化它。
//
// 特殊模式：以 `--register` 启动时不做输入法，只把自己登记进系统
// 输入源数据库并启用默认模式，然后退出（同类开源输入法 Squirrel /
// Druti 的安装器都走这条路：由 app 本体调用登记 API，而不是外部脚本）。

import AppKit
import Carbon
import CoreServices
import InputMethodKit

if CommandLine.arguments.contains("--register") {
    let bundleURL = Bundle.main.bundleURL
    _ = LSRegisterURL(bundleURL as CFURL, true)
    _ = TISRegisterInputSource(bundleURL as CFURL)

    let modeID = "net.mrben.inputmethod.Senbao.Hans"
    func sourceID(_ s: TISInputSource) -> String {
        guard let p = TISGetInputSourceProperty(s, kTISPropertyInputSourceID) else { return "" }
        return Unmanaged<CFString>.fromOpaque(p).takeUnretainedValue() as String
    }
    var mode: TISInputSource? = nil
    for _ in 0..<10 {
        let all = TISCreateInputSourceList(nil, true).takeRetainedValue() as! [TISInputSource]
        let hits = all.filter { sourceID($0).lowercased().contains("senbao") }
        mode = hits.first { sourceID($0) == modeID } ?? mode
        if mode != nil { break }
        Thread.sleep(forTimeInterval: 0.5)
    }
    if let m = mode {
        _ = TISEnableInputSource(m)
    }
    exit(0)
}

guard let connectionName = Bundle.main.infoDictionary?["InputMethodConnectionName"] as? String,
      let bundleIdentifier = Bundle.main.bundleIdentifier else {
    FileHandle.standardError.write("森宝输入法：Info.plist 缺 InputMethodConnectionName\n".data(using: .utf8)!)
    exit(1)
}

let server = IMKServer(name: connectionName, bundleIdentifier: bundleIdentifier)
if server == nil {
    FileHandle.standardError.write("森宝输入法：IMKServer 创建失败\n".data(using: .utf8)!)
    exit(1)
}
senbaoLog("IMKServer up: \(connectionName) / \(bundleIdentifier)")

// Shift 单击中/英切换：IMK 不投递 flagsChanged，靠全局事件监听。
// 启动时只在用户已明确勾选开启时才拉起，且不申请权限（申请只发生在
// 设置里勾选的那一刻）；已授权则静默生效，未授权保持关闭。
if UserDefaults.standard.object(forKey: "SenbaoShiftEnglish") as? Bool == true {
    ShiftTapMonitor.shared.start(requestAccess: false)
}

// 词库自动更新：以安装时间为锚、每月查一次（各机错峰），只下行拉取，
// 下载完成即热重载生效；设置里点词库版本号可随时手动检查。静默失败（离线优先）
DictUpdater.checkIfNeeded()

NSApplication.shared.run()
