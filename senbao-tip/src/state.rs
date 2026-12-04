// state.rs — 文本服务实例的全部状态（组字、候选、引擎、设置）。
//
// TSF 实例是单元线程的：同一实例的回调都落在创建它的线程上，
// 故用 Rc<RefCell<State>> 在 TIP、编辑会话、候选窗之间共享。
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use ime_core::{Candidate, Converter, Engine, InputMode, Script};
use windows::Win32::Foundation::{HINSTANCE, HMODULE, HWND};
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::UI::TextServices::{
    ITfComposition, ITfCompositionSink, ITfContext, ITfLangBarItemButton, ITfLangBarItemMgr,
    ITfThreadMgr,
};

/// 候选窗要画的内容（按键处理时算好，绘制时只读快照）。
#[derive(Clone, Default)]
pub struct CandData {
    /// 临时拼音期间为 Some("拼")：无候选时整牌只显示它，有候选时作行首前缀。
    pub indicator: Option<String>,
    /// 当前页候选：(序号 1..=n, 词, 五笔码)。
    pub items: Vec<(usize, String, String)>,
    /// 当前高亮在本页的下标。
    pub selected: usize,
    pub visible: bool,
}

pub struct State {
    // —— TSF 连接 ——
    pub thread_mgr: Option<ITfThreadMgr>,
    /// 语言栏按钮（激活时注册、注销时摘除）
    pub langbar_mgr: Option<ITfLangBarItemMgr>,
    pub langbar_item: Option<ITfLangBarItemButton>,
    pub client_id: u32,
    pub tm_sink_cookie: u32,
    /// TIP 自身的组字接收器接口（开始组字时传给 TSF）。
    pub comp_sink: Option<ITfCompositionSink>,
    pub context: Option<ITfContext>,
    pub composition: Option<ITfComposition>,
    // —— 组字 ——
    pub input: String,
    pub page: usize,
    pub page_size: usize,
    pub total: usize,
    pub page_candidates: Vec<Candidate>,
    /// 本页高亮下标。
    pub selected: usize,
    /// 临时拼音（；进入，打完一个字自动退出）。
    pub temp_pinyin: bool,
    /// 临时英文（Shift 单击切换）。
    pub temp_english: bool,
    /// Shift 按下期间有没有夹别的键（决定单击是否成立）。
    pub shift_dirty: bool,
    pub shift_down: bool,
    // —— 引擎与设置 ——
    pub engine: Option<Engine>,
    /// 中文标点开关（默认开）。
    pub punctuation: bool,
    /// Shift 临时英文开关（默认开）。
    pub shift_english: bool,
    /// 自学习开关（默认开）：关了就不再把选词记进用户词频。
    pub learn_enabled: bool,
    // —— 候选窗 ——
    pub cand_hwnd: HWND,
    pub cand: CandData,
}

impl State {
    pub fn new() -> Rc<RefCell<State>> {
        let (mode, script, punctuation, shift_english, page_size, learn_enabled) =
            load_settings();
        let engine = build_engine(mode, script);
        Rc::new(RefCell::new(State {
            thread_mgr: None,
            langbar_mgr: None,
            langbar_item: None,
            client_id: 0,
            tm_sink_cookie: 0,
            comp_sink: None,
            context: None,
            composition: None,
            input: String::new(),
            page: 0,
            page_size,
            total: 0,
            page_candidates: Vec::new(),
            selected: 0,
            temp_pinyin: false,
            temp_english: false,
            shift_dirty: false,
            shift_down: false,
            engine,
            punctuation,
            shift_english,
            learn_enabled,
            cand_hwnd: HWND::default(),
            cand: CandData::default(),
        }))
    }

    pub fn composing(&self) -> bool {
        !self.input.is_empty()
    }

    /// 纯拼音查询与否：临时拼音期间强制纯拼音，否则看引擎持久模式。
    pub fn pinyin_only(&self) -> bool {
        if self.temp_pinyin {
            return true;
        }
        match &self.engine {
            Some(e) => e.mode() == InputMode::PinyinOnly,
            None => false,
        }
    }

    /// 按当前 input 刷新候选（页、高亮、总数）并同步候选窗快照。
    pub fn refresh_candidates(&mut self) {
        let (cands, total) = match &self.engine {
            Some(e) if !self.input.is_empty() => {
                e.candidates_page(&self.input, self.page, self.page_size, self.pinyin_only())
            }
            _ => (Vec::new(), 0),
        };
        self.total = total;
        self.page_candidates = cands;
        if self.selected >= self.page_candidates.len() {
            self.selected = self.page_candidates.len().saturating_sub(1);
        }
        self.sync_cand_snapshot();
    }

    /// 把当前页候选整理成候选窗要画的快照。
    pub fn sync_cand_snapshot(&mut self) {
        let base = self.page * self.page_size;
        self.cand.items = self
            .page_candidates
            .iter()
            .enumerate()
            .map(|(i, c)| (base + i + 1, c.text.clone(), c.wubi_code.clone()))
            .collect();
        self.cand.selected = self.selected;
        // 临时拼音期间候选行首带「拼」前缀（与 Mac 版一致）
        self.cand.indicator = if self.temp_pinyin {
            Some("拼".to_string())
        } else {
            None
        };
        self.cand.visible = self.composing() && !self.page_candidates.is_empty();
    }

    /// 全局序号（跨页）对应的候选。
    pub fn candidate_at_global(&self, global: usize) -> Option<Candidate> {
        let base = self.page * self.page_size;
        if global < base || global >= base + self.page_candidates.len() {
            return None;
        }
        Some(self.page_candidates[global - base].clone())
    }

    /// 清空组字状态（上屏/取消后调用）。
    pub fn clear_composition_state(&mut self) {
        self.input.clear();
        self.page = 0;
        self.total = 0;
        self.page_candidates.clear();
        self.selected = 0;
        self.composition = None;
        self.cand = CandData::default();
    }
}

/// DLL 所在目录（dict.bin 与 convert/ 都放这里）。
pub fn dll_dir() -> PathBuf {
    unsafe {
        let hinst: HINSTANCE = crate::dll_hinstance();
        let mut buf = [0u16; 1024];
        let n = GetModuleFileNameW(Some(HMODULE(hinst.0)), &mut buf);
        if n == 0 {
            return PathBuf::from(".");
        }
        let path = String::from_utf16_lossy(&buf[..n as usize]);
        let pb = PathBuf::from(path);
        pb.parent().map(|p| p.to_path_buf()).unwrap_or(PathBuf::from("."))
    }
}

/// 建引擎：词库/简繁表在 DLL 旁，用户词频在 %APPDATA%\Senbao\。
fn build_engine(mode: u32, script: u32) -> Option<Engine> {
    let dir = dll_dir();
    // 设置里下载的新词库在用户目录（免管理员权限），有就优先用它
    let dict = std::env::var_os("APPDATA")
        .map(|a| PathBuf::from(a).join("Senbao").join("dict.bin"))
        .filter(|p| p.exists())
        .unwrap_or_else(|| dir.join("dict.bin"));
    let mut engine = Engine::load(&dict).ok()?;
    if let Ok(conv) = Converter::load(&dir.join("convert")) {
        engine.set_converter(conv);
    }
    engine.set_mode(if mode == 1 {
        InputMode::PinyinOnly
    } else {
        InputMode::Mixed
    });
    engine.set_script(if script == 1 {
        Script::Traditional
    } else {
        Script::Simplified
    });
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let sdir = PathBuf::from(appdata).join("Senbao");
        let _ = std::fs::create_dir_all(&sdir);
        let _ = engine.load_user_freq(&sdir.join("user_freq.tsv"));
    }
    Some(engine)
}

// —— 设置持久化：HKCU\Software\SenbaoIME（DWORD 六项，缺省有默认值） ——

const SUBKEY: &str = "Software\\SenbaoIME";

fn reg_read_dword(name: &str) -> Option<u32> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD,
    };
    let sub: Vec<u16> = SUBKEY.encode_utf16().chain([0]).collect();
    let nm: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let mut val: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            PCWSTR(nm.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut val as *mut u32 as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    if rc.is_ok() {
        Some(val)
    } else {
        None
    }
}

pub fn reg_write_dword(name: &str, val: u32) {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
        REG_DWORD, REG_OPTION_NON_VOLATILE,
    };
    let sub: Vec<u16> = SUBKEY.encode_utf16().chain([0]).collect();
    let nm: Vec<u16> = name.encode_utf16().chain([0]).collect();
    unsafe {
        let mut hkey = HKEY::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .is_ok()
        {
            let bytes = val.to_le_bytes();
            let _ = RegSetValueExW(hkey, PCWSTR(nm.as_ptr()), None, REG_DWORD, Some(&bytes));
            let _ = windows::Win32::System::Registry::RegCloseKey(hkey);
        }
    }
}

/// 返回 (mode, script, punctuation, shift_english, page_size, learn_enabled)。
fn load_settings() -> (u32, u32, bool, bool, usize, bool) {
    (
        reg_read_dword("Mode").unwrap_or(0),
        reg_read_dword("Script").unwrap_or(0),
        reg_read_dword("Punctuation").unwrap_or(1) != 0,
        reg_read_dword("ShiftEnglish").unwrap_or(1) != 0,
        reg_read_dword("PageSize").unwrap_or(9).clamp(5, 9) as usize,
        reg_read_dword("Learn").unwrap_or(1) != 0,
    )
}
