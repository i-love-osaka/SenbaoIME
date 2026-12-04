// session.rs — TSF 编辑会话：组字的开始/更新/上屏/取消、独立插入、取光标矩形。
//
// 从按键回调里只能异步申请会话（TF_ES_ASYNC），会话稍后在同线程按序执行。
// 因此每个会话在申请时就把目标 context 与组字对象一并捕获进载荷，
// 执行时不回读状态（状态可能已被后续按键清掉）；只有开始组字会话
// 需要把新建的组字对象写回状态，取矩形会话把结果写进候选窗定位。
use std::cell::RefCell;
use std::mem::ManuallyDrop;
use std::rc::Rc;

use windows::core::{implement, Interface, Result};
use windows::Win32::Foundation::{BOOL, RECT};
use windows::Win32::UI::TextServices::{
    ITfComposition, ITfContext, ITfContextComposition, ITfEditSession, ITfEditSession_Impl,
    ITfRange, TF_AE_NONE,
    TF_ANCHOR_END, TF_CONTEXT_EDIT_CONTEXT_FLAGS, TF_ES_ASYNC, TF_ES_READ, TF_ES_READWRITE,
    TF_SELECTION, TF_SELECTIONSTYLE,
};

use crate::candwin;
use crate::state::State;

pub type Shared = Rc<RefCell<State>>;

enum Action {
    /// 开始组字并把组字串设为 text（组字对象由会话创建后写回状态）。
    StartComp { text: String },
    /// 更新组字串。
    SetCompText { text: String },
    /// 上屏：把组字内容换成 text、光标移到末尾、结束组字。
    Commit { text: String },
    /// 取消：清空组字内容并结束组字。
    Cancel,
    /// 无组字时在光标处插入文本（标点等）。
    InsertText { text: String },
    /// 读组字范围（或选区）的屏幕矩形，定位候选窗。
    CaretRect,
}

#[implement(ITfEditSession)]
struct EditSession {
    state: Shared,
    context: ITfContext,
    comp: Option<ITfComposition>,
    action: Action,
}

impl ITfEditSession_Impl for EditSession_Impl {
    fn DoEditSession(&self, ec: u32) -> Result<()> {
        // 护栏：会话里的 panic 绝不能穿过 FFI 带崩宿主
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.do_edit_session_inner(ec)
        }));
        match r {
            Ok(v) => v,
            Err(_) => {
                crate::tip_log("guard: panic caught in DoEditSession");
                Ok(())
            }
        }
    }
}

impl EditSession_Impl {
    fn do_edit_session_inner(&self, ec: u32) -> Result<()> {
        crate::tip_log("session: DoEditSession");
        unsafe {
            match &self.action {
                Action::StartComp { text } => {
                    if let Some(c) = &self.comp {
                        set_comp_text(ec, &self.context, c, text)?;
                    } else if let Some(c) = {
                        // 先把组字对象克隆到本地再分支：绝不能把 borrow() 的
                        // 临时借用写进 if-let 条件——它会活到整个 if 链结束，
                        // 分支里再 borrow_mut 必 panic（2026-12-02 实测教训，
                        // 还连累 StartComposition 同步回调的终止通知一起崩）。
                        let existing = self.state.borrow().composition.clone();
                        existing
                    } {
                        // 排队期间已由先行会话建好组字：直接更新文本
                        set_comp_text(ec, &self.context, &c, text)?;
                    } else {
                        let sink = match self.state.borrow().comp_sink.clone() {
                            Some(s) => s,
                            None => return Ok(()),
                        };
                        // 从当前选区范围开始组字
                        let range = selection_range(ec, &self.context)?;
                        crate::tip_log("session: StartComp range ok");
                        range.Collapse(ec, TF_ANCHOR_END)?;
                        let ctxcomp: ITfContextComposition = self.context.cast()?;
                        let comp = ctxcomp.StartComposition(ec, &range, &sink)?;
                        crate::tip_log("session: StartComp comp ok");
                        self.state.borrow_mut().composition = Some(comp.clone());
                        set_comp_text(ec, &self.context, &comp, text)?;
                        crate::tip_log("session: StartComp text ok");
                    }
                }
                Action::SetCompText { text } => {
                    if let Some(c) = &self.comp {
                        set_comp_text(ec, &self.context, c, text)?;
                    }
                }
                Action::Commit { text } => {
                    if let Some(c) = &self.comp {
                        set_comp_text(ec, &self.context, c, text)?;
                        c.EndComposition(ec)?;
                    } else {
                        insert_at_caret(ec, &self.context, text)?;
                    }
                }
                Action::Cancel => {
                    if let Some(c) = &self.comp {
                        set_comp_text(ec, &self.context, c, "")?;
                        c.EndComposition(ec)?;
                    }
                }
                Action::InsertText { text } => {
                    insert_at_caret(ec, &self.context, text)?;
                }
                Action::CaretRect => {
                    let rect = caret_rect(ec, &self.context, self.comp.as_ref());
                    if let Some(r) = rect {
                        candwin::show_at(&self.state, r);
                    } else {
                        candwin::hide(&self.state);
                    }
                }
            }
        }
        Ok(())
    }
}

/// 取当前选区范围（第一个）。
unsafe fn selection_range(ec: u32, context: &ITfContext) -> Result<ITfRange> {
    let mut sels = [TF_SELECTION::default()];
    let mut fetched: u32 = 0;
    context.GetSelection(ec, 0, &mut sels, &mut fetched)?;
    // 选区为空时 range 是 None：以前这里 unwrap 直接 panic 带崩宿主，改走失败路径
    match (*sels[0].range).clone() {
        Some(range) => Ok(range),
        None => Err(windows::Win32::Foundation::E_FAIL.into()),
    }
}

/// 设置组字串文本并把选区折叠到末尾。
unsafe fn set_comp_text(
    ec: u32,
    context: &ITfContext,
    comp: &ITfComposition,
    text: &str,
) -> Result<()> {
    let range = comp.GetRange()?;
    let wide: Vec<u16> = text.encode_utf16().collect();
    range.SetText(ec, 0, &wide)?;
    range.Collapse(ec, TF_ANCHOR_END)?;
    let sel = TF_SELECTION {
        range: ManuallyDrop::new(Some(range)),
        style: TF_SELECTIONSTYLE {
            ase: TF_AE_NONE,
            fInterimChar: false.into(),
        },
    };
    context.SetSelection(ec, &[sel])?;
    Ok(())
}

/// 在当前选区处插入文本（先折叠选区到末尾再写）。
unsafe fn insert_at_caret(ec: u32, context: &ITfContext, text: &str) -> Result<()> {
    let range = selection_range(ec, context)?;
    range.Collapse(ec, TF_ANCHOR_END)?;
    let wide: Vec<u16> = text.encode_utf16().collect();
    range.SetText(ec, 0, &wide)?;
    range.Collapse(ec, TF_ANCHOR_END)?;
    let sel = TF_SELECTION {
        range: ManuallyDrop::new(Some(range)),
        style: TF_SELECTIONSTYLE {
            ase: TF_AE_NONE,
            fInterimChar: false.into(),
        },
    };
    context.SetSelection(ec, &[sel])?;
    Ok(())
}

/// 取组字范围（无组字时取选区）的屏幕矩形。
unsafe fn caret_rect(
    ec: u32,
    context: &ITfContext,
    composition: Option<&ITfComposition>,
) -> Option<RECT> {
    let view = context.GetActiveView().ok()?;
    let range = if let Some(c) = composition {
        c.GetRange().ok()?
    } else {
        selection_range(ec, context).ok()?
    };
    let mut rect = RECT::default();
    let mut clipped = BOOL(0);
    view.GetTextExt(ec, &range, &mut rect, &mut clipped).ok()?;
    Some(rect)
}

fn request(state: &Shared, action: Action, flags: TF_CONTEXT_EDIT_CONTEXT_FLAGS) {
    let (context, comp, client_id) = {
        let st = state.borrow();
        (st.context.clone(), st.composition.clone(), st.client_id)
    };
    let Some(context) = context else { return };
    let session: ITfEditSession = EditSession {
        state: state.clone(),
        context: context.clone(),
        comp,
        action,
    }
    .into();
    unsafe {
        let _ = context.RequestEditSession(client_id, &session, flags);
    }
}

/// 组字开始或更新（按键后调用），随后请求取矩形定位候选窗。
pub fn start_or_update(state: &Shared) {
    let (has_comp, text) = {
        let st = state.borrow();
        (st.composition.is_some(), st.input.clone())
    };
    if has_comp {
        request(state, Action::SetCompText { text }, TF_ES_ASYNC | TF_ES_READWRITE);
    } else {
        request(state, Action::StartComp { text }, TF_ES_ASYNC | TF_ES_READWRITE);
    }
    request(state, Action::CaretRect, TF_ES_ASYNC | TF_ES_READ);
}

/// 上屏给定文本（候选词或组字原文）。
pub fn commit(state: &Shared, text: String) {
    request(state, Action::Commit { text }, TF_ES_ASYNC | TF_ES_READWRITE);
}

/// 取消组字。
pub fn cancel(state: &Shared) {
    request(state, Action::Cancel, TF_ES_ASYNC | TF_ES_READWRITE);
}

/// 在光标处插入文本（标点等）。
pub fn insert(state: &Shared, text: String) {
    request(state, Action::InsertText { text }, TF_ES_ASYNC | TF_ES_READWRITE);
}

/// 只定位候选窗（显示指示牌、翻页后组字文本不变时）。
pub fn locate(state: &Shared) {
    request(state, Action::CaretRect, TF_ES_ASYNC | TF_ES_READ);
}
