// PureIMEFFI.swift — 森宝输入法引擎的 Swift 封装（全局单例）。
//
// 引擎只有一个实例：词库约 4.47MB + 简繁表，进程内共享即可；
// 每个输入会话（IMKInputController 实例）只维护自己的组字状态。
// 引擎创建失败时 available == false，外壳对所有按键放行（不吞键、不崩溃）。

import Foundation

/// 诊断日志：开发期写 /tmp/senbao-debug.log 并打 stderr，逐键落盘。
/// 发行版清理（2026-12-02）：保留函数为空实现——全部调用点保留，
/// 但不再产生任何日志 I/O（不写文件、不打 stderr）。
func senbaoLog(_ msg: String) {
    // 发行版：日志关闭（空实现）。排查问题时临时改为写
    // /tmp/senbao-debug.log + stderr，定位后改回。
}

struct IMECandidate {
    let text: String
    let source: String // "wubi" | "pinyin"
    let exact: Bool
    let wubi: String // 五笔 86 编码（候选窗显示用，无码为空串）
}

struct IMEQueryResult {
    let total: Int
    let candidates: [IMECandidate]
}

final class PureIME {
    static let shared = PureIME()

    private var handle: OpaquePointer?

    var available: Bool { handle != nil }

    /// 临时拼音状态（由引擎侧持有，见 ffi.rs 约定）。
    var tempPinyinActive: Bool {
        guard let h = handle else { return false }
        return pureime_temp_active(h) != 0
    }

    private init() {
        handle = Self.createHandle()
        senbaoLog("engine available: \(handle != nil)")
    }

    deinit {
        if let h = handle { pureime_destroy(h) }
    }

    /// 按当前词库文件建引擎实例，init 与热重载共用：
    /// 词库优先用自动更新下载的新版（完整且比包内新时），否则包内版；
    /// 用户词频只存本机：~/Library/Application Support/Senbao/user_freq.tsv
    private static func createHandle() -> OpaquePointer? {
        let bundle = Bundle.main
        guard let dictURL = DictUpdater.preferredDictURL(bundle: bundle) else {
            senbaoLog("dict.bin NOT FOUND in bundle")
            return nil
        }
        senbaoLog("dict: \(dictURL.path)")
        let convertURL = bundle.url(forResource: "convert", withExtension: nil)
        var freqPath: String? = nil
        if let appSupport = FileManager.default.urls(
            for: .applicationSupportDirectory, in: .userDomainMask).first {
            let dir = appSupport.appendingPathComponent("Senbao", isDirectory: true)
            try? FileManager.default.createDirectory(
                at: dir, withIntermediateDirectories: true)
            freqPath = dir.appendingPathComponent("user_freq.tsv").path
        }
        return pureime_create(dictURL.path, convertURL?.path, freqPath)
    }

    /// 词库热重载：新词库下载完成后调用，进程不重启、新词即刻可用
    /// （用户不会为了输入法更新专门重启，设计上就不该要求重启）。
    /// 模式/字形/临时拼音状态先存后恢复；用户词频每次学习都写盘，
    /// 引擎重建时自动读回，不丢。须在主线程调用（与控制器同线程）。
    func reloadDict() {
        let oldMode = getMode()
        let oldScript = getScript()
        let oldTemp = tempPinyinActive
        if let h = handle { pureime_destroy(h) }
        handle = Self.createHandle()
        if handle != nil {
            setMode(oldMode)
            setScript(oldScript)
            if oldTemp { tempBegin() }
        }
        senbaoLog("engine reloaded: \(handle != nil)")
    }

    /// 分页查询。page 从 0 起，pageSize 一般为 9。
    func query(input: String, page: Int, pageSize: Int) -> IMEQueryResult {
        guard let h = handle, page >= 0, pageSize > 0 else {
            return IMEQueryResult(total: 0, candidates: [])
        }
        guard let raw = pureime_query(h, input, UInt32(page), UInt32(pageSize)) else {
            return IMEQueryResult(total: 0, candidates: [])
        }
        defer { pureime_free_string(raw) }
        let json = String(cString: raw)
        guard let data = json.data(using: .utf8),
              let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
        else {
            return IMEQueryResult(total: 0, candidates: [])
        }
        let total = obj["total"] as? Int ?? 0
        var cands: [IMECandidate] = []
        if let list = obj["candidates"] as? [[String: Any]] {
            for item in list {
                guard let text = item["text"] as? String else { continue }
                cands.append(IMECandidate(
                    text: text,
                    source: item["source"] as? String ?? "",
                    exact: item["exact"] as? Bool ?? false,
                    wubi: item["wubi"] as? String ?? ""))
            }
        }
        return IMEQueryResult(total: total, candidates: cands)
    }

    func learn(input: String, text: String) {
        guard let h = handle else { return }
        _ = pureime_learn(h, input, text)
    }

    /// 模式：0 = 五笔拼音混打，1 = 纯拼音。
    func setMode(_ mode: Int) {
        guard let h = handle else { return }
        pureime_set_mode(h, UInt8(mode))
    }

    func getMode() -> Int {
        guard let h = handle else { return 0 }
        return Int(pureime_get_mode(h))
    }

    /// 字形：0 = 简体，1 = 繁体。
    func setScript(_ script: Int) {
        guard let h = handle else { return }
        pureime_set_script(h, UInt8(script))
    }

    func getScript() -> Int {
        guard let h = handle else { return 0 }
        return Int(pureime_get_script(h))
    }

    func tempBegin() {
        guard let h = handle else { return }
        senbaoLog("tempBegin")
        pureime_temp_begin(h)
    }

    func tempEnd() {
        guard let h = handle else { return }
        senbaoLog("tempEnd")
        pureime_temp_end(h)
    }
}
