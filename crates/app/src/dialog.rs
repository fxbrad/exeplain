use std::cell::RefCell;

use exeplain_common::Verdict;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Direct2D::{Common::D2D_RECT_F, D2D1_ROUNDED_RECT, ID2D1RenderTarget},
            DirectWrite::IDWriteTextLayout,
            Gdi::{BeginPaint, EndPaint, HDC, MapWindowPoints, PAINTSTRUCT},
        },
        System::{LibraryLoader::GetModuleHandleW, SystemServices::SS_OWNERDRAW},
        UI::{
            Controls::{DRAWITEMSTRUCT, ODS_SELECTED},
            Input::KeyboardAndMouse::{GetFocus, SetFocus},
            WindowsAndMessaging::{
                BS_OWNERDRAW, CreateWindowExW, DC_HASDEFID, DM_GETDEFID, DefWindowProcW,
                DestroyWindow, DispatchMessageW, GetClientRect, GetCursorPos, GetDlgCtrlID,
                GetMessageW, HMENU, HTCAPTION, HTCLIENT, IDC_ARROW, IDCANCEL, IsDialogMessageW,
                LoadCursorW, MSG, PostQuitMessage, RegisterClassExW, SW_SHOWNORMAL,
                SetForegroundWindow, ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE,
                WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_DRAWITEM, WM_NCHITTEST, WM_PAINT, WNDCLASSEXW,
                WS_CHILD, WS_CLIPCHILDREN, WS_EX_APPWINDOW, WS_EX_CONTROLPARENT, WS_EX_TOPMOST,
                WS_POPUP, WS_TABSTOP, WS_VISIBLE,
            },
        },
    },
    core::{HSTRING, PCWSTR, Result, w},
};

use crate::{
    hover::{dress, screen_at},
    popup::{Painter, point},
    theme::{self, Theme, color},
};

const WIDTH: f32 = 420.0;
const SIDE: f32 = 24.0;
const TOP: f32 = 22.0;
const BOTTOM: f32 = 20.0;
const ICON: f32 = 34.0;
const BUTTON: f32 = 44.0;
const BUTTON_GAP: f32 = 10.0;

pub struct Choice {
    pub id: i32,
    pub text: &'static str,
    pub main: bool,
}

struct Button {
    choice: Choice,
    label: (IDWriteTextLayout, f32, f32),
    area: D2D_RECT_F,
}

struct Scene {
    painter: Painter,
    verdict: Option<Verdict>,
    theme: Theme,
    unit: f32,
    title: IDWriteTextLayout,
    title_y: f32,
    detail: IDWriteTextLayout,
    detail_y: f32,
    buttons: Vec<Button>,
    height: f32,
    answer: i32,
}

thread_local! {
    static SCENE: RefCell<Option<Scene>> = const { RefCell::new(None) };
}

pub fn ask(
    verdict: Option<Verdict>,
    title: &str,
    detail: &str,
    choices: Vec<Choice>,
) -> Result<i32> {
    let mut pointer = POINT::default();
    unsafe { GetCursorPos(&mut pointer)? };
    let (screen, scale) = screen_at(pointer);
    let scene = Scene::new(verdict, title, detail, choices, scale * theme::text_scale())?;
    let px = |value: f32| (value * scene.unit).round() as i32;
    let (width, height) = (px(WIDTH), px(scene.height));
    let left = screen.left + (screen.width() - width) / 2;
    let top = screen.top + (screen.height() - height) / 2;
    let theme = scene.theme;
    let mut parts = vec![
        (
            0,
            title.to_string(),
            (SIDE, TOP, WIDTH - SIDE * 2.0, scene.detail_y - TOP - 14.0),
        ),
        (
            0,
            detail.to_string(),
            (
                SIDE,
                scene.detail_y,
                WIDTH - SIDE * 2.0,
                scene.buttons[0].area.top - scene.detail_y - 20.0,
            ),
        ),
    ];
    for button in &scene.buttons {
        let area = button.area;
        parts.push((
            button.choice.id,
            button.choice.text.to_string(),
            (
                area.left,
                area.top,
                area.right - area.left,
                area.bottom - area.top,
            ),
        ));
    }
    unsafe {
        let program = GetModuleHandleW(None)?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(on_message),
            hInstance: program.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: w!("ExeplainWarning"),
            ..Default::default()
        };
        RegisterClassExW(&class);
        let window = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_APPWINDOW | WS_EX_CONTROLPARENT,
            class.lpszClassName,
            &HSTRING::from(title),
            WS_POPUP | WS_CLIPCHILDREN,
            left,
            top,
            width,
            height,
            None,
            None,
            Some(program.into()),
            None,
        )?;
        dress(window, &theme);
        let mut first = None;
        for (id, text, (x, y, wide, high)) in parts {
            let (class, style): (PCWSTR, WINDOW_STYLE) = if id == 0 {
                (w!("STATIC"), WINDOW_STYLE(SS_OWNERDRAW.0))
            } else {
                (w!("BUTTON"), WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32))
            };
            let part = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                &HSTRING::from(text),
                WS_CHILD | WS_VISIBLE | style,
                px(x),
                px(y),
                px(wide),
                px(high),
                Some(window),
                Some(HMENU(id as usize as _)),
                Some(program.into()),
                None,
            )?;
            if id != 0 && first.is_none() {
                first = Some(part);
            }
        }
        SCENE.with_borrow_mut(|slot| *slot = Some(scene));
        let _ = ShowWindow(window, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(window);
        let _ = SetFocus(first);
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            if !IsDialogMessageW(window, &message).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    Ok(SCENE
        .with_borrow_mut(Option::take)
        .map_or(0, |scene| scene.answer))
}

extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_PAINT => unsafe {
            let mut paint = PAINTSTRUCT::default();
            let canvas = BeginPaint(window, &mut paint);
            let mut area = RECT::default();
            let _ = GetClientRect(window, &mut area);
            draw(canvas, area, (0, 0), None);
            let _ = EndPaint(window, &paint);
        },
        WM_DRAWITEM => {
            let item = unsafe { &*(l.0 as *const DRAWITEMSTRUCT) };
            let mut corner = [POINT::default()];
            unsafe {
                MapWindowPoints(Some(item.hwndItem), Some(window), &mut corner);
            }
            let pressed = (item.itemState.0 & ODS_SELECTED.0 != 0).then_some(item.CtlID as i32);
            draw(item.hDC, item.rcItem, (corner[0].x, corner[0].y), pressed);
            return LRESULT(1);
        }
        DM_GETDEFID => {
            let id = unsafe { GetDlgCtrlID(GetFocus()) } as isize;
            return LRESULT(id | (DC_HASDEFID as isize) << 16);
        }
        WM_COMMAND => finish(window, (w.0 & 0xffff) as i32),
        WM_CLOSE => finish(window, IDCANCEL.0),
        WM_NCHITTEST => {
            let hit = unsafe { DefWindowProcW(window, message, w, l) };
            return if hit.0 == HTCLIENT as isize {
                LRESULT(HTCAPTION as isize)
            } else {
                hit
            };
        }
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    LRESULT(0)
}

fn finish(window: HWND, id: i32) {
    let known = SCENE.with_borrow_mut(|slot| {
        let Some(scene) = slot else { return false };
        let picked = scene.buttons.iter().any(|button| button.choice.id == id);
        if picked {
            scene.answer = id;
        } else if id == IDCANCEL.0 {
            scene.answer = scene.buttons.last().map_or(0, |button| button.choice.id);
        }
        picked || id == IDCANCEL.0
    });
    if known {
        unsafe {
            let _ = DestroyWindow(window);
        }
    }
}

fn draw(canvas: HDC, area: RECT, corner: (i32, i32), pressed: Option<i32>) {
    let focused = unsafe { GetDlgCtrlID(GetFocus()) };
    SCENE.with(|slot| {
        if let Ok(slot) = slot.try_borrow()
            && let Some(scene) = slot.as_ref()
        {
            let _ = scene.draw(canvas, area, corner, focused, pressed);
        }
    });
}

impl Scene {
    fn new(
        verdict: Option<Verdict>,
        title: &str,
        detail: &str,
        choices: Vec<Choice>,
        unit: f32,
    ) -> Result<Self> {
        let painter = Painter::new()?;
        let title_width = WIDTH - SIDE * 2.0 - ICON - 12.0;
        let (title, title_size) = painter.text(title, true, 18.0, title_width)?;
        let (detail, detail_size) = painter.text(detail, false, 14.0, WIDTH - SIDE * 2.0)?;
        let head = title_size.height.max(ICON);
        let detail_y = TOP + head + 14.0;
        let button_y = detail_y + detail_size.height + 20.0;
        let count = choices.len() as f32;
        let wide = (WIDTH - SIDE * 2.0 - BUTTON_GAP * (count - 1.0)) / count;
        let mut left = SIDE;
        let mut buttons = vec![];
        for choice in choices {
            let (label, size) = painter.text(choice.text, choice.main, 14.0, wide)?;
            let area = D2D_RECT_F {
                left,
                top: button_y,
                right: left + wide,
                bottom: button_y + BUTTON,
            };
            let label = (
                label,
                left + (wide - size.width) / 2.0,
                button_y + (BUTTON - size.height) / 2.0,
            );
            buttons.push(Button {
                choice,
                label,
                area,
            });
            left += wide + BUTTON_GAP;
        }
        Ok(Self {
            painter,
            verdict,
            theme: Theme::current(),
            unit,
            title,
            title_y: TOP + (head - title_size.height) / 2.0,
            detail,
            detail_y,
            buttons,
            height: (button_y + BUTTON + BOTTOM).ceil(),
            answer: 0,
        })
    }

    fn draw(
        &self,
        canvas: HDC,
        area: RECT,
        corner: (i32, i32),
        focused: i32,
        pressed: Option<i32>,
    ) -> Result<()> {
        let target = self.painter.canvas(canvas, area, self.unit)?;
        let target: &ID2D1RenderTarget = &target;
        let origin = (-corner.0 as f32 / self.unit, -corner.1 as f32 / self.unit);
        let theme = &self.theme;
        let brush = |rgb: u32| unsafe { target.CreateSolidColorBrush(&color(rgb), None) };
        let text = brush(theme.text)?;
        let tone = brush(theme.tint(self.verdict))?;
        let mark = brush(theme.mark)?;
        let quiet = brush(theme.quiet)?;
        let held = brush(theme.pressed)?;
        unsafe {
            target.BeginDraw();
            target.Clear(Some(&color(theme.back)));
            self.painter
                .mark(target, self.verdict, theme, (SIDE, TOP), ICON, origin)?;
            let plain = Default::default();
            target.DrawTextLayout(
                point((SIDE + ICON + 12.0, self.title_y)),
                &self.title,
                &text,
                plain,
            );
            target.DrawTextLayout(point((SIDE, self.detail_y)), &self.detail, &text, plain);
            for button in &self.buttons {
                let shape = |inset: f32| D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: button.area.left + inset,
                        top: button.area.top + inset,
                        right: button.area.right - inset,
                        bottom: button.area.bottom - inset,
                    },
                    radiusX: 6.0,
                    radiusY: 6.0,
                };
                let down = pressed == Some(button.choice.id);
                let ink = if button.choice.main {
                    target.FillRoundedRectangle(&shape(0.0), &tone);
                    &mark
                } else {
                    if down {
                        target.FillRoundedRectangle(&shape(0.0), &held);
                    }
                    target.DrawRoundedRectangle(&shape(0.5), &quiet, 1.0, None);
                    &text
                };
                if focused == button.choice.id {
                    target.DrawRoundedRectangle(&shape(3.0), ink, 2.0, None);
                }
                let (label, x, y) = &button.label;
                let sink = if down { 1.0 } else { 0.0 };
                target.DrawTextLayout(point((*x, *y + sink)), label, ink, plain);
            }
            target.EndDraw(None, None)
        }
    }
}
