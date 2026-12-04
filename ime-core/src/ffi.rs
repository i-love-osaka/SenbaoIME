//! C FFI 层：供 macOS（Swift/InputMethodKit）与 Windows（TSF）外壳链接的稳定接口。
//!
//! 设计约定（与 macos/include/PureIME.h 一一对应，改一处必须同步改另一处）：
//! - 句柄 PureImeHandle 是不透明指针，由 pureime_create 创建、pureime_destroy 销毁。
//! - 临时拼音状态由引擎侧（句柄）持有：外壳只负责把 `；` 键事件翻译成
//!   pureime_temp_begin / pureime_temp_end 调用与「连敲两下出真分号」的上屏动作，
//!   查询时句柄自动按「临时拼音中 → 强制纯拼音」处理，不改持久模式设置。
//! - pureime_query 返回新分配的 JSON 字符串，调用方用完必须 pureime_free_string 释放。
//!   JSON 形如：
//!   {"total":42,"page":0,"page_size":9,
//!    "candidates":[{"text":"中","source":"wubi","exact":true,"wubi":"spl"}, ...]}
//!   total 为截断上限（CANDIDATE_CAP）内的总数；page 从 0 起。
//! - 所有字符串入参均为 UTF-8、以 NUL 结尾；NULL 入参一律安全处理（返回空/错误码）。
//! - 模式：0 = 五笔拼音混打，1 = 纯拼音。字形：0 = 简体，1 = 繁体。

use crate::convert::{Converter, Script};
use crate::{Engine, InputMode, Source};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::path::Path;
use std::ptr;

/// FFI 句柄：引擎 + 会话级临时拼音状态。
pub struct PureImeHandle {
    engine: Engine,
    temp_pinyin: bool,
}

fn cstr_to_str<'a>(p: *const c_char) -> Option<&'a str> {
    if p.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(p) }.to_str().ok()
}

fn to_c_string(s: String) -> *mut c_char {
    CString::new(s).map(|c| c.into_raw()).unwrap_or(ptr::null_mut())
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// 创建引擎句柄。
///
/// - dict_path：dict.bin 路径（必填）。
/// - convert_dir：简繁转换表目录（含 s2t.tsv / t2s.tsv）；传 NULL 或加载失败时
///   转换功能静默关闭（候选按简体原样输出），不视为创建失败。
/// - user_freq_path：本地用户词频文件路径；传 NULL 表示只在内存中学习、不落盘。
///   文件不存在会自动创建（首次 learn 时）。
///
/// 成功返回句柄指针，失败（词库读不到等）返回 NULL。
#[no_mangle]
pub extern "C" fn pureime_create(
    dict_path: *const c_char,
    convert_dir: *const c_char,
    user_freq_path: *const c_char,
) -> *mut PureImeHandle {
    let result = std::panic::catch_unwind(|| {
        let dict = cstr_to_str(dict_path)?;
        let mut engine = Engine::load(Path::new(dict)).ok()?;
        if let Some(dir) = cstr_to_str(convert_dir) {
            if let Ok(conv) = Converter::load(Path::new(dir)) {
                engine.set_converter(conv);
            }
        }
        if let Some(freq) = cstr_to_str(user_freq_path) {
            let _ = engine.load_user_freq(Path::new(freq));
        }
        Some(Box::into_raw(Box::new(PureImeHandle {
            engine,
            temp_pinyin: false,
        })))
    });
    match result {
        Ok(Some(p)) => p,
        _ => ptr::null_mut(),
    }
}

/// 销毁句柄（NULL 安全）。
#[no_mangle]
pub extern "C" fn pureime_destroy(handle: *mut PureImeHandle) {
    if !handle.is_null() {
        unsafe {
            drop(Box::from_raw(handle));
        }
    }
}

/// 分页查候选，返回 JSON 字符串（调用方负责 pureime_free_string）。
/// 临时拼音中或纯拼音模式下只查拼音。出错返回 NULL。
#[no_mangle]
pub extern "C" fn pureime_query(
    handle: *const PureImeHandle,
    input: *const c_char,
    page: u32,
    page_size: u32,
) -> *mut c_char {
    let result = std::panic::catch_unwind(|| {
        let handle = unsafe { handle.as_ref() }?;
        let input = cstr_to_str(input)?;
        let pinyin_only = handle.temp_pinyin || handle.engine.mode() == InputMode::PinyinOnly;
        let (cands, total) = handle
            .engine
            .candidates_page(input, page as usize, page_size as usize, pinyin_only);
        let mut json = String::new();
        json.push_str(&format!(
            "{{\"total\":{},\"page\":{},\"page_size\":{},\"candidates\":[",
            total, page, page_size
        ));
        for (i, c) in cands.iter().enumerate() {
            if i > 0 {
                json.push(',');
            }
            json.push_str(&format!(
                "{{\"text\":\"{}\",\"source\":\"{}\",\"exact\":{},\"wubi\":\"{}\"}}",
                json_escape(&c.text),
                match c.source {
                    Source::Wubi => "wubi",
                    Source::Pinyin => "pinyin",
                },
                c.exact,
                c.wubi_code
            ));
        }
        json.push_str("]}");
        Some(to_c_string(json))
    });
    match result {
        Ok(Some(p)) => p,
        _ => ptr::null_mut(),
    }
}

/// 释放 pureime_query 返回的字符串（NULL 安全）。
#[no_mangle]
pub extern "C" fn pureime_free_string(s: *mut c_char) {
    if !s.is_null() {
        unsafe {
            drop(CString::from_raw(s));
        }
    }
}

/// 记录一次选词学习。text 传用户实际选中的候选文本（繁体模式下即繁体文本，
/// 引擎内部会转回简体存档）。返回 0 成功、-1 失败。
#[no_mangle]
pub extern "C" fn pureime_learn(
    handle: *mut PureImeHandle,
    input: *const c_char,
    text: *const c_char,
) -> i32 {
    let result = std::panic::catch_unwind(|| {
        let handle = unsafe { handle.as_mut() }?;
        let input = cstr_to_str(input)?;
        let text = cstr_to_str(text)?;
        handle.engine.learn(input, text).ok()?;
        Some(0i32)
    });
    result.ok().flatten().unwrap_or(-1)
}

/// 设置输入模式：0 = 混打，1 = 纯拼音（其它值忽略）。
#[no_mangle]
pub extern "C" fn pureime_set_mode(handle: *mut PureImeHandle, mode: u8) {
    if let Some(handle) = unsafe { handle.as_mut() } {
        match mode {
            0 => handle.engine.set_mode(InputMode::Mixed),
            1 => handle.engine.set_mode(InputMode::PinyinOnly),
            _ => {}
        }
    }
}

/// 读取输入模式：0 = 混打，1 = 纯拼音；句柄无效返回 0。
#[no_mangle]
pub extern "C" fn pureime_get_mode(handle: *const PureImeHandle) -> u8 {
    match unsafe { handle.as_ref() } {
        Some(h) => match h.engine.mode() {
            InputMode::Mixed => 0,
            InputMode::PinyinOnly => 1,
        },
        None => 0,
    }
}

/// 设置输出字形：0 = 简体，1 = 繁体（其它值忽略）。
#[no_mangle]
pub extern "C" fn pureime_set_script(handle: *mut PureImeHandle, script: u8) {
    if let Some(handle) = unsafe { handle.as_mut() } {
        match script {
            0 => handle.engine.set_script(Script::Simplified),
            1 => handle.engine.set_script(Script::Traditional),
            _ => {}
        }
    }
}

/// 读取输出字形：0 = 简体，1 = 繁体；句柄无效返回 0。
#[no_mangle]
pub extern "C" fn pureime_get_script(handle: *const PureImeHandle) -> u8 {
    match unsafe { handle.as_ref() } {
        Some(h) => match h.engine.script() {
            Script::Simplified => 0,
            Script::Traditional => 1,
        },
        None => 0,
    }
}

/// 进入临时拼音（外壳在组字为空时收到 `；` 键后调用）。
#[no_mangle]
pub extern "C" fn pureime_temp_begin(handle: *mut PureImeHandle) {
    if let Some(handle) = unsafe { handle.as_mut() } {
        handle.temp_pinyin = true;
    }
}

/// 退出临时拼音（选词完成、Esc 取消、或连敲 `；` 上屏分号后调用）。
#[no_mangle]
pub extern "C" fn pureime_temp_end(handle: *mut PureImeHandle) {
    if let Some(handle) = unsafe { handle.as_mut() } {
        handle.temp_pinyin = false;
    }
}

/// 是否处于临时拼音：1 = 是，0 = 否。
#[no_mangle]
pub extern "C" fn pureime_temp_active(handle: *const PureImeHandle) -> u8 {
    match unsafe { handle.as_ref() } {
        Some(h) if h.temp_pinyin => 1,
        _ => 0,
    }
}

/// 引擎版本号（静态字符串，调用方不要释放）。
#[no_mangle]
pub extern "C" fn pureime_version() -> *const c_char {
    static VERSION: &[u8] = concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes();
    VERSION.as_ptr() as *const c_char
}
