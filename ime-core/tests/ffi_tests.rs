//! FFI 层集成测试：以外壳（Swift/C）将来的调用方式走一遍全流程。
//! 演示内容即 README 第二阶段所列：混打查询、切纯拼音、切繁体、
//! `；`临时拼音流程、选词学习、分页信息、NULL 安全。

use ime_core::ffi::*;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::path::PathBuf;
use std::ptr;

fn path_cstring(rel: &str) -> CString {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel);
    CString::new(p.to_str().unwrap()).unwrap()
}

fn query_json(handle: *mut PureImeHandle, input: &str, page: u32, page_size: u32) -> String {
    let c_input = CString::new(input).unwrap();
    let raw = pureime_query(handle, c_input.as_ptr(), page, page_size);
    assert!(!raw.is_null(), "query {input} 不应返回 NULL");
    let s = unsafe { CStr::from_ptr(raw) }.to_str().unwrap().to_string();
    pureime_free_string(raw);
    s
}

fn make_handle(user_freq: Option<CString>) -> *mut PureImeHandle {
    let dict = path_cstring("../data/dict.bin");
    let convert = path_cstring("../data/convert");
    let freq_ptr = user_freq.as_ref().map(|c| c.as_ptr()).unwrap_or(ptr::null());
    let h = pureime_create(dict.as_ptr(), convert.as_ptr(), freq_ptr);
    assert!(!h.is_null(), "create 应成功");
    h
}

#[test]
fn ffi_version_and_defaults() {
    let v = pureime_version();
    assert!(!v.is_null());
    assert_eq!(unsafe { CStr::from_ptr(v) }.to_str().unwrap(), "0.1.0");
    let h = make_handle(None);
    assert_eq!(pureime_get_mode(h), 0, "默认应为混打");
    assert_eq!(pureime_get_script(h), 0, "默认应为简体");
    assert_eq!(pureime_temp_active(h), 0);
    pureime_destroy(h);
}

#[test]
fn ffi_mixed_query_and_paging() {
    let h = make_handle(None);
    // 混打 ai：东（五笔精确）居首，爱（拼音精确）第二
    let json = query_json(h, "ai", 0, 9);
    assert!(json.contains("\"total\":"), "应有 total 字段: {json}");
    assert!(json.contains("\"text\":\"东\",\"source\":\"wubi\",\"exact\":true"), "{json}");
    assert!(json.contains("\"text\":\"爱\",\"source\":\"pinyin\",\"exact\":true"), "{json}");
    let dong = json.find("东").unwrap();
    let ai = json.find("爱").unwrap();
    assert!(dong < ai, "五笔精确应在拼音精确之前: {json}");
    // 分页：page_size=2 时第 2 页（下标 1）不应与第 1 页重复首条
    let page0 = query_json(h, "kh", 0, 2);
    let page1 = query_json(h, "kh", 1, 2);
    assert!(page0.contains("\"text\":\"中\""), "{page0}");
    assert_ne!(page0, page1);
    // 越界页：候选为空但 total 不变
    let far = query_json(h, "kh", 9999, 9);
    assert!(far.contains("\"candidates\":[]"), "{far}");
    pureime_destroy(h);
}

#[test]
fn ffi_pinyin_only_mode() {
    let h = make_handle(None);
    pureime_set_mode(h, 1);
    assert_eq!(pureime_get_mode(h), 1);
    // kh 是五笔码（中），纯拼音下不应出现五笔来源候选
    let json = query_json(h, "kh", 0, 9);
    assert!(!json.contains("\"source\":\"wubi\""), "{json}");
    assert!(!json.contains("\"text\":\"中\""), "{json}");
    // 拼音照常工作
    let json = query_json(h, "zhonghua", 0, 9);
    assert!(json.contains("\"text\":\"中华\",\"source\":\"pinyin\""), "{json}");
    pureime_set_mode(h, 0);
    pureime_destroy(h);
}

#[test]
fn ffi_traditional_script() {
    let h = make_handle(None);
    pureime_set_script(h, 1);
    assert_eq!(pureime_get_script(h), 1);
    // 切繁体后候选变繁体
    let json = query_json(h, "zhonghua", 0, 9);
    assert!(json.contains("\"text\":\"中華\""), "{json}");
    assert!(!json.contains("\"text\":\"中华\""), "{json}");
    let json = query_json(h, "ai", 0, 9);
    assert!(json.contains("\"text\":\"愛\""), "{json}");
    assert!(json.contains("\"text\":\"東\""), "{json}");
    // 切回简体恢复
    pureime_set_script(h, 0);
    let json = query_json(h, "zhonghua", 0, 9);
    assert!(json.contains("\"text\":\"中华\""), "{json}");
    pureime_destroy(h);
}

#[test]
fn ffi_temp_pinyin_flow() {
    let h = make_handle(None);
    // 模拟外壳流程：组字为空时按 `；` -> temp_begin；此后查询强制纯拼音
    pureime_temp_begin(h);
    assert_eq!(pureime_temp_active(h), 1);
    let json = query_json(h, "kh", 0, 9);
    assert!(!json.contains("\"text\":\"中\""), "临时拼音中不应出五笔候选: {json}");
    let json = query_json(h, "ai", 0, 9);
    assert!(json.contains("\"text\":\"爱\",\"source\":\"pinyin\""), "{json}");
    // 选词后外壳调 temp_end 回到混打
    pureime_temp_end(h);
    assert_eq!(pureime_temp_active(h), 0);
    let json = query_json(h, "kh", 0, 9);
    assert!(json.contains("\"text\":\"中\",\"source\":\"wubi\""), "{json}");
    pureime_destroy(h);
}

#[test]
fn ffi_learn_boosts() {
    let freq_path = std::env::temp_dir().join("pureime-ffi-test-userfreq.tsv");
    let _ = std::fs::remove_file(&freq_path);
    let freq = CString::new(freq_path.to_str().unwrap()).unwrap();
    let h = make_handle(Some(freq));
    // 未学习前 minsu 首选民俗；经 FFI 学习民宿后升首位
    let json = query_json(h, "minsu", 0, 9);
    assert!(json.find("民俗").unwrap() < json.find("民宿").unwrap_or(usize::MAX), "{json}");
    let input = CString::new("minsu").unwrap();
    let text = CString::new("民宿").unwrap();
    assert_eq!(pureime_learn(h, input.as_ptr(), text.as_ptr()), 0);
    let json = query_json(h, "minsu", 0, 9);
    let first = json.find("民宿").unwrap();
    let second = json.find("民俗").unwrap();
    assert!(first < second, "学习后民宿应居首: {json}");
    pureime_destroy(h);
    let _ = std::fs::remove_file(&freq_path);
}

#[test]
fn ffi_learn_in_traditional_mode_stores_simplified() {
    let freq_path = std::env::temp_dir().join("pureime-ffi-test-userfreq-trad.tsv");
    let _ = std::fs::remove_file(&freq_path);
    let freq = CString::new(freq_path.to_str().unwrap()).unwrap();
    let h = make_handle(Some(freq));
    pureime_set_script(h, 1);
    // 繁体模式下用户选了繁体显示的「民宿」(繁简同形) 不足以验证；
    // 用「頭髮」类词不走拼音码，改用可由拼音打出的词：zhonghua 的中華。
    let input = CString::new("zhonghua").unwrap();
    let text = CString::new("中華").unwrap();
    assert_eq!(pureime_learn(h, input.as_ptr(), text.as_ptr()), 0);
    // 落盘文件里应存简体键「中华」
    let saved = std::fs::read_to_string(&freq_path).unwrap();
    assert!(saved.contains("中华"), "学习文件应存简体: {saved}");
    assert!(!saved.contains("中華"), "学习文件不应存繁体: {saved}");
    pureime_destroy(h);
    let _ = std::fs::remove_file(&freq_path);
}

#[test]
fn ffi_null_safety() {
    assert!(pureime_create(ptr::null(), ptr::null(), ptr::null()).is_null());
    pureime_destroy(ptr::null_mut());
    pureime_free_string(ptr::null_mut());
    assert!(pureime_query(ptr::null(), ptr::null(), 0, 9).is_null());
    assert_eq!(pureime_learn(ptr::null_mut(), ptr::null(), ptr::null()), -1);
    assert_eq!(pureime_get_mode(ptr::null()), 0);
    assert_eq!(pureime_get_script(ptr::null()), 0);
    assert_eq!(pureime_temp_active(ptr::null()), 0);
    pureime_set_mode(ptr::null_mut(), 1);
    pureime_set_script(ptr::null_mut(), 1);
    pureime_temp_begin(ptr::null_mut());
    pureime_temp_end(ptr::null_mut());
    let _ = c_char::default(); // 保证 c_char 导入被用到（签名一致性）
}
