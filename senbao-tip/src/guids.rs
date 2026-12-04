// guids.rs — 森宝 TSF 文本服务的 GUID 常量（2026-12-02 生成，定版勿改）。
use windows::core::GUID;

/// 文本服务本体 CLSID（COM 注册 + TSF 档案都用它）。
pub const CLSID_SENBAO_TIP: GUID = GUID::from_u128(0x705908cb_f2f6_4969_ab44_8fd6b12fabcd);
/// 语言档案 GUID（简体中文档案）。
pub const GUID_SENBAO_PROFILE: GUID = GUID::from_u128(0x555a974c_14ee_4cd6_82b4_d7a9ba978792);
/// 保留键：切换混打/纯拼音（Ctrl+Shift+P）。
pub const GUID_PRESERVEDKEY_MODE: GUID = GUID::from_u128(0x8f2e4a71_3b6d_4c59_a1e8_5d7c9b0f2e46);
/// 保留键：切换简/繁（Ctrl+Shift+F）。
pub const GUID_PRESERVEDKEY_SCRIPT: GUID = GUID::from_u128(0x1c5b8d30_6e47_4a92_b3f1_7e8d5a2c9b04);
/// 简体中文 LANGID（zh-CN）。
pub const LANGID_ZH_CN: u16 = 0x0804;
/// 档案显示名。
pub const PROFILE_NAME: &str = "森宝输入法";
/// 语言栏按钮 GUID（点图标出菜单、「设置」直达设置窗口）。
pub const GUID_LANGBAR_ITEM: GUID = GUID::from_u128(0x3d7a1f58_9c2e_4b6a_8d51_2e7f0a9c4b68);
