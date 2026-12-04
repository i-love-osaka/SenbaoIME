// register.rs — DllRegisterServer / DllUnregisterServer：
// 写 COM 的 CLSID 注册，再经 TSF 的档案与类别管理器登记语言档案。
use windows::core::{Result, GUID, PCWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW, HKEY, HKEY_CLASSES_ROOT,
    HKEY_LOCAL_MACHINE, KEY_ALL_ACCESS, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::UI::TextServices::{
    CLSID_TF_CategoryMgr, CLSID_TF_InputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD,
    ITfCategoryMgr, ITfInputProcessorProfiles,
};

use crate::guids::{CLSID_SENBAO_TIP, GUID_SENBAO_PROFILE, LANGID_ZH_CN, PROFILE_NAME};
use crate::state::dll_dir;

pub fn guid_string(g: &GUID) -> String {
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1, g.data2, g.data3, g.data4[0], g.data4[1], g.data4[2], g.data4[3], g.data4[4],
        g.data4[5], g.data4[6], g.data4[7]
    )
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

unsafe fn set_sz(root: HKEY, subkey: &str, name: Option<&str>, value: &str) -> Result<()> {
    let sub = wide(subkey);
    let mut hkey = HKEY::default();
    let rc = RegCreateKeyExW(
        root,
        PCWSTR(sub.as_ptr()),
        None,
        PCWSTR::null(),
        REG_OPTION_NON_VOLATILE,
        KEY_ALL_ACCESS,
        None,
        &mut hkey,
        None,
    );
    rc.ok()?;
    let val = wide(value);
    let bytes: &[u8] = std::slice::from_raw_parts(val.as_ptr() as *const u8, val.len() * 2);
    let name_w = name.map(wide);
    let rc = RegSetValueExW(
        hkey,
        match &name_w {
            Some(n) => PCWSTR(n.as_ptr()),
            None => PCWSTR::null(),
        },
        None,
        REG_SZ,
        Some(bytes),
    );
    let _ = windows::Win32::System::Registry::RegCloseKey(hkey);
    rc.ok()?;
    Ok(())
}

/// 只建键不写值（类别登记的叶子键就是空键）。
unsafe fn create_key(root: HKEY, subkey: &str) -> Result<()> {
    let sub = wide(subkey);
    let mut hkey = HKEY::default();
    let rc = RegCreateKeyExW(
        root,
        PCWSTR(sub.as_ptr()),
        None,
        PCWSTR::null(),
        REG_OPTION_NON_VOLATILE,
        KEY_ALL_ACCESS,
        None,
        &mut hkey,
        None,
    );
    rc.ok()?;
    let _ = RegCloseKey(hkey);
    Ok(())
}

unsafe fn set_dword(root: HKEY, subkey: &str, name: &str, value: u32) -> Result<()> {
    let sub = wide(subkey);
    let mut hkey = HKEY::default();
    let rc = RegCreateKeyExW(
        root,
        PCWSTR(sub.as_ptr()),
        None,
        PCWSTR::null(),
        REG_OPTION_NON_VOLATILE,
        KEY_ALL_ACCESS,
        None,
        &mut hkey,
        None,
    );
    rc.ok()?;
    let name_w = wide(name);
    let rc = RegSetValueExW(
        hkey,
        PCWSTR(name_w.as_ptr()),
        None,
        REG_DWORD,
        Some(&value.to_le_bytes()),
    );
    let _ = RegCloseKey(hkey);
    rc.ok()?;
    Ok(())
}

unsafe fn delete_tree(root: HKEY, subkey: &str) {
    let sub = wide(subkey);
    let _ = RegDeleteTreeW(root, PCWSTR(sub.as_ptr()));
}

/// 登记分步日志（排查注册失败/崩溃用）：写 DLL 同目录 senbao-reg.log。
fn reg_log(step: &str) {
    let path = dll_dir().join("senbao-reg.log");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        use std::io::Write;
        let _ = writeln!(f, "{step}");
    }
}

pub fn register_server() -> Result<()> {
    reg_log("register: begin");
    let clsid = guid_string(&CLSID_SENBAO_TIP);
    let dll_path = dll_dir().join("senbao_tip.dll");
    let dll_str = dll_path.to_string_lossy().to_string();
    unsafe {
        // 1) COM 注册：CLSID + InprocServer32
        set_sz(
            HKEY_CLASSES_ROOT,
            &format!("CLSID\\{clsid}"),
            None,
            "森宝输入法",
        )?;
        set_sz(
            HKEY_CLASSES_ROOT,
            &format!("CLSID\\{clsid}\\InprocServer32"),
            None,
            &dll_str,
        )?;
        set_sz(
            HKEY_CLASSES_ROOT,
            &format!("CLSID\\{clsid}\\InprocServer32"),
            Some("ThreadingModel"),
            "Apartment",
        )?;
        reg_log("register: com done");
        // 2) TSF 登记（重复登记不算失败，方便重装）
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let profiles: ITfInputProcessorProfiles =
            CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)?;
        reg_log("register: profiles obj ok");
        let r = profiles.Register(&CLSID_SENBAO_TIP);
        reg_log(&format!("register: Register ok={}", r.is_ok()));
        // 注意：不用 AddLanguageProfile 登记档案——2026-12-02 实测它在
        // 「档案已存在」时会让 regsvr32 以 0xC0000005 崩溃（分步日志实锤：
        // 停在 Register 之后、AddLanguageProfile 无返回）。档案改由下面
        // 第 3 步直写注册表完成，内容与系统 API 写出的完全一致。
        reg_log("register: AddLanguageProfile skipped (direct write below)");
        let r = profiles.EnableLanguageProfile(
            &CLSID_SENBAO_TIP,
            LANGID_ZH_CN,
            &GUID_SENBAO_PROFILE,
            true,
        );
        reg_log(&format!("register: EnableLanguageProfile ok={}", r.is_ok()));
        let catmgr: ITfCategoryMgr =
            CoCreateInstance(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)?;
        reg_log("register: catmgr obj ok");
        let r = catmgr.RegisterCategory(
            &CLSID_SENBAO_TIP,
            &GUID_TFCAT_TIP_KEYBOARD,
            &CLSID_SENBAO_TIP,
        );
        reg_log(&format!("register: RegisterCategory ok={}", r.is_ok()));
        // 3) 直写兜底（2026-12-02 实测教训）：上面的 RegisterCategory 在
        // 目标机上没把类别落盘、AddLanguageProfile 也只写了 Description，
        // 结果 TIP 键下缺 Category 子树、档案缺 Enable/IconFile/IconIndex，
        // 设置里能添加却留不住。对照同机可用的第三方输入法（豆包）的
        // 登记原样直写，缺一不可；API 照调，直写保底。
        let tip_key = format!("SOFTWARE\\Microsoft\\CTF\\TIP\\{clsid}");
        let cat = guid_string(&GUID_TFCAT_TIP_KEYBOARD);
        create_key(
            HKEY_LOCAL_MACHINE,
            &format!("{tip_key}\\Category\\Category\\{cat}\\{clsid}"),
        )?;
        create_key(
            HKEY_LOCAL_MACHINE,
            &format!("{tip_key}\\Category\\Item\\{clsid}\\{cat}"),
        )?;
        let profile_key = format!(
            "{tip_key}\\LanguageProfile\\0x{:08x}\\{}",
            LANGID_ZH_CN,
            guid_string(&GUID_SENBAO_PROFILE)
        );
        set_sz(
            HKEY_LOCAL_MACHINE,
            &profile_key,
            Some("Description"),
            PROFILE_NAME,
        )?;
        reg_log("register: direct category done");
        set_sz(HKEY_LOCAL_MACHINE, &profile_key, Some("IconFile"), &dll_str)?;
        set_dword(HKEY_LOCAL_MACHINE, &profile_key, "IconIndex", 0)?;
        set_dword(HKEY_LOCAL_MACHINE, &profile_key, "Enable", 1)?;
        reg_log("register: direct profile done");
    }
    reg_log("register: all done");
    Ok(())
}

pub fn unregister_server() -> Result<()> {
    let clsid = guid_string(&CLSID_SENBAO_TIP);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if let Ok(catmgr) = CoCreateInstance::<_, ITfCategoryMgr>(
            &CLSID_TF_CategoryMgr,
            None,
            CLSCTX_INPROC_SERVER,
        ) {
            let _ = catmgr.UnregisterCategory(
                &CLSID_SENBAO_TIP,
                &GUID_TFCAT_TIP_KEYBOARD,
                &CLSID_SENBAO_TIP,
            );
        }
        delete_tree(
            HKEY_LOCAL_MACHINE,
            &format!("SOFTWARE\\Microsoft\\CTF\\TIP\\{clsid}"),
        );
        delete_tree(HKEY_CLASSES_ROOT, &format!("CLSID\\{clsid}"));
    }
    Ok(())
}
