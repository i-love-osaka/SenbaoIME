// candwin.rs — 候选窗：无激活置顶弹窗，GDI 绘制（横排药丸，照 Mac 定版）。
//
// 内容快照在 state.cand（按键时算好）；本模块只管窗口生命周期、定位与绘制。
// 点击药丸直接上屏（回调 tip::commit_global）。
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Once;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, CreatePen, CreateRoundRectRgn, CreateSolidBrush, DeleteObject, FillRect,
    GetDC, GetStockObject, GetTextExtentPoint32W, GetTextMetricsW, InvalidateRect, ReleaseDC,
    RoundRect, SelectObject, SetBkMode, SetTextColor, SetWindowRgn, TextOutW, FONT_CHARSET,
    FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION, FONT_QUALITY, HDC, HFONT, HGDIOBJ, NULL_BRUSH,
    PS_SOLID, TEXTMETRICW, TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, RegisterClassExW,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, CS_DROPSHADOW, GWLP_USERDATA, HWND_TOPMOST,
    MA_NOACTIVATE, SWP_NOACTIVATE, SW_HIDE, SW_SHOWNOACTIVATE, WM_LBUTTONDOWN, WM_MOUSEACTIVATE,
    WM_NCDESTROY, WM_PAINT, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};

use crate::state::State;
use crate::Shared;

const CLASS_NAME: PCWSTR = w!("SenbaoCandidateWindow");
static REGISTER_ONCE: Once = Once::new();

// 布局（96 DPI 基准，绘制时按窗口 DPI 缩放；数值照 Mac 定版换算）
const WIN_PAD_X: i32 = 8; // 窗内边距（左右）
const WIN_PAD_Y: i32 = 5; // 窗内边距（上下）
const PILL_PAD_X: i32 = 7; // 药丸内边距（左右）
const PILL_PAD_Y: i32 = 3; // 药丸内边距（上下）
const PILL_GAP: i32 = 6; // 药丸间距
const ELEM_GAP: i32 = 3; // 药丸内元素间距（序号/词/码之间）
const PILL_RADIUS: i32 = 7; // 药丸圆角半径
const WIN_RADIUS: i32 = 10; // 窗口圆角半径

struct Fonts {
    word: HFONT,
    small: HFONT,
    dpi: u32,
}

thread_local! {
    static FONTS: RefCell<Option<Fonts>> = const { RefCell::new(None) };
}

fn gdi(f: HFONT) -> HGDIOBJ {
    HGDIOBJ(f.0)
}

fn scale(v: i32, dpi: u32) -> i32 {
    (v * dpi as i32) / 96
}

fn make_fonts(dpi: u32) -> Fonts {
    unsafe {
        let name: Vec<u16> = "Microsoft YaHei UI".encode_utf16().chain([0]).collect();
        let mk = |pt: i32| {
            CreateFontW(
                -(pt * dpi as i32) / 72,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                FONT_CHARSET(0),
                FONT_OUTPUT_PRECISION(0),
                FONT_CLIP_PRECISION(0),
                FONT_QUALITY(0),
                0,
                PCWSTR(name.as_ptr()),
            )
        };
        Fonts {
            word: mk(12),
            small: mk(10),
            dpi,
        }
    }
}

fn with_fonts<R>(hwnd: HWND, f: impl FnOnce(&Fonts) -> R) -> R {
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) };
    FONTS.with(|cell| {
        let mut slot = cell.borrow_mut();
        let need = match &*slot {
            Some(fs) => fs.dpi != dpi,
            None => true,
        };
        if need {
            if let Some(old) = slot.take() {
                unsafe {
                    let _ = DeleteObject(gdi(old.word));
                    let _ = DeleteObject(gdi(old.small));
                }
            }
            *slot = Some(make_fonts(if dpi == 0 { 96 } else { dpi }));
        }
        f(slot.as_ref().unwrap())
    })
}

// —— 深浅跟随：与设置窗口同一路数（AppsUseLightTheme=0 即深色，读不到按浅色） ——

fn system_dark() -> bool {
    use windows::Win32::System::Registry::{
        RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD,
    };
    let sub: Vec<u16> =
        "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"
            .encode_utf16()
            .chain([0])
            .collect();
    let nm: Vec<u16> = "AppsUseLightTheme".encode_utf16().chain([0]).collect();
    let mut val: u32 = 1;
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
    rc.is_ok() && val == 0
}

struct Palette {
    bg: COLORREF,
    border: COLORREF,
    main: COLORREF,
    sub: COLORREF,
    sel_bg: COLORREF,
    sel_main: COLORREF,
    sel_sub: COLORREF,
}

fn palette(dark: bool) -> Palette {
    // COLORREF 是 0x00BBGGRR；选中色两模式相同（#0A84FF＋白字，序号/码 75% 白）
    let sel = (
        COLORREF(0x00ff840a),
        COLORREF(0x00ffffff),
        COLORREF(0x00ffe0c2),
    );
    if dark {
        // 深色取设置窗口定版：底 #111111、描边 #3F3F3F、词近白、序号/码弱灰
        Palette {
            bg: COLORREF(0x00111111),
            border: COLORREF(0x003f3f3f),
            main: COLORREF(0x00f2f2f2),
            sub: COLORREF(0x00a0a0a0),
            sel_bg: sel.0,
            sel_main: sel.1,
            sel_sub: sel.2,
        }
    } else {
        Palette {
            bg: COLORREF(0x00ffffff),
            border: COLORREF(0x00c8c8c8),
            main: COLORREF(0x00222222),
            sub: COLORREF(0x00808080),
            sel_bg: sel.0,
            sel_main: sel.1,
            sel_sub: sel.2,
        }
    }
}

// —— 布局：量算与绘制共用一份，保证点击命中与所画位置一致 ——

struct Pill {
    x: i32,
    w: i32,
    global: usize, // 跨页全局序号（commit_global 用）
}

struct Layout {
    width: i32,
    height: i32,
    pill_h: i32,
    pills: Vec<Pill>,
}

unsafe fn text_w(dc: HDC, font: HFONT, s: &str) -> i32 {
    let old = SelectObject(dc, gdi(font));
    let w: Vec<u16> = s.encode_utf16().collect();
    let mut sz = SIZE::default();
    let _ = GetTextExtentPoint32W(dc, &w, &mut sz);
    let _ = SelectObject(dc, old);
    sz.cx
}

unsafe fn font_h(dc: HDC, font: HFONT) -> i32 {
    let old = SelectObject(dc, gdi(font));
    let mut tm = TEXTMETRICW::default();
    let _ = GetTextMetricsW(dc, &mut tm);
    let _ = SelectObject(dc, old);
    tm.tmHeight
}

fn compute_layout(dc: HDC, snap: &crate::state::CandData, fs: &Fonts) -> Layout {
    let dpi = fs.dpi;
    unsafe {
        let word_h = font_h(dc, fs.word);
        let pill_h = word_h + scale(PILL_PAD_Y, dpi) * 2;
        let height = pill_h + scale(WIN_PAD_Y, dpi) * 2;
        let mut x = scale(WIN_PAD_X, dpi);
        let mut prefix_w = 0;
        if let Some(ind) = &snap.indicator {
            prefix_w = text_w(dc, fs.small, ind);
            if !snap.items.is_empty() {
                prefix_w += scale(PILL_GAP, dpi);
            }
            x += prefix_w;
        }
        let mut pills = Vec::new();
        for (num, text, code) in &snap.items {
            let mut w = scale(PILL_PAD_X, dpi) * 2
                + text_w(dc, fs.small, &num.to_string())
                + scale(ELEM_GAP, dpi)
                + text_w(dc, fs.word, text);
            if !code.is_empty() {
                w += scale(ELEM_GAP, dpi) + text_w(dc, fs.small, code);
            }
            pills.push(Pill {
                x,
                w,
                global: num - 1,
            });
            x += w + scale(PILL_GAP, dpi);
        }
        let width = if pills.is_empty() {
            scale(WIN_PAD_X, dpi) * 2 + prefix_w
        } else {
            x - scale(PILL_GAP, dpi) + scale(WIN_PAD_X, dpi)
        };
        Layout {
            width,
            height,
            pill_h,
            pills,
        }
    }
}

/// 确保候选窗存在（在 TIP 线程上调用）。
pub fn ensure(state: &Shared) {
    let existing = state.borrow().cand_hwnd;
    if !existing.0.is_null() {
        return;
    }
    unsafe {
        let hinst = crate::dll_hinstance();
        REGISTER_ONCE.call_once(|| {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_DROPSHADOW,
                lpfnWndProc: Some(wndproc),
                hInstance: hinst,
                lpszClassName: CLASS_NAME,
                ..Default::default()
            };
            let _ = RegisterClassExW(&wc);
        });
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            CLASS_NAME,
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            10,
            10,
            None,
            None,
            Some(hinst),
            None,
        );
        if let Ok(hwnd) = hwnd {
            // 窗口用户数据里放一份状态指针（Box 泄漏一份 Rc，NCDESTROY 时回收）
            let boxed = Box::new(state.clone());
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(boxed) as isize);
            state.borrow_mut().cand_hwnd = hwnd;
            crate::tip_log("cand: window created");
        }
    }
}

/// 在光标矩形下方显示候选窗（放不下翻到上方），并按内容算尺寸。
pub fn show_at(state: &Shared, caret: RECT) {
    ensure(state);
    let (hwnd, snap) = {
        let st = state.borrow();
        (st.cand_hwnd, st.cand.clone())
    };
    if hwnd.0.is_null() || !snap.visible {
        hide(state);
        return;
    }
    unsafe {
        let (w, h, dpi) = with_fonts(hwnd, |fs| {
            let dc: HDC = GetDC(Some(hwnd));
            let lay = compute_layout(dc, &snap, fs);
            ReleaseDC(Some(hwnd), dc);
            (lay.width, lay.height, fs.dpi)
        });
        // 工作区（避任务栏）
        let mut work = RECT::default();
        let _ = windows::Win32::UI::WindowsAndMessaging::SystemParametersInfoW(
            windows::Win32::UI::WindowsAndMessaging::SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut core::ffi::c_void),
            windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        let mut x = caret.left;
        let mut y = caret.bottom + 4;
        if y + h > work.bottom {
            y = caret.top - h - 4;
        }
        if x + w > work.right {
            x = work.right - w;
        }
        if x < work.left {
            x = work.left;
        }
        if y < work.top {
            y = work.top;
        }
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
        // 圆角：按当前尺寸设窗口区域（尺寸每次都可能变，逐次重设）
        let d = scale(WIN_RADIUS, dpi) * 2;
        let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, d, d);
        let _ = SetWindowRgn(hwnd, Some(rgn), true);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = InvalidateRect(Some(hwnd), None, true);
    }
}

pub fn hide(state: &Shared) {
    let hwnd = state.borrow().cand_hwnd;
    if !hwnd.0.is_null() {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

pub fn refresh(state: &Shared) {
    let hwnd = state.borrow().cand_hwnd;
    if !hwnd.0.is_null() {
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, true);
        }
    }
}

pub fn destroy(state: &Shared) {
    let hwnd = {
        let mut st = state.borrow_mut();
        let h = st.cand_hwnd;
        st.cand_hwnd = HWND::default();
        h
    };
    if !hwnd.0.is_null() {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

fn state_from_hwnd(hwnd: HWND) -> Option<Shared> {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Rc<RefCell<State>>;
        if ptr.is_null() {
            None
        } else {
            Some((*ptr).clone())
        }
    }
}

unsafe extern "system" fn wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // 护栏：窗口过程是裸回调，panic 穿出去就是宿主崩溃
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        wndproc_inner(hwnd, msg, wparam, lparam)
    }));
    match r {
        Ok(v) => v,
        Err(_) => {
            crate::tip_log("guard: panic caught in wndproc");
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

unsafe fn wndproc_inner(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xffff) as i16 as i32;
            if let Some(state) = state_from_hwnd(hwnd) {
                let snap = state.borrow().cand.clone();
                let hit = with_fonts(hwnd, |fs| unsafe {
                    let dc: HDC = GetDC(Some(hwnd));
                    let lay = compute_layout(dc, &snap, fs);
                    ReleaseDC(Some(hwnd), dc);
                    lay.pills
                        .iter()
                        .find(|p| x >= p.x && x < p.x + p.w)
                        .map(|p| p.global)
                });
                if let Some(g) = hit {
                    crate::tip::commit_global(&state, g);
                }
            }
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Rc<RefCell<State>>;
            if !ptr.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(ptr));
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn paint(hwnd: HWND) {
    use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
    use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
    let Some(state) = state_from_hwnd(hwnd) else {
        return;
    };
    let snap = state.borrow().cand.clone();
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        let mut client = RECT::default();
        let _ = GetClientRect(hwnd, &mut client);
        let pal = palette(system_dark());
        with_fonts(hwnd, |fs| {
            let dpi = fs.dpi;
            let lay = compute_layout(dc, &snap, fs);
            // 底色 + 圆角描边
            let bg = CreateSolidBrush(pal.bg);
            FillRect(dc, &client, bg);
            let _ = DeleteObject(HGDIOBJ(bg.0));
            let pen = CreatePen(PS_SOLID, 1, pal.border);
            let old_pen = SelectObject(dc, HGDIOBJ(pen.0));
            let old_brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
            let d = scale(WIN_RADIUS, dpi) * 2;
            let _ = RoundRect(dc, 0, 0, client.right, client.bottom, d, d);
            let _ = SelectObject(dc, old_brush);
            let _ = SelectObject(dc, old_pen);
            let _ = DeleteObject(HGDIOBJ(pen.0));
            let _ = SetBkMode(dc, TRANSPARENT);

            let word_h = font_h(dc, fs.word);
            let small_h = font_h(dc, fs.small);
            let pill_top = scale(WIN_PAD_Y, dpi);
            let word_y = pill_top + (lay.pill_h - word_h) / 2;
            let small_y = pill_top + (lay.pill_h - small_h) / 2;

            // 「拼」前缀（临时拼音）：无候选时即整牌内容，有候选时是行首提示
            if let Some(ind) = &snap.indicator {
                let old = SelectObject(dc, gdi(fs.small));
                SetTextColor(dc, pal.sub);
                let w: Vec<u16> = ind.encode_utf16().collect();
                let _ = TextOutW(dc, scale(WIN_PAD_X, dpi), small_y, &w);
                let _ = SelectObject(dc, old);
            }

            for (i, pill) in lay.pills.iter().enumerate() {
                let (num, text, code) = &snap.items[i];
                let selected = i == snap.selected;
                if selected {
                    let brush = CreateSolidBrush(pal.sel_bg);
                    let spen = CreatePen(PS_SOLID, 1, pal.sel_bg);
                    let ob = SelectObject(dc, HGDIOBJ(brush.0));
                    let op = SelectObject(dc, HGDIOBJ(spen.0));
                    let pd = scale(PILL_RADIUS, dpi) * 2;
                    let _ = RoundRect(
                        dc,
                        pill.x,
                        pill_top,
                        pill.x + pill.w,
                        pill_top + lay.pill_h,
                        pd,
                        pd,
                    );
                    let _ = SelectObject(dc, ob);
                    let _ = SelectObject(dc, op);
                    let _ = DeleteObject(HGDIOBJ(brush.0));
                    let _ = DeleteObject(HGDIOBJ(spen.0));
                }
                let main_color = if selected { pal.sel_main } else { pal.main };
                let sub_color = if selected { pal.sel_sub } else { pal.sub };
                let mut tx = pill.x + scale(PILL_PAD_X, dpi);
                // 序号
                let old = SelectObject(dc, gdi(fs.small));
                SetTextColor(dc, sub_color);
                let n = num.to_string();
                let nw: Vec<u16> = n.encode_utf16().collect();
                let _ = TextOutW(dc, tx, small_y, &nw);
                tx += text_w(dc, fs.small, &n) + scale(ELEM_GAP, dpi);
                // 词
                let _ = SelectObject(dc, gdi(fs.word));
                SetTextColor(dc, main_color);
                let tw: Vec<u16> = text.encode_utf16().collect();
                let _ = TextOutW(dc, tx, word_y, &tw);
                tx += text_w(dc, fs.word, text);
                // 五笔码
                if !code.is_empty() {
                    let _ = SelectObject(dc, gdi(fs.small));
                    SetTextColor(dc, sub_color);
                    let cw: Vec<u16> = code.encode_utf16().collect();
                    let _ = TextOutW(dc, tx + scale(ELEM_GAP, dpi), small_y, &cw);
                }
                let _ = SelectObject(dc, old);
            }
        });
        EndPaint(hwnd, &ps);
    }
}
