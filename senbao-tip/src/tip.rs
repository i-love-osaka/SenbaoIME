// tip.rs — TSF 文本服务本体：激活/注销、按键接收、线程管理器与组字接收。
//
// 结构：Tip 只实现 ITfTextInputProcessor；按键、线程焦点、组字终止三个
// 接收器是独立小对象（都持同一份 Rc<State>），激活时分别注册。
// 行为规格与 Mac 版对齐：字母组字、数字/空格选词、回车上屏原文、
// Esc 取消、方向键移高亮（跨页）、-/= 与 PgUp/PgDn 翻页、组字中
// 「;」选第二候选、空闲时「;」进临时拼音（再按出真分号、上屏后自动
// 退出）、Shift 单击临时英文、Ctrl+Shift+P 切模式、Ctrl+Shift+F 切简繁、
// 中文标点全角转换。
use std::cell::RefCell;
use std::rc::Rc;

use ime_core::{InputMode, Script};
use windows::core::{implement, Interface, Ref, Result, GUID, IUnknown, PCWSTR};
use windows::Win32::Foundation::{BOOL, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, GetKeyboardLayout, GetKeyboardState, ToUnicodeEx,
};
use windows::Win32::UI::TextServices::{
    ITfComposition, ITfCompositionSink, ITfCompositionSink_Impl, ITfContext, ITfDocumentMgr,
    ITfKeyEventSink, ITfKeyEventSink_Impl, ITfKeystrokeMgr, ITfLangBarItem, ITfLangBarItemButton,
    ITfLangBarItemMgr, ITfSource, ITfTextInputProcessor,
    ITfTextInputProcessor_Impl, ITfThreadMgr, ITfThreadMgrEventSink, ITfThreadMgrEventSink_Impl,
    TF_MOD_CONTROL, TF_MOD_SHIFT, TF_PRESERVEDKEY,
};

use crate::candwin;
use crate::guids::{GUID_PRESERVEDKEY_MODE, GUID_PRESERVEDKEY_SCRIPT};
use crate::session;
use crate::state::{reg_write_dword, State};
use crate::Shared;

// 虚拟键码（用数值避免与布局相关的常量差异）
const VK_BACK: usize = 0x08;
const VK_RETURN: usize = 0x0D;
const VK_SHIFT: usize = 0x10;
const VK_ESCAPE: usize = 0x1B;
const VK_SPACE: usize = 0x20;
const VK_PRIOR: usize = 0x21;
const VK_NEXT: usize = 0x22;
const VK_LEFT: usize = 0x25;
const VK_UP: usize = 0x26;
const VK_RIGHT: usize = 0x27;
const VK_DOWN: usize = 0x28;

// ================= 本体 =================

#[implement(ITfTextInputProcessor)]
pub struct Tip {
    state: Shared,
    key_sink: ITfKeyEventSink,
    tm_sink: ITfThreadMgrEventSink,
    comp_sink: ITfCompositionSink,
}

impl Tip {
    pub fn new() -> Self {
        crate::tip_log("tip: new begin");
        let state = State::new();
        crate::tip_log(&format!(
            "tip: engine {}",
            if state.borrow().engine.is_some() {
                "ok"
            } else {
                "NONE"
            }
        ));
        let key_sink: ITfKeyEventSink = KeySink {
            state: state.clone(),
        }
        .into();
        let tm_sink: ITfThreadMgrEventSink = ThreadMgrSink {
            state: state.clone(),
        }
        .into();
        let comp_sink: ITfCompositionSink = CompSink {
            state: state.clone(),
        }
        .into();
        state.borrow_mut().comp_sink = Some(comp_sink.clone());
        Tip {
            state,
            key_sink,
            tm_sink,
            comp_sink,
        }
    }
}

impl ITfTextInputProcessor_Impl for Tip_Impl {
    fn Activate(&self, ptim: Ref<'_, ITfThreadMgr>, tfclientid: u32) -> Result<()> {
        let tm = ptim.ok()?.clone();
        {
            let mut st = self.state.borrow_mut();
            st.thread_mgr = Some(tm.clone());
            st.client_id = tfclientid;
        }
        unsafe {
            // 线程管理器事件（焦点文档跟踪）
            let source: ITfSource = tm.cast()?;
            let unk: IUnknown = self.tm_sink.cast()?;
            let cookie = source.AdviseSink(&ITfThreadMgrEventSink::IID, &unk)?;
            self.state.borrow_mut().tm_sink_cookie = cookie;
            // 按键事件（前景）
            let ksm: ITfKeystrokeMgr = tm.cast()?;
            ksm.AdviseKeyEventSink(tfclientid, &self.key_sink, true)?;
            // 保留键：Ctrl+Shift+P 切模式、Ctrl+Shift+F 切简繁
            let pk_mode = TF_PRESERVEDKEY {
                uVKey: 0x50, // P
                uModifiers: TF_MOD_CONTROL | TF_MOD_SHIFT,
            };
            let _ = ksm.PreserveKey(tfclientid, &GUID_PRESERVEDKEY_MODE, &pk_mode, &[]);
            let pk_script = TF_PRESERVEDKEY {
                uVKey: 0x46, // F
                uModifiers: TF_MOD_CONTROL | TF_MOD_SHIFT,
            };
            let _ = ksm.PreserveKey(tfclientid, &GUID_PRESERVEDKEY_SCRIPT, &pk_script, &[]);
            // 语言栏按钮已停用（2026-12-02）：Win11 现代输入指示器根本不把
            // 点击交给语言栏按钮（日志实证 OnClick/InitMenu 从未触发），托盘里
            // 只剩一个点了没反应的图标、还和托盘代理的图标重复、让用户困惑。
            // 设置入口统一走 senbao-tray 托盘程序。代码保留备查，恒不执行：
            if false { match tm.cast::<ITfLangBarItemMgr>() {
                Ok(mgr) => {
                    let item: ITfLangBarItemButton = crate::langbar::LangBarButton::new().into();
                    match item.cast::<ITfLangBarItem>() {
                        Ok(base) => match mgr.AddItem(&base) {
                            Ok(()) => {
                                crate::tip_log("langbar: item added");
                                let mut st = self.state.borrow_mut();
                                st.langbar_mgr = Some(mgr);
                                st.langbar_item = Some(item);
                            }
                            Err(e) => {
                                crate::tip_log(&format!("langbar: AddItem failed {:?}", e.code()))
                            }
                        },
                        Err(e) => {
                            crate::tip_log(&format!("langbar: cast failed {:?}", e.code()))
                        }
                    }
                }
                Err(e) => {
                    crate::tip_log(&format!("langbar: no item mgr {:?}", e.code()))
                }
            } }
        }
        crate::tip_log("tip: Activate ok");
        Ok(())
    }

    fn Deactivate(&self) -> Result<()> {
        let (tm, client_id, cookie) = {
            let st = self.state.borrow();
            (st.thread_mgr.clone(), st.client_id, st.tm_sink_cookie)
        };
        // 先摘语言栏按钮，再拆其余注册
        {
            let (mgr, item) = {
                let mut st = self.state.borrow_mut();
                (st.langbar_mgr.take(), st.langbar_item.take())
            };
            if let (Some(mgr), Some(item)) = (mgr, item) {
                if let Ok(base) = item.cast::<ITfLangBarItem>() {
                    let _ = unsafe { mgr.RemoveItem(&base) };
                }
            }
        }
        if self.state.borrow().composing() {
            session::cancel(&self.state);
        }
        {
            let mut st = self.state.borrow_mut();
            st.clear_composition_state();
            st.context = None;
            st.thread_mgr = None;
        }
        candwin::destroy(&self.state);
        if let Some(tm) = tm {
            unsafe {
                if let Ok(ksm) = tm.cast::<ITfKeystrokeMgr>() {
                    let pk_mode = TF_PRESERVEDKEY {
                        uVKey: 0x50,
                        uModifiers: TF_MOD_CONTROL | TF_MOD_SHIFT,
                    };
                    let pk_script = TF_PRESERVEDKEY {
                        uVKey: 0x46,
                        uModifiers: TF_MOD_CONTROL | TF_MOD_SHIFT,
                    };
                    let _ = ksm.UnpreserveKey(&GUID_PRESERVEDKEY_MODE, &pk_mode);
                    let _ = ksm.UnpreserveKey(&GUID_PRESERVEDKEY_SCRIPT, &pk_script);
                    let _ = ksm.UnadviseKeyEventSink(client_id);
                }
                if let Ok(source) = tm.cast::<ITfSource>() {
                    let _ = source.UnadviseSink(cookie);
                }
            }
        }
        Ok(())
    }
}

// ================= 线程管理器接收器（跟踪焦点上下文） =================

#[implement(ITfThreadMgrEventSink)]
struct ThreadMgrSink {
    state: Shared,
}

impl ITfThreadMgrEventSink_Impl for ThreadMgrSink_Impl {
    fn OnInitDocumentMgr(&self, _pdim: Ref<'_, ITfDocumentMgr>) -> Result<()> {
        Ok(())
    }
    fn OnUninitDocumentMgr(&self, _pdim: Ref<'_, ITfDocumentMgr>) -> Result<()> {
        Ok(())
    }
    fn OnSetFocus(
        &self,
        pdimfocus: Ref<'_, ITfDocumentMgr>,
        _pdimprefocus: Ref<'_, ITfDocumentMgr>,
    ) -> Result<()> {
        // 同步回调接收器，一律护栏（理由同 OnCompositionTerminated）
        crate::guard("OnSetFocus(tm)", || -> Result<()> {
            if let Ok(dm) = pdimfocus.ok() {
                if let Ok(top) = unsafe { dm.GetTop() } {
                    self.state.borrow_mut().context = Some(top);
                    return Ok(());
                }
            }
            // 焦点离开：有组字就取消，避免悬空
            if self.state.borrow().composing() {
                session::cancel(&self.state);
                let mut st = self.state.borrow_mut();
                st.clear_composition_state();
                st.temp_pinyin = false;
            }
            candwin::hide(&self.state);
            Ok(())
        })
        .unwrap_or(Ok(()))
    }
    fn OnPushContext(&self, _pic: Ref<'_, ITfContext>) -> Result<()> {
        Ok(())
    }
    fn OnPopContext(&self, _pic: Ref<'_, ITfContext>) -> Result<()> {
        Ok(())
    }
}

// ================= 组字接收器 =================

#[implement(ITfCompositionSink)]
struct CompSink {
    state: Shared,
}

impl ITfCompositionSink_Impl for CompSink_Impl {
    fn OnCompositionTerminated(
        &self,
        _ecwrite: u32,
        pcomp: Ref<'_, ITfComposition>,
    ) -> Result<()> {
        // TSF 会在任意 TSF 调用中同步回调这个接收器，必须有护栏：
        // 就算状态正被借用导致 panic，也不能穿过 FFI 带崩宿主。
        crate::guard("OnCompositionTerminated", || {
            let terminated = pcomp.ok().ok().map(|c| c.as_raw());
            let mut st = self.state.borrow_mut();
            let mine = st.composition.as_ref().map(|c| c.as_raw());
            if terminated.is_some() && terminated == mine {
                st.clear_composition_state();
                st.temp_pinyin = false;
                drop(st);
                candwin::hide(&self.state);
            }
        });
        Ok(())
    }
}

// ================= 按键接收器 =================

#[implement(ITfKeyEventSink)]
struct KeySink {
    state: Shared,
}

impl ITfKeyEventSink_Impl for KeySink_Impl {
    fn OnSetFocus(&self, _fforeground: BOOL) -> Result<()> {
        Ok(())
    }

    fn OnTestKeyDown(
        &self,
        pic: Ref<'_, ITfContext>,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Result<BOOL> {
        if let Ok(ctx) = pic.ok() {
            self.state.borrow_mut().context = Some(ctx.clone());
        }
        let eaten = crate::guard("OnTestKeyDown", || {
            would_eat(&self.state, wparam.0, decode_char(wparam, lparam))
        })
        .unwrap_or(false);
        Ok(eaten.into())
    }

    fn OnTestKeyUp(
        &self,
        _pic: Ref<'_, ITfContext>,
        wparam: WPARAM,
        _lparam: LPARAM,
    ) -> Result<BOOL> {
        let eaten = wparam.0 == VK_SHIFT && self.state.borrow().shift_english;
        Ok(eaten.into())
    }

    fn OnKeyDown(
        &self,
        pic: Ref<'_, ITfContext>,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Result<BOOL> {
        if let Ok(ctx) = pic.ok() {
            self.state.borrow_mut().context = Some(ctx.clone());
        }
        crate::tip_log(&format!("key: down vk={:#x}", wparam.0));
        let eaten = crate::guard("OnKeyDown", || {
            do_key_down(&self.state, wparam.0, decode_char(wparam, lparam))
        })
        .unwrap_or(false);
        Ok(eaten.into())
    }

    fn OnKeyUp(
        &self,
        _pic: Ref<'_, ITfContext>,
        wparam: WPARAM,
        _lparam: LPARAM,
    ) -> Result<BOOL> {
        let mut eaten = false;
        if wparam.0 == VK_SHIFT {
            let mut st = self.state.borrow_mut();
            if st.shift_english {
                eaten = true;
                if st.shift_down && !st.shift_dirty {
                    st.temp_english = !st.temp_english;
                }
            }
            st.shift_down = false;
            st.shift_dirty = false;
        }
        Ok(eaten.into())
    }

    fn OnPreservedKey(&self, _pic: Ref<'_, ITfContext>, rguid: *const GUID) -> Result<BOOL> {
        let guid = unsafe { *rguid };
        let eaten = if guid == GUID_PRESERVEDKEY_MODE {
            toggle_mode(&self.state);
            true
        } else if guid == GUID_PRESERVEDKEY_SCRIPT {
            toggle_script(&self.state);
            true
        } else {
            false
        };
        Ok(eaten.into())
    }
}

// ================= 按键判定与处理 =================

/// 把按键解码成字符（按当前键盘布局，过 ToUnicodeEx，兼容日式布局）。
fn decode_char(wparam: WPARAM, lparam: LPARAM) -> Option<char> {
    unsafe {
        let vk = wparam.0 as u32;
        let scan = ((lparam.0 >> 16) & 0xFF) as u32;
        let mut ks = [0u8; 256];
        if GetKeyboardState(&mut ks).is_err() {
            return None;
        }
        let mut buf = [0u16; 4];
        let n = ToUnicodeEx(vk, scan, &ks, &mut buf, 0, Some(GetKeyboardLayout(0)));
        if n == 1 {
            char::from_u32(buf[0] as u32)
        } else {
            None
        }
    }
}

fn ctrl_or_alt_down() -> bool {
    unsafe { GetKeyState(0x11) < 0 || GetKeyState(0x12) < 0 }
}

/// 中文标点映射（与 Mac 版一致的克制版）。
fn punct_map(c: char) -> Option<&'static str> {
    match c {
        ',' => Some("，"),
        '.' => Some("。"),
        '?' => Some("？"),
        '!' => Some("！"),
        ':' => Some("："),
        '(' => Some("（"),
        ')' => Some("）"),
        '[' => Some("【"),
        '<' => Some("《"),
        '>' => Some("》"),
        '\\' => Some("、"),
        _ => None,
    }
}

/// OnTestKeyDown 用：只判定吃不吃，不动状态（Shift 除外另行处理）。
fn would_eat(state: &Shared, vk: usize, ch: Option<char>) -> bool {
    let st = state.borrow();
    if st.engine.is_none() {
        return false;
    }
    if vk == VK_SHIFT {
        return st.shift_english;
    }
    if st.temp_english || ctrl_or_alt_down() {
        return false;
    }
    let c = ch.map(|c| c.to_ascii_lowercase());
    if st.composing() {
        match vk {
            VK_ESCAPE | VK_RETURN | VK_SPACE | VK_BACK | VK_LEFT | VK_RIGHT | VK_UP
            | VK_DOWN | VK_PRIOR | VK_NEXT => return true,
            _ => {}
        }
        match c {
            Some(c) if c.is_ascii_lowercase() => true,
            Some(c) if ('1'..='9').contains(&c) => true,
            Some(';') | Some('-') | Some('=') => true,
            Some(c) => st.punctuation && punct_map(c).is_some(),
            None => false,
        }
    } else {
        match c {
            Some(c) if c.is_ascii_lowercase() => true,
            Some(';') => true,
            Some(c) => st.punctuation && punct_map(c).is_some(),
            None => false,
        }
    }
}

/// OnKeyDown 用：真正处理按键。返回是否吃掉。
fn do_key_down(state: &Shared, vk: usize, ch: Option<char>) -> bool {
    // Shift 记账（单击判定在 KeyUp）
    if vk == VK_SHIFT {
        let mut st = state.borrow_mut();
        st.shift_down = true;
        st.shift_dirty = false;
        return st.shift_english;
    }
    {
        let mut st = state.borrow_mut();
        if st.shift_down {
            st.shift_dirty = true;
        }
        if st.engine.is_none() || st.temp_english || ctrl_or_alt_down() {
            return false;
        }
    }
    let c = ch.map(|c| c.to_ascii_lowercase());
    if state.borrow().composing() {
        do_composing_key(state, vk, c)
    } else {
        do_idle_key(state, c)
    }
}

fn do_composing_key(state: &Shared, vk: usize, c: Option<char>) -> bool {
    match vk {
        VK_ESCAPE => {
            cancel_flow(state);
            true
        }
        VK_RETURN => {
            let raw = state.borrow().input.clone();
            commit_flow(state, raw, false);
            true
        }
        VK_SPACE => {
            commit_selected_or_raw(state);
            true
        }
        VK_BACK => {
            let mut st = state.borrow_mut();
            st.input.pop();
            if st.input.is_empty() {
                drop(st);
                cancel_flow(state);
            } else {
                st.page = 0;
                st.selected = 0;
                st.refresh_candidates();
                drop(st);
                session::start_or_update(state);
            }
            true
        }
        VK_LEFT | VK_UP => {
            move_selection(state, -1);
            true
        }
        VK_RIGHT | VK_DOWN => {
            move_selection(state, 1);
            true
        }
        VK_PRIOR => {
            turn_page(state, -1);
            true
        }
        VK_NEXT => {
            turn_page(state, 1);
            true
        }
        _ => match c {
            Some(c) if c.is_ascii_lowercase() => {
                let mut st = state.borrow_mut();
                if st.input.len() < 32 {
                    st.input.push(c);
                }
                st.page = 0;
                st.selected = 0;
                st.refresh_candidates();
                drop(st);
                session::start_or_update(state);
                true
            }
            Some(c) if ('1'..='9').contains(&c) => {
                let d = (c as usize) - ('1' as usize);
                let global = {
                    let st = state.borrow();
                    st.page * st.page_size + d
                };
                if global < state.borrow().total {
                    commit_global(state, global);
                }
                true
            }
            Some(';') => {
                // 组字中按 ；：选第 2 个候选（与 Mac/Rime 习惯一致）
                let global = {
                    let st = state.borrow();
                    st.page * st.page_size + 1
                };
                if global < state.borrow().total {
                    commit_global(state, global);
                }
                true
            }
            Some('-') => {
                turn_page(state, -1);
                true
            }
            Some('=') => {
                turn_page(state, 1);
                true
            }
            Some(c) => {
                let mapped = if state.borrow().punctuation {
                    punct_map(c)
                } else {
                    None
                };
                match mapped {
                    Some(full) => {
                        commit_selected_or_raw(state);
                        session::insert(state, full.to_string());
                        true
                    }
                    None => false,
                }
            }
            None => false,
        },
    }
}

fn do_idle_key(state: &Shared, c: Option<char>) -> bool {
    match c {
        Some(c) if c.is_ascii_lowercase() => {
            let mut st = state.borrow_mut();
            st.input.push(c);
            st.page = 0;
            st.selected = 0;
            st.refresh_candidates();
            drop(st);
            session::start_or_update(state);
            true
        }
        Some(';') => {
            let was_temp = state.borrow().temp_pinyin;
            if was_temp {
                // 连敲两下 ；：出真分号并退出临时拼音
                state.borrow_mut().temp_pinyin = false;
                candwin::hide(state);
                session::insert(state, "；".to_string());
            } else {
                // 进入临时拼音：亮指示牌
                {
                    let mut st = state.borrow_mut();
                    st.temp_pinyin = true;
                    st.cand.indicator = Some("拼".to_string());
                    st.cand.items.clear();
                    st.cand.visible = true;
                }
                session::locate(state);
            }
            true
        }
        Some(c) => {
            let mapped = if state.borrow().punctuation {
                punct_map(c)
            } else {
                None
            };
            match mapped {
                Some(full) => {
                    session::insert(state, full.to_string());
                    true
                }
                None => false,
            }
        }
        None => false,
    }
}

// ================= 上屏/取消/翻页/高亮 =================

/// 上屏并收尾（learn=true 且自学习开着时，把这次选择记进用户词频）。
fn commit_flow(state: &Shared, text: String, learn: bool) {
    if learn && state.borrow().learn_enabled {
        let input = state.borrow().input.clone();
        let mut st = state.borrow_mut();
        if let Some(e) = &mut st.engine {
            let _ = e.learn(&input, &text);
        }
    }
    session::commit(state, text);
    let mut st = state.borrow_mut();
    st.clear_composition_state();
    st.temp_pinyin = false;
    drop(st);
    candwin::hide(state);
}

/// 按全局序号上屏候选（数字键、候选窗点击共用）。
pub fn commit_global(state: &Shared, global: usize) {
    let cand = state.borrow().candidate_at_global(global);
    if let Some(cand) = cand {
        commit_flow(state, cand.text, true);
    }
}

fn commit_selected_or_raw(state: &Shared) {
    let (global, total) = {
        let st = state.borrow();
        (st.page * st.page_size + st.selected, st.total)
    };
    if total > 0 && global < total {
        commit_global(state, global);
    } else {
        let raw = state.borrow().input.clone();
        commit_flow(state, raw, false);
    }
}

fn cancel_flow(state: &Shared) {
    session::cancel(state);
    let mut st = state.borrow_mut();
    st.clear_composition_state();
    st.temp_pinyin = false;
    drop(st);
    candwin::hide(state);
}

fn move_selection(state: &Shared, delta: i32) {
    let mut st = state.borrow_mut();
    if st.page_candidates.is_empty() {
        return;
    }
    let cur_global = st.page * st.page_size + st.selected;
    let target = cur_global as i32 + delta;
    if target < 0 || target as usize >= st.total {
        return;
    }
    let target = target as usize;
    let new_page = target / st.page_size;
    if new_page != st.page {
        st.page = new_page;
        st.refresh_candidates();
    }
    st.selected = target - new_page * st.page_size;
    st.sync_cand_snapshot();
    drop(st);
    candwin::refresh(state);
}

fn turn_page(state: &Shared, delta: i32) {
    let mut st = state.borrow_mut();
    let max_page = if st.total == 0 {
        0
    } else {
        (st.total - 1) / st.page_size
    };
    let new_page = st.page as i32 + delta;
    if new_page < 0 || new_page as usize > max_page {
        return;
    }
    st.page = new_page as usize;
    st.selected = 0;
    st.refresh_candidates();
    drop(st);
    session::locate(state);
}

// ================= 模式/简繁切换（保留键） =================

fn toggle_mode(state: &Shared) {
    {
        let mut st = state.borrow_mut();
        if let Some(e) = &mut st.engine {
            let new = match e.mode() {
                InputMode::Mixed => InputMode::PinyinOnly,
                InputMode::PinyinOnly => InputMode::Mixed,
            };
            e.set_mode(new);
            reg_write_dword("Mode", if new == InputMode::PinyinOnly { 1 } else { 0 });
        }
        if st.composing() {
            st.page = 0;
            st.selected = 0;
            st.refresh_candidates();
        }
    }
    candwin::refresh(state);
}

fn toggle_script(state: &Shared) {
    let mut st = state.borrow_mut();
    if let Some(e) = &mut st.engine {
        let new = match e.script() {
            Script::Simplified => Script::Traditional,
            Script::Traditional => Script::Simplified,
        };
        e.set_script(new);
        reg_write_dword("Script", if new == Script::Traditional { 1 } else { 0 });
    }
    if st.composing() {
        st.refresh_candidates();
    }
    drop(st);
    candwin::refresh(state);
}

// 让 Rc 在文件里被引用（状态构造在 state.rs）
#[allow(dead_code)]
fn _unused(_: &Rc<RefCell<State>>) {}
