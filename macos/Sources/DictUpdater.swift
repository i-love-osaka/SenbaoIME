// DictUpdater.swift — 词库自动更新（只下行拉取，不上传任何数据）。
//
// 检查节奏（用户 2026-12-02 定）：以本机首次运行时间为锚，满一个月查一次
// https://ime.lovelyben.com/api/v1/update/check——每台机器的检查日由自己的
// 安装时间决定，天然错峰，不会所有用户集中在月初访问服务器。
// 清单里的词库 sha256 与本机在用词库不同 → 下载新词库、验 hash、
// 存到 Application Support/Senbao/dict.bin，下次进程启动时引擎优先用它。
// 全程静默：失败（没网、服务器未上线、hash 对不上）直接放弃，
// 本地词库照常工作，离线优先。

import Foundation
import CryptoKit

final class DictUpdater {
    private static let base = "https://ime.lovelyben.com"
    private static let anchorKey = "SenbaoInstallAnchor" // 首次运行时间（月度检查锚点）
    private static let nextCheckKey = "SenbaoNextDictCheck" // 下次应检查的时间
    private static let dictSHAKey = "SenbaoDictSHA256" // 已下载词库的 sha256（安装时记录）
    private static let dictVersionKey = "SenbaoDictVersion" // 在用词库的版本号（YYYYMM）
    static let bundledDictVersion = "202612" // 包内词库的版本（随发版时更新）

    /// 当前在用词库的版本号：检查更新时以服务器清单为准，未检查过用包内版本。
    static var currentDictVersion: String {
        UserDefaults.standard.string(forKey: dictVersionKey) ?? bundledDictVersion
    }
    /// Application Support/Senbao 目录（与 user_freq.tsv 同处）。
    static var supportDir: URL? {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)
            .first?.appendingPathComponent("Senbao", isDirectory: true)
    }

    static var downloadedDictURL: URL? {
        supportDir?.appendingPathComponent("dict.bin")
    }

    static func sha256(of url: URL) -> String? {
        guard let data = try? Data(contentsOf: url) else { return nil }
        return SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
    }

    /// 引擎选词库：下载版完整（hash 与记录一致）且比包内版新（mtime）→ 用下载版；
    /// 否则用包内版。这样装了新版 App（包内词库更新）不会被旧下载版压住。
    static func preferredDictURL(bundle: Bundle) -> URL? {
        let bundled = bundle.url(forResource: "dict", withExtension: "bin")
        if let dl = downloadedDictURL, let bundled,
           FileManager.default.fileExists(atPath: dl.path),
           let recorded = UserDefaults.standard.string(forKey: dictSHAKey),
           sha256(of: dl) == recorded,
           let dlDate = (try? FileManager.default.attributesOfItem(atPath: dl.path))?[.modificationDate] as? Date,
           let bdDate = (try? FileManager.default.attributesOfItem(atPath: bundled.path))?[.modificationDate] as? Date,
           dlDate > bdDate {
            return dl
        }
        return bundled
    }

    /// 进程启动后调用：按「安装锚点＋每月一次」判断是否到期，全程后台静默。
    /// 首装只记锚点不检查（包内词库即当月最新）；检查成功 → 下次顺延到
    /// 下一个月度点；失败 → 次日重试（占位在检查前先写好，防重复触发）。
    static func checkIfNeeded() {
        let d = UserDefaults.standard
        let now = Date()
        let anchorTs = d.double(forKey: anchorKey)
        if anchorTs <= 0 {
            d.set(now.timeIntervalSince1970, forKey: anchorKey)
            d.set(nextMonthly(after: now, anchor: now).timeIntervalSince1970,
                  forKey: nextCheckKey)
            return
        }
        let anchor = Date(timeIntervalSince1970: anchorTs)
        let nextTs = d.double(forKey: nextCheckKey)
        if nextTs > 0, now < Date(timeIntervalSince1970: nextTs) { return }
        d.set(now.addingTimeInterval(86400).timeIntervalSince1970, forKey: nextCheckKey)
        DispatchQueue.global(qos: .background).asyncAfter(deadline: .now() + 10) {
            check { outcome in
                if outcome != .failed {
                    UserDefaults.standard.set(
                        nextMonthly(after: Date(), anchor: anchor).timeIntervalSince1970,
                        forKey: nextCheckKey)
                }
            }
        }
    }

    /// 锚点起算、严格晚于 after 的下一个月度时间点。
    private static func nextMonthly(after: Date, anchor: Date) -> Date {
        var t = anchor
        while t <= after {
            t = Calendar.current.date(byAdding: .month, value: 1, to: t)
                ?? t.addingTimeInterval(30 * 86400)
        }
        return t
    }

    /// 一次检查的三种结果（设置窗口按钮要分别提示）。
    enum CheckOutcome { case upToDate, updated, failed }

    /// 设置窗口「检查更新」按钮用：立即检查一次，不受月度节奏限制。
    /// 成功（已是最新或已下好新版）后同样把月度检查顺延到下一个月度点。
    static func checkNow(completion: @escaping (CheckOutcome) -> Void) {
        check { outcome in
            if outcome != .failed {
                let d = UserDefaults.standard
                let anchorTs = d.double(forKey: anchorKey)
                if anchorTs > 0 {
                    let anchor = Date(timeIntervalSince1970: anchorTs)
                    d.set(nextMonthly(after: Date(), anchor: anchor).timeIntervalSince1970,
                          forKey: nextCheckKey)
                }
            }
            completion(outcome)
        }
    }

    private static func check(done: @escaping (CheckOutcome) -> Void) {
        guard let url = URL(string: base + "/api/v1/update/check") else { done(.failed); return }
        var req = URLRequest(url: url)
        req.timeoutInterval = 15
        URLSession.shared.dataTask(with: req) { data, _, _ in
            guard let data,
                  let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let dict = obj["dict"] as? [String: Any],
                  let remoteSHA = dict["sha256"] as? String,
                  let downloadPath = dict["download"] as? String
            else { done(.failed); return }
            // 清单里的版本号记下来，设置窗口显示的就是它（与在用词库一致）
            if let v = dict["version"] as? String {
                UserDefaults.standard.set(v, forKey: dictVersionKey)
            }
            guard let current = preferredDictURL(bundle: .main),
                  let localSHA = sha256(of: current) else { done(.failed); return }
            if localSHA == remoteSHA {
                senbaoLog("dict up to date")
                done(.upToDate)
                return
            }
            download(path: downloadPath, expectSHA: remoteSHA,
                     expectSize: dict["size_bytes"] as? Int) { ok in
                if ok {
                    // 下载完成即热重载引擎：不等重启、不等下次启动
                    DispatchQueue.main.async { PureIME.shared.reloadDict() }
                }
                done(ok ? .updated : .failed)
            }
        }.resume()
    }

    private static func download(path: String, expectSHA: String, expectSize: Int?,
                                 done: @escaping (Bool) -> Void) {
        guard let url = URL(string: base + path),
              let dir = supportDir, let dest = downloadedDictURL else { done(false); return }
        var req = URLRequest(url: url)
        req.timeoutInterval = 60
        URLSession.shared.dataTask(with: req) { data, _, _ in
            guard let data else { done(false); return }
            if let expectSize, data.count != expectSize {
                senbaoLog("dict download size mismatch")
                done(false)
                return
            }
            let sha = SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
            if sha != expectSHA {
                senbaoLog("dict download sha mismatch")
                done(false)
                return
            }
            do {
                try FileManager.default.createDirectory(
                    at: dir, withIntermediateDirectories: true)
                let tmp = dir.appendingPathComponent("dict.bin.tmp")
                try data.write(to: tmp)
                if FileManager.default.fileExists(atPath: dest.path) {
                    try FileManager.default.removeItem(at: dest)
                }
                try FileManager.default.moveItem(at: tmp, to: dest)
                UserDefaults.standard.set(expectSHA, forKey: dictSHAKey)
                senbaoLog("dict updated, reloading engine")
                done(true)
            } catch {
                senbaoLog("dict install failed: \(error)")
                done(false)
            }
        }.resume()
    }
}
