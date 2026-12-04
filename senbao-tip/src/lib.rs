// lib.rs — 森宝输入法 Windows 外壳（TSF 文本服务 DLL，x64）。
//
// 导出标准 COM 服务器四件套：DllGetClassObject / DllCanUnloadNow /
// DllRegisterServer / DllUnregisterServer（regsvr32 调用）。
// 引擎复用 ime-core（与 macOS 版同一颗），词库 dict.bin 与 convert/
// 放在 DLL 同目录；用户词频与设置只存本机（%APPDATA% + HKCU）。
use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::core::{implement, Interface, Ref, Result, GUID, HRESULT, IUnknown};
use windows::Win32::Foundation::{
    BOOL, CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, HINSTANCE, HMODULE, S_FALSE,
    S_OK,
};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows::Win32::System::LibraryLoader::DisableThreadLibraryCalls;
use windows::Win32::UI::TextServices::ITfTextInputProcessor;

mod candwin;
mod guids;
mod langbar;
mod register;
mod session;
mod state;
mod tip;

use guids::CLSID_SENBAO_TIP;
use state::State;
use tip::Tip;

/// 全进程共享的状态类型别名（TIP/会话/候选窗之间传 Rc）。
pub type Shared = Rc<RefCell<State>>;

static DLL_HINST: AtomicIsize = AtomicIsize::new(0);

/// 本 DLL 的模块句柄（DllMain 时存下；激活线程与加载线程可能不同，故用全局量）。
pub fn dll_hinstance() -> HINSTANCE {
    HINSTANCE(DLL_HINST.load(Ordering::SeqCst) as *mut c_void)
}

/// TIP 运行日志（排查宿主崩溃用）：写 %TEMP%\senbao-tip.log。
pub fn tip_log(step: &str) {
    let path = std::env::temp_dir().join("senbao-tip.log");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        use std::io::Write;
        let _ = writeln!(f, "{step}");
    }
}

/// 兜底护栏：COM 回调里绝不能让 Rust panic 穿过 FFI 边界（会带崩宿主）。
/// 在每个入口包一层 catch_unwind，慌了就记日志、返回 None 让上层走失败路径。
pub fn guard<T>(name: &str, f: impl FnOnce() -> T) -> Option<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(v) => Some(v),
        Err(_) => {
            tip_log(&format!("guard: panic caught in {name}"));
            None
        }
    }
}

#[no_mangle]
pub extern "system" fn DllMain(hinst: HINSTANCE, reason: u32, _reserved: *mut c_void) -> BOOL {
    const DLL_PROCESS_ATTACH: u32 = 1;
    if reason == DLL_PROCESS_ATTACH {
        DLL_HINST.store(hinst.0 as isize, Ordering::SeqCst);
        // panic 先记日志再说（钩子只写文件，不碰其它状态）
        std::panic::set_hook(Box::new(|info| {
            tip_log(&format!("PANIC: {info}"));
        }));
        unsafe {
            let _ = DisableThreadLibraryCalls(HMODULE(hinst.0));
        }
    }
    BOOL(1)
}

// ================= 类工厂 =================

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        punkouter: Ref<'_, IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut c_void,
    ) -> Result<()> {
        unsafe {
            if !ppvobject.is_null() {
                *ppvobject = std::ptr::null_mut();
            }
        }
        if !punkouter.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        tip_log("factory: CreateInstance");
        let tip: ITfTextInputProcessor = Tip::new().into();
        let unk: IUnknown = tip.cast()?;
        let hr = unsafe { unk.query(riid, ppvobject) };
        if hr.is_ok() {
            Ok(())
        } else {
            Err(hr.into())
        }
    }

    fn LockServer(&self, _flock: BOOL) -> Result<()> {
        Ok(())
    }
}

#[no_mangle]
pub extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    unsafe {
        if !ppv.is_null() {
            *ppv = std::ptr::null_mut();
        }
        if rclsid.is_null() || *rclsid != CLSID_SENBAO_TIP {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let factory: IClassFactory = Factory.into();
        let unk: IUnknown = match factory.cast() {
            Ok(u) => u,
            Err(e) => return e.code(),
        };
        unk.query(riid, ppv)
    }
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    // v1 保守：不卸载（避免宿主进程里悬空回调），进程退出时自然回收。
    S_FALSE
}

#[no_mangle]
pub extern "system" fn DllRegisterServer() -> HRESULT {
    match register::register_server() {
        Ok(()) => S_OK,
        Err(_) => E_FAIL,
    }
}

#[no_mangle]
pub extern "system" fn DllUnregisterServer() -> HRESULT {
    match register::unregister_server() {
        Ok(()) => S_OK,
        Err(_) => E_FAIL,
    }
}
