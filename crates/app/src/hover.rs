use std::{
    cell::RefCell,
    path::PathBuf,
    sync::mpsc::{Receiver, Sender, channel},
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{
            ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
        },
        Graphics::{
            Dwm::{
                DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
                DWMWCP_ROUNDSMALL, DwmSetWindowAttribute,
            },
            Gdi::{
                GetMonitorInfoW, HMONITOR, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO,
                MonitorFromPoint, ValidateRect,
            },
        },
        System::{LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
            },
            WindowsAndMessaging::{
                CS_DROPSHADOW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
                GetCursorPos, GetForegroundWindow, GetMessageW, HWND_TOPMOST, IDC_ARROW, IDC_HAND,
                LoadCursorW, MA_NOACTIVATE, MSG, PostQuitMessage, RegisterClassExW,
                RegisterWindowMessageW, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetCursor,
                SetTimer, SetWindowPos, SetWindowTextW, ShowWindow, TranslateMessage, WM_APP,
                WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_PAINT, WM_RBUTTONUP,
                WM_SETCURSOR, WM_TIMER, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
                WS_EX_TOPMOST, WS_POPUP,
            },
        },
    },
    core::{HSTRING, Result, w},
};

use crate::{
    checks::{self, Outcome},
    downloads,
    explorer::{self, Item, Question},
    place::{self, Rect},
    popup::{Content, Layout, Painter},
    theme::{self, Theme},
    tray,
};

const TRAY: u32 = WM_APP + 1;
const TICK: usize = 1;
const FAST_MS: u32 = 40;
const SLOW_MS: u32 = 250;
const REST: Duration = Duration::from_millis(180);
const LOOK_AGAIN: Duration = Duration::from_millis(300);
const LINGER: Duration = Duration::from_millis(220);
const PATIENCE: Duration = Duration::from_millis(250);
const GIVE_UP: Duration = Duration::from_secs(3);

struct Shown {
    item: Item,
    outcome: Option<Outcome>,
    more: bool,
    start_x: i32,
    area: Option<Rect>,
    layout: Option<Layout>,
    unit: f32,
    since: Instant,
    left_at: Option<Instant>,
}

struct App {
    window: HWND,
    painter: Painter,
    theme: Theme,
    ask: Sender<Question>,
    found: Receiver<(u64, Option<Item>)>,
    check: Sender<PathBuf>,
    checked: Receiver<(PathBuf, Outcome)>,
    pointer: POINT,
    still_since: Instant,
    asked: Option<(u64, Instant, POINT)>,
    looked_at: Option<Instant>,
    next_id: u64,
    shown: Option<Shown>,
    pointed: bool,
    dismissed: Option<PathBuf>,
    pace: u32,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

pub fn run() -> Result<()> {
    unsafe {
        let _only = CreateMutexW(None, false, w!("Local\\Exeplain"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(());
        }
        let program = GetModuleHandleW(None)?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(on_message),
            hInstance: program.into(),
            lpszClassName: w!("ExeplainPopup"),
            ..Default::default()
        };
        RegisterClassExW(&class);
        let window = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.lpszClassName,
            w!("Exeplain"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(program.into()),
            None,
        )?;
        let app = App::new(window)?;
        APP.with_borrow_mut(|slot| *slot = Some(app));
        tray::add(window, TRAY);
        downloads::watch();
        SetTimer(Some(window), TICK, SLOW_MS, None);
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    Ok(())
}

fn with_app<T: Default>(act: impl FnOnce(&mut App) -> T) -> T {
    APP.with(|slot| match slot.try_borrow_mut() {
        Ok(mut slot) => slot.as_mut().map(act).unwrap_or_default(),
        Err(_) => T::default(),
    })
}

extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_TIMER => with_app(App::tick),
        WM_PAINT => {
            with_app(App::paint);
            unsafe {
                let _ = ValidateRect(Some(window), None);
            }
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONUP => with_app(App::click),
        WM_SETCURSOR => {
            let shape = if with_app(|app| app.pointed) {
                IDC_HAND
            } else {
                IDC_ARROW
            };
            unsafe { SetCursor(LoadCursorW(None, shape).ok()) };
            return LRESULT(1);
        }
        TRAY => {
            let event = l.0 as u32 & 0xffff;
            if [WM_CONTEXTMENU, WM_RBUTTONUP, WM_LBUTTONUP].contains(&event) && tray::menu(window) {
                unsafe {
                    let _ = DestroyWindow(window);
                }
            }
        }
        WM_DESTROY => {
            tray::remove(window);
            unsafe { PostQuitMessage(0) };
        }
        _ if message == taskbar_restarted() => tray::add(window, TRAY),
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    LRESULT(0)
}

fn taskbar_restarted() -> u32 {
    thread_local!(static MESSAGE: u32 = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
    MESSAGE.with(|message| *message)
}

impl App {
    fn new(window: HWND) -> Result<Self> {
        let (ask, questions) = channel();
        let (answers, found) = channel();
        explorer::listen(questions, answers);
        let (check, paths) = channel();
        let (outcomes, checked) = channel();
        checks::listen(paths, outcomes);
        Ok(Self {
            window,
            painter: Painter::new()?,
            theme: Theme::current(),
            ask,
            found,
            check,
            checked,
            pointer: POINT::default(),
            still_since: Instant::now(),
            asked: None,
            looked_at: None,
            next_id: 0,
            shown: None,
            pointed: false,
            dismissed: None,
            pace: SLOW_MS,
        })
    }

    fn tick(&mut self) {
        let mut pointer = POINT::default();
        if unsafe { GetCursorPos(&mut pointer) }.is_err() {
            return self.hide();
        }
        if pointer != self.pointer {
            self.pointer = pointer;
            self.still_since = Instant::now();
        }
        self.collect();
        let over_popup = self
            .area()
            .is_some_and(|area| area.contains(pointer.x, pointer.y));
        let explorer = explorer::window_at(pointer)
            .filter(|window| *window == unsafe { GetForegroundWindow() });
        let busy = over_popup || explorer.is_some() || self.shown.is_some();
        self.set_pace(if busy { FAST_MS } else { SLOW_MS });
        self.point_at_button(over_popup);
        if pressed(VK_ESCAPE.0)
            || (!over_popup
                && [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
                    .iter()
                    .any(|key| pressed(key.0)))
        {
            if let Some(shown) = &self.shown {
                self.dismissed = Some(shown.item.path.clone());
            }
            self.still_since = Instant::now();
            return self.hide();
        }
        if over_popup {
            self.stay();
        } else if explorer.is_some() {
            self.look();
        } else {
            self.leave();
        }
        self.reveal();
    }

    fn collect(&mut self) {
        while let Ok((id, item)) = self.found.try_recv() {
            let Some((expected, _, point)) = self.asked else {
                continue;
            };
            if id != expected {
                continue;
            }
            self.asked = None;
            let over_popup = self
                .area()
                .is_some_and(|area| area.contains(self.pointer.x, self.pointer.y));
            if over_popup || point != self.pointer {
                continue;
            }
            match item.filter(|item| checks::wanted(&item.path)) {
                Some(item) => self.arrive(item, point.x),
                None => {
                    self.dismissed = None;
                    self.hide();
                }
            }
        }
        while let Ok((path, outcome)) = self.checked.try_recv() {
            if let Some(shown) = self.shown.as_mut().filter(|shown| shown.item.path == path) {
                shown.outcome = Some(outcome);
                shown.layout = None;
            }
        }
    }

    fn arrive(&mut self, item: Item, start_x: i32) {
        if self.dismissed.as_ref() == Some(&item.path) {
            return;
        }
        self.dismissed = None;
        if self.shown.as_ref().is_some_and(|shown| shown.item == item) {
            return self.stay();
        }
        self.hide();
        let _ = self.check.send(item.path.clone());
        self.shown = Some(Shown {
            item,
            outcome: None,
            more: false,
            start_x,
            area: None,
            layout: None,
            unit: 1.0,
            since: Instant::now(),
            left_at: None,
        });
    }

    fn look(&mut self) {
        if let Some(shown) = &self.shown {
            let POINT { x, y } = self.pointer;
            let travelling = shown
                .area
                .is_some_and(|area| place::on_the_way(shown.item.area, area, shown.start_x, x, y));
            if travelling || shown.item.area.contains(x, y) {
                self.stay();
            } else {
                self.leave();
            }
        }
        if self.still_since.elapsed() < REST {
            return;
        }
        if self
            .asked
            .is_some_and(|(_, when, _)| when.elapsed() < GIVE_UP)
        {
            return;
        }
        let already = self.looked_at.is_some_and(|when| when > self.still_since);
        if already
            && self
                .looked_at
                .is_some_and(|when| when.elapsed() < LOOK_AGAIN)
        {
            return;
        }
        self.next_id += 1;
        let question = Question {
            id: self.next_id,
            point: self.pointer,
        };
        if self.ask.send(question).is_ok() {
            self.looked_at = Some(Instant::now());
            self.asked = Some((question.id, Instant::now(), question.point));
        }
    }

    fn stay(&mut self) {
        if let Some(shown) = &mut self.shown {
            shown.left_at = None;
        }
    }

    fn leave(&mut self) {
        let Some(shown) = &mut self.shown else { return };
        if shown.left_at.get_or_insert_with(Instant::now).elapsed() > LINGER {
            self.hide();
        }
    }

    fn reveal(&mut self) {
        let Some(shown) = &mut self.shown else { return };
        let waiting = shown.outcome.is_none() && shown.since.elapsed() < PATIENCE;
        if shown.layout.is_some() || waiting {
            return;
        }
        let content = Content::new(shown.outcome.as_ref(), shown.more);
        let Ok(layout) = self.painter.layout(&content) else {
            return self.hide();
        };
        let (screen, scale) = screen_at(self.pointer);
        let unit = scale * theme::text_scale();
        let size = (
            (layout.width * unit).ceil() as i32,
            (layout.height * unit).ceil() as i32,
        );
        let area = match shown.area {
            Some(area) => place::clamp(area.left, area.top, size, screen),
            None => place::beside(shown.item.area, shown.start_x, size, screen, scale),
        };
        shown.area = Some(area);
        shown.unit = unit;
        shown.layout = Some(layout);
        let name = shown.item.path.file_name().unwrap_or_default();
        let title = HSTRING::from(format!("{}: {}", name.to_string_lossy(), content.headline));
        self.theme = Theme::current();
        self.painter.forget_window();
        self.dress();
        unsafe {
            let _ = SetWindowTextW(self.window, &title);
            let _ = SetWindowPos(
                self.window,
                Some(HWND_TOPMOST),
                area.left,
                area.top,
                area.width(),
                area.height(),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = InvalidateRect(Some(self.window), None, false);
        }
    }

    fn dress(&self) {
        let set = |attribute, value: u32| unsafe {
            let _ = DwmSetWindowAttribute(
                self.window,
                attribute,
                (&raw const value).cast(),
                size_of::<u32>() as u32,
            );
        };
        set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUNDSMALL.0 as u32);
        set(DWMWA_USE_IMMERSIVE_DARK_MODE, self.theme.dark.into());
        set(DWMWA_BORDER_COLOR, theme::colorref(self.theme.edge));
    }

    fn hide(&mut self) {
        if self.shown.take().is_some_and(|shown| shown.area.is_some()) {
            self.pointed = false;
            self.painter.forget_window();
            unsafe {
                let _ = ShowWindow(self.window, SW_HIDE);
            }
        }
    }

    fn paint(&mut self) {
        let Some(shown) = &self.shown else { return };
        if let (Some(area), Some(layout)) = (shown.area, &shown.layout) {
            let size = (area.width(), area.height());
            let _ = self.painter.paint(
                self.window,
                size,
                shown.unit,
                layout,
                &self.theme,
                self.pointed,
            );
        }
    }

    fn click(&mut self) {
        if let Some(shown) = self.shown.as_mut().filter(|_| self.pointed) {
            shown.more = !shown.more;
            shown.layout = None;
            self.reveal();
        }
    }

    fn point_at_button(&mut self, over_popup: bool) {
        let pointed = over_popup
            && self
                .button()
                .is_some_and(|button| button.contains(self.pointer.x, self.pointer.y));
        if pointed != self.pointed {
            self.pointed = pointed;
            unsafe {
                let _ = InvalidateRect(Some(self.window), None, false);
            }
        }
    }

    fn button(&self) -> Option<Rect> {
        let shown = self.shown.as_ref()?;
        let (area, button) = (shown.area?, shown.layout.as_ref()?.button?);
        let px = |value: f32| (value * shown.unit).round() as i32;
        Some(Rect {
            left: area.left + px(button.left),
            top: area.top + px(button.top),
            right: area.left + px(button.right),
            bottom: area.top + px(button.bottom),
        })
    }

    fn area(&self) -> Option<Rect> {
        self.shown.as_ref()?.area
    }

    fn set_pace(&mut self, pace: u32) {
        if pace != self.pace {
            self.pace = pace;
            unsafe { SetTimer(Some(self.window), TICK, pace, None) };
        }
    }
}

fn pressed(key: u16) -> bool {
    (unsafe { GetAsyncKeyState(key.into()) }) < 0
}

fn screen_at(point: POINT) -> (Rect, f32) {
    unsafe {
        let monitor: HMONITOR = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let (mut dpi, mut other) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut other);
        let RECT {
            left,
            top,
            right,
            bottom,
        } = info.rcWork;
        let area = Rect {
            left,
            top,
            right,
            bottom,
        };
        (area, dpi as f32 / 96.0)
    }
}
