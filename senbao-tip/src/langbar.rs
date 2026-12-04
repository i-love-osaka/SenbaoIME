// langbar.rs — 语言栏按钮：点任务栏上的森宝图标弹出菜单，里面有「设置」
// 直达设置窗口（与豆包等输入法一致的入口；用户明确不要开始菜单快捷方式）。
use windows::core::{implement, Interface, IUnknown, Ref, Result, BSTR, GUID, PCWSTR};
use windows::Win32::Foundation::{BOOL, E_POINTER, HMODULE, POINT, RECT};
use windows::Win32::Graphics::Gdi::HBITMAP;
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::TextServices::{
    ITfLangBarItemButton, ITfLangBarItemButton_Impl, ITfLangBarItemSink, ITfLangBarItem_Impl,
    ITfMenu, ITfSource, ITfSource_Impl, TfLBIClick, TF_LANGBARITEMINFO, TF_LBI_STYLE_BTN_MENU,
    TF_LBI_STYLE_SHOWNINTRAY,
};
use windows::Win32::UI::WindowsAndMessaging::{LoadIconW, HICON, SW_SHOWNORMAL};

use crate::guids::{CLSID_SENBAO_TIP, GUID_LANGBAR_ITEM};

const MENU_ID_SETTINGS: u32 = 1;
const SINK_COOKIE: u32 = 0x5EBA_0001;

// 语言栏管理器在 AddItem 时会向按钮索要 ITfSource 并 AdviseSink 一个
// ITfLangBarItemSink——少了这个接口 AddItem 直接 E_FAIL（2026-12-02 日志实证），
// 所以按钮必须同时实现 ITfSource（微软官方示例就是这两个接口一起实现）。
#[implement(ITfLangBarItemButton, ITfSource)]
pub struct LangBarButton {
    sink: std::sync::Mutex<Option<ITfLangBarItemSink>>,
}

impl LangBarButton {
    pub fn new() -> Self {
        Self {
            sink: std::sync::Mutex::new(None),
        }
    }
}

impl ITfSource_Impl for LangBarButton_Impl {
    fn AdviseSink(&self, riid: *const GUID, punk: Ref<'_, IUnknown>) -> Result<u32> {
        if riid.is_null() || unsafe { *riid } != ITfLangBarItemSink::IID {
            return Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_INVALIDARG));
        }
        let unknown = punk.ok()?;
        let sink: ITfLangBarItemSink = unknown.cast()?;
        let mut slot = self.sink.lock().unwrap();
        if slot.is_some() {
            return Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL));
        }
        *slot = Some(sink);
        crate::tip_log("langbar: sink advised");
        Ok(SINK_COOKIE)
    }

    fn UnadviseSink(&self, dwcookie: u32) -> Result<()> {
        if dwcookie == SINK_COOKIE {
            *self.sink.lock().unwrap() = None;
            crate::tip_log("langbar: sink unadvised");
        }
        Ok(())
    }
}

/// GetInfo/GetIcon/GetText 的调用计数（诊断：系统到底有没有来问按钮要
/// 图标——问了几次就记几次，前几次才记，避免刷屏）。
static CALL_COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn diag_log(what: &str) {
    let n = CALL_COUNT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if n < 12 {
        crate::tip_log(&format!("langbar: {what} (#{n})"));
    }
}

impl ITfLangBarItem_Impl for LangBarButton_Impl {
    fn GetInfo(&self, pinfo: *mut TF_LANGBARITEMINFO) -> Result<()> {
        diag_log("GetInfo");
        if pinfo.is_null() {
            return Err(E_POINTER.into());
        }
        let info = unsafe { &mut *pinfo };
        info.clsidService = CLSID_SENBAO_TIP;
        info.guidItem = GUID_LANGBAR_ITEM;
        info.dwStyle = TF_LBI_STYLE_BTN_MENU | TF_LBI_STYLE_SHOWNINTRAY;
        info.ulSort = 0;
        for (i, u) in "森宝输入法".encode_utf16().enumerate() {
            info.szDescription[i] = u;
        }
        Ok(())
    }

    fn GetStatus(&self) -> Result<u32> {
        Ok(0)
    }

    fn Show(&self, _fshow: BOOL) -> Result<()> {
        Ok(())
    }

    fn GetTooltipString(&self) -> Result<BSTR> {
        Ok(BSTR::from("森宝输入法"))
    }
}

impl ITfLangBarItemButton_Impl for LangBarButton_Impl {
    fn OnClick(&self, click: TfLBIClick, _pt: &POINT, _prcarea: *const RECT) -> Result<()> {
        crate::tip_log(&format!("langbar: OnClick click={}", click.0));
        Ok(())
    }

    fn InitMenu(&self, pmenu: Ref<'_, ITfMenu>) -> Result<()> {
        crate::tip_log("langbar: InitMenu");
        let menu = pmenu.ok()?;
        let text: Vec<u16> = "设置".encode_utf16().collect();
        unsafe {
            menu.AddMenuItem(
                MENU_ID_SETTINGS,
                0,
                HBITMAP::default(),
                HBITMAP::default(),
                &text,
                std::ptr::null_mut(),
            )?;
        }
        Ok(())
    }

    fn OnMenuSelect(&self, wid: u32) -> Result<()> {
        crate::tip_log(&format!("langbar: OnMenuSelect id={}", wid));
        if wid == MENU_ID_SETTINGS {
            open_settings();
        }
        Ok(())
    }

    fn GetIcon(&self) -> Result<HICON> {
        // 图标就是 DLL 内嵌的资源 1（与语言栏档案图标同一张）
        let icon = unsafe { LoadIconW(Some(crate::dll_hinstance()), PCWSTR(1 as *const u16)) };
        diag_log(&format!("GetIcon -> {:?}", icon.as_ref().map(|h| h.0)));
        icon
    }

    fn GetText(&self) -> Result<BSTR> {
        diag_log("GetText");
        Ok(BSTR::from("森宝"))
    }
}

/// 打开与 DLL 同目录的 senbao-settings.exe。
fn open_settings() {
    unsafe {
        let hinst = crate::dll_hinstance();
        let mut buf = [0u16; 260];
        let n = GetModuleFileNameW(Some(HMODULE(hinst.0)), &mut buf);
        if n == 0 {
            return;
        }
        let mut path = String::from_utf16(&buf[..n as usize]).unwrap_or_default();
        if let Some(pos) = path.rfind('\\') {
            path.truncate(pos + 1);
        }
        path.push_str("senbao-settings.exe");
        let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
        ShellExecuteW(
            None,
            PCWSTR(windows::core::w!("open").as_ptr()),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}
