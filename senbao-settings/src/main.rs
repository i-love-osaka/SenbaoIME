// main.rs — 森宝输入法 Windows 设置窗口（egui 自绘界面）。
//
// 布局照用户给的 Gopeed 样图：左侧导航（基础设置／关于），右侧卡片式
// 设置项（标签在左、控件在右），窗口 810×456（16:9）紧凑版式。
// 深浅色跟随系统（读 AppsUseLightTheme，运行中切换也会跟随）。
// 设置读写 HKCU\Software\SenbaoIME 的六个 DWORD（与 senbao-tip 的
// state.rs 一一对应），改完即存，没有「取消」。词库更新走
// ime.lovelyben.com 接口（WinHTTP 拉取 + SHA-256 校验），与 Mac 版一致。
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod sha256;

use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui;
use eframe::egui::{
    Color32, CornerRadius, CursorIcon, Frame, Label, Layout, Margin, RichText, Sense, Stroke,
    TextStyle, TextureHandle, Vec2, ViewportCommand,
};
use windows::core::{PCWSTR, w};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOW;

const BUNDLED_DICT_VERSION: &str = "202612.1";
const SUBKEY: &str = "Software\\SenbaoIME";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

// —— 注册表读写（写法与 senbao-tip/src/state.rs 保持一致） ——

fn reg_read(subkey: &str, name: &str) -> Option<u32> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let sub: Vec<u16> = subkey.encode_utf16().chain([0]).collect();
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

fn reg_read_dword(name: &str) -> Option<u32> {
    reg_read(SUBKEY, name)
}

fn reg_write_dword(name: &str, val: u32) {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE,
        RegCloseKey, RegCreateKeyExW, RegSetValueExW,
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
            let _ = RegCloseKey(hkey);
        }
    }
}

fn reg_read_string(name: &str) -> Option<String> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    let sub: Vec<u16> = SUBKEY.encode_utf16().chain([0]).collect();
    let nm: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let mut buf = [0u16; 128];
    let mut size = (buf.len() * 2) as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            PCWSTR(nm.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    if rc.is_ok() {
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]))
    } else {
        None
    }
}

fn reg_write_string(name: &str, val: &str) {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
        RegCreateKeyExW, RegSetValueExW,
    };
    let sub: Vec<u16> = SUBKEY.encode_utf16().chain([0]).collect();
    let nm: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let vwide = wide(val);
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
            let bytes: &[u8] =
                std::slice::from_raw_parts(vwide.as_ptr() as *const u8, vwide.len() * 2);
            let _ = RegSetValueExW(hkey, PCWSTR(nm.as_ptr()), None, REG_SZ, Some(bytes));
            let _ = RegCloseKey(hkey);
        }
    }
}

/// 系统当前是否深色（AppsUseLightTheme=0 即深色；读不到按浅色）。
fn system_dark() -> bool {
    reg_read(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
        "AppsUseLightTheme",
    ) == Some(0)
}

/// 用默认浏览器打开网址。
fn open_url(url: &str) {
    let u = wide(url);
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(u.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOW,
        );
    }
}

// ================= 词库更新（与 Mac 版同一接口） =================

fn current_dict_version() -> String {
    reg_read_string("DictVersion").unwrap_or_else(|| BUNDLED_DICT_VERSION.to_string())
}

fn parse_version(v: &str) -> (u32, u32) {
    let mut it = v.split('.');
    let a: u32 = it.next().and_then(|x| x.trim().parse().ok()).unwrap_or(0);
    let b: u32 = it.next().and_then(|x| x.trim().parse().ok()).unwrap_or(0);
    (a, b)
}

/// 从更新清单 JSON 里抠字符串字段（格式是我们自己的，够用）。
fn json_str(body: &str, key: &str, after: usize) -> Option<String> {
    let pat = format!("\"{}\"", key);
    let i = body.get(after..)?.find(&pat)? + after + pat.len();
    let rest = &body[i..];
    let rest = &rest[rest.find(':')? + 1..];
    let rest = &rest[rest.find('"')? + 1..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

/// WinHTTP 同步 GET（只用我们自己的更新站）。
fn http_get(url: &str) -> Option<Vec<u8>> {
    use windows::Win32::Networking::WinHttp::{
        WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
        WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen,
        WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
        WinHttpSendRequest, WinHttpSetTimeouts,
    };
    let rest = url.strip_prefix("https://")?;
    let slash = rest.find('/')?;
    let host_w = wide(&rest[..slash]);
    let path_w = wide(&rest[slash..]);
    unsafe {
        let session = WinHttpOpen(
            PCWSTR(wide("SenbaoSettings/0.1.3").as_ptr()),
            WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return None;
        }
        let _ = WinHttpSetTimeouts(session, 5000, 5000, 10000, 20000);
        let conn = WinHttpConnect(session, PCWSTR(host_w.as_ptr()), 443, 0);
        if conn.is_null() {
            let _ = WinHttpCloseHandle(session);
            return None;
        }
        let req = WinHttpOpenRequest(
            conn,
            PCWSTR(wide("GET").as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if req.is_null() {
            let _ = WinHttpCloseHandle(conn);
            let _ = WinHttpCloseHandle(session);
            return None;
        }
        let mut out = None;
        if WinHttpSendRequest(req, None, None, 0, 0, 0).is_ok()
            && WinHttpReceiveResponse(req, std::ptr::null_mut()).is_ok()
        {
            let mut status: u32 = 0;
            let mut len = 4u32;
            let mut idx = 0u32;
            let _ = WinHttpQueryHeaders(
                req,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut u32 as *mut core::ffi::c_void),
                &mut len,
                &mut idx,
            );
            if status == 200 {
                let mut data = Vec::new();
                loop {
                    let mut chunk = [0u8; 65536];
                    let mut read = 0u32;
                    match WinHttpReadData(
                        req,
                        chunk.as_mut_ptr() as *mut core::ffi::c_void,
                        chunk.len() as u32,
                        &mut read,
                    ) {
                        Ok(()) if read > 0 => {
                            data.extend_from_slice(&chunk[..read as usize]);
                        }
                        _ => break,
                    }
                }
                out = Some(data);
            }
        }
        let _ = WinHttpCloseHandle(req);
        let _ = WinHttpCloseHandle(conn);
        let _ = WinHttpCloseHandle(session);
        out
    }
}

/// 返回 (结果码, 状态文案)：0 已是最新、1 更新成功、2 失败。
fn dict_update_run() -> (usize, String) {
    let fail = |m: &str| (2usize, m.to_string());
    let Some(manifest) = http_get("https://ime.lovelyben.com/api/v1/update/check") else {
        return fail("检查失败，请稍后再试");
    };
    let body = String::from_utf8_lossy(&manifest).into_owned();
    let dict_at = body.find("\"dict\"").unwrap_or(0);
    let Some(version) = json_str(&body, "version", dict_at) else {
        return fail("检查失败，请稍后再试");
    };
    let Some(sha) = json_str(&body, "sha256", dict_at) else {
        return fail("检查失败，请稍后再试");
    };
    if parse_version(&version) <= parse_version(&current_dict_version()) {
        return (0, "已是最新词库".to_string());
    }
    let Some(data) = http_get("https://ime.lovelyben.com/api/v1/dict/latest") else {
        return fail("下载失败，请稍后再试");
    };
    if data.len() < 1024
        || &data[0..4] != b"PIME"
        || !sha256::sha256_hex(&data).eq_ignore_ascii_case(&sha)
    {
        return fail("下载校验失败，请稍后再试");
    }
    // 词库放用户目录（免管理员权限）；TIP 激活时优先读这里的词库
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return fail("更新失败，请稍后再试");
    };
    let dir = std::path::PathBuf::from(appdata).join("Senbao");
    if std::fs::create_dir_all(&dir).is_err() || std::fs::write(dir.join("dict.bin"), &data).is_err()
    {
        return fail("更新失败，请稍后再试");
    }
    reg_write_string("DictVersion", &version);
    (1, "更新成功，下次切换输入法后生效".to_string())
}

// ================= 界面 =================

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Basic,
    About,
}

struct Palette {
    accent: Color32,
    card: Color32,
    card_stroke: Color32,
    side: Color32,
    bg: Color32,
    nav_sel: Color32,
    nav_hover: Color32,
    muted: Color32,
}

fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            accent: Color32::from_rgb(76, 194, 255),
            card: Color32::from_rgb(43, 43, 43),
            card_stroke: Color32::from_rgb(63, 63, 63),
            side: Color32::from_rgb(17, 17, 17),
            bg: Color32::from_rgb(9, 9, 9),
            nav_sel: Color32::from_rgb(55, 55, 55),
            nav_hover: Color32::from_rgb(47, 47, 47),
            muted: Color32::from_rgb(160, 160, 160),
        }
    } else {
        Palette {
            accent: Color32::from_rgb(0, 95, 184),
            card: Color32::WHITE,
            card_stroke: Color32::from_rgb(220, 220, 220),
            side: Color32::from_rgb(243, 243, 243),
            bg: Color32::from_rgb(243, 243, 243),
            nav_sel: Color32::from_rgb(230, 230, 230),
            nav_hover: Color32::from_rgb(237, 237, 237),
            muted: Color32::from_rgb(96, 96, 96),
        }
    }
}

fn make_visuals(dark: bool) -> egui::Visuals {
    let p = palette(dark);
    let mut v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.panel_fill = if dark {
        Color32::from_rgb(9, 9, 9)
    } else {
        Color32::from_rgb(243, 243, 243)
    };
    v.window_fill = v.panel_fill;
    v.extreme_bg_color = if dark {
        Color32::from_rgb(17, 17, 17)
    } else {
        Color32::WHITE
    };
    v.selection.bg_fill = p.accent;
    // egui 的下拉弹出层拿 selection.stroke 当「选中项文字色」：与 bg_fill 同色
    // 就会蓝字蓝底看不见字（2026-12-02 用户截图实证）。与确定按钮同配色：
    // 深色主题 accent 底配近黑字，浅色主题配白字。
    v.selection.stroke = Stroke::new(
        1.0,
        if dark {
            Color32::from_rgb(27, 27, 27)
        } else {
            Color32::WHITE
        },
    );
    v.hyperlink_color = p.accent;
    v.widgets.inactive.corner_radius = CornerRadius::same(6);
    v.widgets.hovered.corner_radius = CornerRadius::same(6);
    v.widgets.active.corner_radius = CornerRadius::same(6);
    v.widgets.inactive.bg_fill = p.card;
    v.widgets.hovered.bg_fill = p.nav_hover;
    v
}

struct App {
    page: Page,
    mode: usize,
    script: usize,
    page_size_idx: usize,
    shift: bool,
    punct: bool,
    learn: bool,
    dict_version: String,
    dict_status: String,
    dict_rx: Option<Receiver<(usize, String)>>,
    avatar: Option<TextureHandle>,
    dark: bool,
    theme_checked: Instant,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        setup_fonts(&cc.egui_ctx);
        let dark = system_dark();
        cc.egui_ctx.set_visuals(make_visuals(dark));
        // 头像纹理（用户手绘原图）
        let avatar = (|| {
            let bytes = include_bytes!("../assets/avatar.png");
            let img = image::load_from_memory(bytes).ok()?.to_rgba8();
            let (w, h) = img.dimensions();
            let color = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &img);
            Some(cc.egui_ctx.load_texture("avatar", color, egui::TextureOptions::LINEAR))
        })();
        Self {
            page: Page::Basic,
            mode: if reg_read_dword("Mode").unwrap_or(0) == 1 { 1 } else { 0 },
            script: if reg_read_dword("Script").unwrap_or(0) == 1 { 1 } else { 0 },
            page_size_idx: ((reg_read_dword("PageSize").unwrap_or(9) as i32 - 5).clamp(0, 4)) as usize,
            shift: reg_read_dword("ShiftEnglish").unwrap_or(1) != 0,
            punct: reg_read_dword("Punctuation").unwrap_or(1) != 0,
            learn: reg_read_dword("Learn").unwrap_or(1) != 0,
            dict_version: current_dict_version(),
            dict_status: String::new(),
            dict_rx: None,
            avatar,
            dark,
            theme_checked: Instant::now(),
        }
    }

    fn persist(&self) {
        reg_write_dword("Mode", self.mode as u32);
        reg_write_dword("Script", self.script as u32);
        reg_write_dword("PageSize", (self.page_size_idx + 5) as u32);
        reg_write_dword("ShiftEnglish", self.shift as u32);
        reg_write_dword("Punctuation", self.punct as u32);
        reg_write_dword("Learn", self.learn as u32);
    }

    fn card<R>(ui: &mut egui::Ui, p: &Palette, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
        Frame::new()
            .fill(p.card)
            .stroke(Stroke::new(1.0, p.card_stroke))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(16, 6))
            .show(ui, add)
            .inner
    }

    /// 卡片里的一行：左侧标签按字形墨迹垂直居中手绘（CJK 墨迹在行高盒子里
    /// 偏高，egui 按盒子居中看着上飘——家族应用的老毛病，这里下移 1.5px
    /// 按墨迹对齐）；右侧控件区用固定高度的子 Ui 居中放控件。
    fn card_row(
        ui: &mut egui::Ui,
        label: &str,
        control_width: f32,
        height: f32,
        add_control: impl FnOnce(&mut egui::Ui),
    ) {
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::empty());
        let font = egui::FontId::proportional(14.5);
        ui.painter().text(
            rect.min + Vec2::new(0.0, height / 2.0 + 1.5),
            egui::Align2::LEFT_CENTER,
            label,
            font,
            ui.visuals().text_color(),
        );
        let right_rect = egui::Rect::from_min_max(
            egui::Pos2::new(rect.right() - control_width, rect.top()),
            rect.max,
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(right_rect)
                .layout(Layout::right_to_left(egui::Align::Center)),
        );
        add_control(&mut child);
    }

    /// 组内行与行之间的发丝分隔线（Win11 分组列表的做法：整组一块，
    /// 只有首行顶部与末行底部是圆角，中间行方角、靠分隔线分行）。
    fn divider(ui: &mut egui::Ui, p: &Palette) {
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::empty());
        ui.painter()
            .hline(rect.x_range(), rect.top(), Stroke::new(1.0, p.card_stroke));
    }

    /// 右侧说明文字（同样按墨迹居中，右对齐手绘）。
    fn paint_desc(ui: &mut egui::Ui, p: &Palette, text: &str) {
        let rect = ui.max_rect();
        ui.painter().text(
            egui::Pos2::new(rect.right(), rect.center().y + 1.5),
            egui::Align2::RIGHT_CENTER,
            text,
            egui::FontId::proportional(14.5),
            p.muted,
        );
    }

    fn nav_item(ui: &mut egui::Ui, p: &Palette, label: &str, selected: bool) -> bool {
        let width = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::click());
        let fill = if selected {
            p.nav_sel
        } else if resp.hovered() {
            p.nav_hover
        } else {
            Color32::TRANSPARENT
        };
        if fill != Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
        }
        if selected {
            // 选中项左侧 accent 小竖条（Win11 导航惯例）
            let bar = egui::Rect::from_min_size(
                rect.min + Vec2::new(0.0, 9.0),
                Vec2::new(3.0, 16.0),
            );
            ui.painter().rect_filled(bar, CornerRadius::same(2), p.accent);
        }
        ui.painter().text(
            rect.min + Vec2::new(12.0, rect.height() / 2.0),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(14.0),
            ui.visuals().text_color(),
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        resp.clicked()
    }

    fn toggle(ui: &mut egui::Ui, p: &Palette, on: &mut bool) -> bool {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(40.0, 20.0), Sense::click());
        let mut changed = false;
        if resp.clicked() {
            *on = !*on;
            changed = true;
        }
        let t = ui.ctx().animate_bool(resp.id, *on);
        let painter = ui.painter();
        if *on {
            painter.rect_filled(rect, CornerRadius::same(10), p.accent);
        } else {
            painter.rect_stroke(
                rect.shrink(1.0),
                CornerRadius::same(10),
                Stroke::new(1.5, p.muted),
                egui::StrokeKind::Inside,
            );
        }
        let knob_r = 6.0;
        let cx = rect.left() + 10.0 + t * (rect.width() - 20.0);
        let knob_color = if *on {
            Color32::from_rgb(32, 32, 32)
        } else {
            p.muted
        };
        painter.circle_filled(
            egui::Pos2::new(cx, rect.center().y),
            knob_r,
            knob_color,
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        changed
    }

    fn link(ui: &mut egui::Ui, p: &Palette, text: &str) -> bool {
        let resp = ui.add(
            Label::new(RichText::new(text).color(p.accent).size(14.5)).sense(Sense::click()),
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        resp.clicked()
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // 跟随系统深浅色（每秒查一次注册表，够灵敏又不费资源）
        if self.theme_checked.elapsed() > Duration::from_secs(1) {
            self.theme_checked = Instant::now();
            let d = system_dark();
            if d != self.dark {
                self.dark = d;
                ctx.set_visuals(make_visuals(d));
            }
        }
        // 词库更新结果回收
        if let Some(rx) = &self.dict_rx {
            match rx.try_recv() {
                Ok((code, msg)) => {
                    self.dict_status = msg;
                    if code == 1 {
                        self.dict_version = current_dict_version();
                    }
                    self.dict_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(150));
                }
                Err(_) => {
                    self.dict_rx = None;
                }
            }
        }

        let p = palette(self.dark);
        let mut changed = false;

        // —— 左侧导航 ——
        egui::SidePanel::left("nav")
            .exact_width(184.0)
            .frame(Frame::new().fill(p.side).inner_margin(Margin::symmetric(10, 10)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(tex) = &self.avatar {
                        ui.add(egui::Image::new(tex).fit_to_exact_size(Vec2::splat(26.0)));
                    }
                    ui.add_space(4.0);
                    ui.label(RichText::new("森宝输入法").strong().size(14.5));
                });
                ui.add_space(14.0);
                if Self::nav_item(ui, &p, "基础设置", self.page == Page::Basic) {
                    self.page = Page::Basic;
                }
                ui.add_space(2.0);
                if Self::nav_item(ui, &p, "关于", self.page == Page::About) {
                    self.page = Page::About;
                }
            });

        // —— 底部确定按钮（组外，底栏与侧栏同色） ——
        egui::TopBottomPanel::bottom("bottombar")
            .frame(
                Frame::new()
                    .fill(p.side)
                    .inner_margin(Margin::symmetric(14, 8)),
            )
            .show(ctx, |ui| {
                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    let btn = egui::Button::new(
                        RichText::new("确定").color(if self.dark {
                            Color32::from_rgb(27, 27, 27)
                        } else {
                            Color32::WHITE
                        }),
                    )
                    .fill(p.accent)
                    .min_size(Vec2::new(110.0, 32.0));
                    if ui.add(btn).clicked() {
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                });
            });

        // —— 内容区（左右留白收紧到 14，与组标题、卡片同一左线） ——
        egui::CentralPanel::default()
            .frame(Frame::new().fill(p.bg).inner_margin(Margin {
                left: 14,
                right: 0,
                top: 6,
                bottom: 6,
            }))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // 右侧留白放进滚动内容里，让滚动条贴到窗口右边缘
                        Frame::new()
                            .inner_margin(Margin {
                                left: 0,
                                right: 14,
                                top: 0,
                                bottom: 0,
                            })
                            .show(ui, |ui| {
                                ui.add_space(4.0);
                                match self.page {
                                    Page::Basic => self.page_basic(ui, &p, &mut changed),
                                    Page::About => self.page_about(ui, &p, ctx),
                                }
                                ui.add_space(8.0);
                            });
                    });
            });

        if changed {
            self.persist();
        }
    }
}

impl App {
    fn page_basic(&mut self, ui: &mut egui::Ui, p: &Palette, changed: &mut bool) {
        ui.label(RichText::new("输入").strong().size(14.5));
        ui.add_space(6.0);
        Self::card(ui, p, |ui| {
            Self::card_row(ui, "输入方式", 240.0, 38.0, |ui| {
                ui.spacing_mut().interact_size.y = 32.0;
                ui.spacing_mut().button_padding = Vec2::new(12.0, 4.0);
                egui::ComboBox::from_id_salt("mode")
                    .selected_text(["五笔拼音混打", "纯拼音"][self.mode])
                    .width(240.0)
                    .show_ui(ui, |ui| {
                        ui.spacing_mut().interact_size.y = 30.0;
                        *changed |= ui.selectable_value(&mut self.mode, 0, "五笔拼音混打").changed();
                        *changed |= ui.selectable_value(&mut self.mode, 1, "纯拼音").changed();
                    });
            });
            Self::divider(ui, p);
            Self::card_row(ui, "输出字形", 240.0, 38.0, |ui| {
                ui.spacing_mut().interact_size.y = 32.0;
                ui.spacing_mut().button_padding = Vec2::new(12.0, 4.0);
                egui::ComboBox::from_id_salt("script")
                    .selected_text(["简体", "繁体"][self.script])
                    .width(240.0)
                    .show_ui(ui, |ui| {
                        ui.spacing_mut().interact_size.y = 30.0;
                        *changed |= ui.selectable_value(&mut self.script, 0, "简体").changed();
                        *changed |= ui.selectable_value(&mut self.script, 1, "繁体").changed();
                    });
            });
            Self::divider(ui, p);
            Self::card_row(ui, "每页候选数", 240.0, 38.0, |ui| {
                ui.spacing_mut().interact_size.y = 32.0;
                ui.spacing_mut().button_padding = Vec2::new(12.0, 4.0);
                egui::ComboBox::from_id_salt("pagesize")
                    .selected_text(format!("{}", self.page_size_idx + 5))
                    .width(240.0)
                    .show_ui(ui, |ui| {
                        ui.spacing_mut().interact_size.y = 30.0;
                        for i in 0..5usize {
                            *changed |= ui
                                .selectable_value(&mut self.page_size_idx, i, format!("{}", i + 5))
                                .changed();
                        }
                    });
            });
        });

        ui.add_space(14.0);
        ui.label(RichText::new("通用").strong().size(14.5));
        ui.add_space(6.0);
        Self::card(ui, p, |ui| {
            Self::card_row(ui, "Shift 临时英文", 40.0, 36.0, |ui| {
                if Self::toggle(ui, p, &mut self.shift) {
                    *changed = true;
                }
            });
            Self::divider(ui, p);
            Self::card_row(ui, "中文标点", 40.0, 36.0, |ui| {
                if Self::toggle(ui, p, &mut self.punct) {
                    *changed = true;
                }
            });
            Self::divider(ui, p);
            Self::card_row(ui, "自学习", 40.0, 36.0, |ui| {
                if Self::toggle(ui, p, &mut self.learn) {
                    *changed = true;
                }
            });
        });

        ui.add_space(14.0);
        ui.label(RichText::new("快捷键").strong().size(14.5));
        ui.add_space(6.0);
        Self::card(ui, p, |ui| {
            let rows: [(&str, &str); 11] = [
                ("Shift", "临时英文（单击切换）"),
                ("Ctrl+Shift+P", "切换模式（五笔混打／纯拼音）"),
                ("Ctrl+Shift+F", "繁简切换"),
                ("；", "临时拼音（组字中选第 2 候选）"),
                ("空格", "选择当前候选"),
                ("数字 1–9", "选择对应序号的候选"),
                ("↑ ↓ ← →", "移动候选高亮"),
                ("PageUp / PageDown", "上一页 / 下一页"),
                ("- / =", "上一页 / 下一页"),
                ("回车", "上屏原始字母"),
                ("Esc", "取消输入"),
            ];
            for (i, (key, desc)) in rows.iter().enumerate() {
                if i > 0 {
                    Self::divider(ui, p);
                }
                Self::card_row(ui, key, 300.0, 28.0, |ui| {
                    Self::paint_desc(ui, p, desc);
                });
            }
        });
    }

    fn page_about(&mut self, ui: &mut egui::Ui, p: &Palette, ctx: &egui::Context) {
        ui.vertical_centered(|ui| {
            if let Some(tex) = &self.avatar {
                ui.add(egui::Image::new(tex).fit_to_exact_size(Vec2::splat(84.0)));
            }
            ui.add_space(8.0);
            ui.label(RichText::new("森宝输入法").strong().size(16.0));
            ui.add_space(2.0);
            ui.label(RichText::new("版本 0.1.3").color(p.muted));
        });
        ui.add_space(14.0);
        let version = self.dict_version.clone();
        Self::card(ui, p, |ui| {
            Self::card_row(ui, "主页", 240.0, 36.0, |ui| {
                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    if Self::link(ui, p, "mrben.net") {
                        open_url("https://mrben.net");
                    }
                });
            });
            Self::divider(ui, p);
            Self::card_row(ui, "GitHub", 300.0, 36.0, |ui| {
                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    if Self::link(ui, p, "github.com/i-love-osaka/SenbaoIME") {
                        open_url("https://github.com/i-love-osaka/SenbaoIME");
                    }
                });
            });
            Self::divider(ui, p);
            Self::card_row(ui, "词库版本", 300.0, 36.0, |ui| {
                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.dict_rx.is_none() && Self::link(ui, p, "检查更新") {
                        self.dict_status = "正在检查更新…".to_string();
                        let (tx, rx): (
                            Sender<(usize, String)>,
                            Receiver<(usize, String)>,
                        ) = std::sync::mpsc::channel();
                        self.dict_rx = Some(rx);
                        std::thread::spawn(move || {
                            let _ = tx.send(dict_update_run());
                        });
                        ctx.request_repaint();
                    }
                    ui.add_space(8.0);
                    ui.label(&version);
                });
            });
        });
        if !self.dict_status.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(&self.dict_status).color(p.muted));
        }
    }
}

/// 字体：系统 CJK 字体作后备（与家里其它 Rust 应用同一套路）。
fn setup_fonts(ctx: &egui::Context) {
    let candidates = [
        "C:\\Windows\\Fonts\\msyh.ttc",
        "/System/Library/Fonts/PingFang.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    ];
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let mut fonts = egui::FontDefinitions::default();
            fonts
                .font_data
                .insert("cjk".to_owned(), egui::FontData::from_owned(bytes).into());
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                if let Some(list) = fonts.families.get_mut(&family) {
                    list.push("cjk".to_owned());
                }
            }
            ctx.set_fonts(fonts);
            break;
        }
    }
    let mut style = (*ctx.style()).clone();
    style
        .text_styles
        .insert(TextStyle::Body, egui::FontId::proportional(14.5));
    style.text_styles.insert(
        TextStyle::Button,
        egui::FontId::proportional(14.5),
    );
    style.spacing.scroll.bar_width = 8.0;
    style.spacing.scroll.floating = true;
    ctx.set_style(style);
}

fn main() -> eframe::Result<()> {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/avatar.png")).ok();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("森宝输入法设置 By Mr.Ben")
            .with_inner_size([810.0, 456.0])
            .with_min_inner_size([720.0, 405.0])
            .with_icon(icon.unwrap_or_default())
            .with_maximize_button(false),
        ..Default::default()
    };
    eframe::run_native(
        "森宝输入法设置",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}
