use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    ffi::OsString,
    mem,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};

use exeplain_common::{Report, Verdict};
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
        System::{
            DataExchange::COPYDATASTRUCT,
            LibraryLoader::GetModuleHandleW,
            Threading::{CreateMutexW, GetCurrentProcessId},
        },
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
            },
            WindowsAndMessaging::{
                CS_DROPSHADOW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
                FindWindowW, GetCursorPos, GetForegroundWindow, GetMessageW,
                GetWindowThreadProcessId, HWND_TOPMOST, IDC_ARROW, IDC_HAND, LoadCursorW,
                MA_NOACTIVATE, MSG, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW,
                SMTO_ABORTIFHUNG, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SendMessageTimeoutW,
                SetCursor, SetTimer, SetWindowPos, SetWindowTextW, ShowWindow, TranslateMessage,
                WM_APP, WM_CONTEXTMENU, WM_COPYDATA, WM_DESTROY, WM_LBUTTONUP, WM_MOUSEACTIVATE,
                WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER, WNDCLASSEXW, WS_EX_NOACTIVATE,
                WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WindowFromPoint,
            },
        },
    },
    core::{HSTRING, Result, w},
};

use crate::{
    checks::{self, Outcome},
    danger, downloads,
    explorer::{self, Item, Question},
    place::{self, Rect},
    popup::{Action, Content, Layout, Painter},
    reading::{self, Desk, Finished, Step},
    theme::{self, Theme},
    tray,
};

const TRAY: u32 = WM_APP + 1;
const TICK: usize = 1;
const EXPLAIN: usize = 1;
const LONGEST_PATH: usize = 32_768;
const FAST_MS: u32 = 40;
const SLOW_MS: u32 = 250;
const REST: Duration = Duration::from_millis(180);
const LOOK_AGAIN: Duration = Duration::from_millis(300);
const LINGER: Duration = Duration::from_millis(220);
const PATIENCE: Duration = Duration::from_millis(250);
const GIVE_UP: Duration = Duration::from_secs(3);

struct Shown {
    item: Item,
    pinned: bool,
    outcome: Option<Outcome>,
    more: bool,
    step: Step,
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
    pointed: Option<Action>,
    read: Sender<(PathBuf, Report)>,
    finished: Receiver<Finished>,
    desk: Arc<Desk>,
    waiting: HashSet<PathBuf>,
    answers: HashMap<String, Report>,
    problems: HashMap<PathBuf, String>,
    dismissed: Option<PathBuf>,
    was_on_own: bool,
    pace: u32,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static ASKED: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

pub fn running() -> Option<HWND> {
    unsafe { FindWindowW(w!("ExeplainPopup"), None) }.ok()
}

pub fn explain(path: PathBuf) -> Result<()> {
    let Some(window) = running() else {
        return run(Some(path));
    };
    let path: Vec<u16> = path.as_os_str().encode_wide().collect();
    let note = COPYDATASTRUCT {
        dwData: EXPLAIN,
        cbData: size_of_val(path.as_slice()) as u32,
        lpData: path.as_ptr().cast_mut().cast(),
    };
    unsafe {
        SendMessageTimeoutW(
            window,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&raw const note as isize),
            SMTO_ABORTIFHUNG,
            5000,
            None,
        );
    }
    Ok(())
}

pub fn run(asked: Option<PathBuf>) -> Result<()> {
    ASKED.set(asked);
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
        WM_COPYDATA => {
            let note = unsafe { &*(l.0 as *const COPYDATASTRUCT) };
            let length = note.cbData as usize / size_of::<u16>();
            if note.dwData != EXPLAIN || note.lpData.is_null() || length > LONGEST_PATH {
                return LRESULT(0);
            }
            let path: Vec<u16> = (0..length)
                .map(|index| unsafe { note.lpData.cast::<u16>().add(index).read_unaligned() })
                .collect();
            ASKED.set(Some(OsString::from_wide(&path).into()));
            return LRESULT(1);
        }
        WM_SETCURSOR => {
            let shape = if with_app(|app| app.pointed.is_some()) {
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
        let (read, jobs) = channel();
        let (done, finished) = channel();
        let desk = reading::listen(jobs, done);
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
            pointed: None,
            read,
            finished,
            desk,
            waiting: HashSet::new(),
            answers: HashMap::new(),
            problems: HashMap::new(),
            dismissed: None,
            was_on_own: false,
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
        if let Some(path) = ASKED.take() {
            self.explain(path);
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
        let own = over_own_window(pointer);
        let was_on_own = mem::replace(&mut self.was_on_own, own);
        let (escape, click) = presses();
        if escape || click && !over_popup && !(self.is_pinned() && (own || was_on_own)) {
            if let Some(shown) = &self.shown {
                self.dismissed = Some(shown.item.path.clone());
            }
            self.still_since = Instant::now();
            return self.hide();
        }
        if over_popup || self.is_pinned() {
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
            let outcome = self.improve(outcome);
            if let Some(shown) = self.shown.as_mut().filter(|shown| shown.item.path == path) {
                let start = shown.pinned && outcome.undecided().is_some();
                shown.outcome = Some(outcome);
                shown.layout = None;
                if start {
                    self.start_reading();
                }
            }
        }
        while let Ok(done) = self.finished.try_recv() {
            self.finish(done);
        }
        if let Some(shown) = &mut self.shown {
            let step = if self.waiting.contains(&shown.item.path) {
                match self.desk.step(&shown.item.path) {
                    Step::Waiting => Step::Reading,
                    step => step,
                }
            } else {
                Step::Waiting
            };
            if step != shown.step {
                shown.step = step;
                shown.layout = None;
            }
        }
    }

    fn improve(&self, outcome: Outcome) -> Outcome {
        let better = outcome
            .undecided()
            .and_then(|report| self.answers.get(&report.sha256));
        match better {
            Some(report) => Outcome::Checked(Box::new(report.clone())),
            None => outcome,
        }
    }

    fn finish(&mut self, done: Finished) {
        self.waiting.remove(&done.path);
        self.problems.remove(&done.path);
        let mut shown = self
            .shown
            .as_mut()
            .filter(|shown| shown.item.path == done.path);
        if let Some(shown) = &mut shown {
            shown.layout = None;
        }
        match done.result {
            Ok(report) => {
                if let Some(shown) = shown {
                    shown.outcome = Some(Outcome::Checked(Box::new(report.clone())));
                } else if report.verdict == Verdict::Unsafe {
                    danger::warn(&done.path, &report);
                }
                self.answers.insert(done.sha256, report);
            }
            Err(Some(problem)) => {
                if let Some(shown) = shown {
                    shown.more = true;
                }
                self.problems.insert(done.path, problem);
            }
            Err(None) => {}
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
        self.show(item, start_x, false);
    }

    fn explain(&mut self, path: PathBuf) {
        if !checks::wanted(&path) {
            return;
        }
        presses();
        self.asked = None;
        self.dismissed = None;
        let POINT { x, y } = self.pointer;
        let area = Rect {
            left: x - 12,
            top: y - 12,
            right: x + 12,
            bottom: y + 12,
        };
        self.show(Item { path, area }, x, true);
    }

    fn show(&mut self, item: Item, start_x: i32, pinned: bool) {
        self.hide();
        let _ = self.check.send(item.path.clone());
        self.shown = Some(Shown {
            item,
            pinned,
            outcome: None,
            more: pinned,
            step: Step::Waiting,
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
        let content = match (Content::at(shown.step), &shown.outcome) {
            (Some(content), _) => content,
            (None, None) => Content::busy("Checking it now…".into(), vec![]),
            (None, Some(outcome)) => {
                let problem = self.problems.get(&shown.item.path).map(String::as_str);
                Content::new(outcome, problem, shown.more)
            }
        };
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
        dress(self.window, &self.theme);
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

    fn hide(&mut self) {
        if self.shown.take().is_some_and(|shown| shown.area.is_some()) {
            self.pointed = None;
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
        let (Some(shown), Some(action)) = (&mut self.shown, self.pointed) else {
            return;
        };
        match action {
            Action::Why => shown.more = !shown.more,
            Action::Stop => self.desk.stop(),
            Action::Check => self.start_reading(),
        }
        if let Some(shown) = &mut self.shown {
            shown.layout = None;
        }
        self.reveal();
    }

    fn start_reading(&mut self) {
        let Some(shown) = &mut self.shown else { return };
        let quick = shown.outcome.as_ref().and_then(Outcome::undecided).cloned();
        let path = shown.item.path.clone();
        if let Some(quick) = quick
            && self.waiting.insert(path.clone())
        {
            shown.step = Step::Reading;
            shown.layout = None;
            let _ = self.read.send((path, quick));
        }
    }

    fn is_pinned(&self) -> bool {
        self.shown.as_ref().is_some_and(|shown| shown.pinned)
    }

    fn point_at_button(&mut self, over_popup: bool) {
        let pointed = self.button_at_pointer().filter(|_| over_popup);
        if pointed != self.pointed {
            self.pointed = pointed;
            unsafe {
                let _ = InvalidateRect(Some(self.window), None, false);
            }
        }
    }

    fn button_at_pointer(&self) -> Option<Action> {
        let shown = self.shown.as_ref()?;
        let area = shown.area?;
        let x = (self.pointer.x - area.left) as f32 / shown.unit;
        let y = (self.pointer.y - area.top) as f32 / shown.unit;
        let buttons = &shown.layout.as_ref()?.buttons;
        buttons
            .iter()
            .find(|(_, at)| (at.left..at.right).contains(&x) && (at.top..at.bottom).contains(&y))
            .map(|(action, _)| *action)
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

fn over_own_window(pointer: POINT) -> bool {
    unsafe {
        let mut id = 0;
        GetWindowThreadProcessId(WindowFromPoint(pointer), Some(&mut id));
        id == GetCurrentProcessId()
    }
}

fn presses() -> (bool, bool) {
    let [escape, left, right, middle] = [VK_ESCAPE, VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
        .map(|key| unsafe { GetAsyncKeyState(key.0.into()) } != 0);
    (escape, left || right || middle)
}

pub fn screen_at(point: POINT) -> (Rect, f32) {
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

pub fn dress(window: HWND, theme: &Theme) {
    let set = |attribute, value: u32| unsafe {
        let _ = DwmSetWindowAttribute(
            window,
            attribute,
            (&raw const value).cast(),
            size_of::<u32>() as u32,
        );
    };
    set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUNDSMALL.0 as u32);
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, theme.dark.into());
    set(DWMWA_BORDER_COLOR, theme::colorref(theme.edge));
}
