#![cfg(windows)]

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap,
            CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits,
            ReleaseDC, SRCCOPY, SelectObject,
        },
        System::Com::{
            CLSCTX_ALL, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance,
            CoInitializeEx, IServiceProvider,
        },
        System::Variant::VARIANT,
        UI::Shell::{
            IFolderView2, IShellBrowser, IShellWindows, IWebBrowserApp, SID_STopLevelBrowser,
            ShellWindows,
        },
        UI::{
            Accessibility::{
                CUIAutomation8, IUIAutomation, IUIAutomationElement, TreeScope_Descendants,
                UIA_ListItemControlTypeId,
            },
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            Input::KeyboardAndMouse::{
                INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT,
                SendInput,
            },
            WindowsAndMessaging::{
                FindWindowExW, FindWindowW, GA_ROOT, GetAncestor, GetClassNameW, GetCursorPos,
                GetForegroundWindow, GetSystemMetrics, GetWindowRect, GetWindowTextW,
                IsWindowVisible, PostMessageW, SM_CXSCREEN, SM_CYSCREEN, SetCursorPos,
                SetForegroundWindow, WM_CLOSE, WindowFromPoint,
            },
        },
    },
    core::{Interface, w},
};

struct Stage {
    app: Child,
    folder: PathBuf,
    explorer: HWND,
    automation: IUIAutomation,
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = self.app.kill();
        let _ = self.app.wait();
        unsafe {
            let _ = PostMessageW(
                Some(self.explorer),
                WM_CLOSE,
                Default::default(),
                Default::default(),
            );
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn wait<T>(what: &str, mut attempt: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = attempt() {
            return found;
        }
        if start.elapsed() > Duration::from_secs(20) {
            picture("failed");
            describe();
            panic!("gave up waiting for {what}");
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn popup() -> Option<(HWND, String)> {
    unsafe {
        let window = FindWindowW(w!("ExeplainPopup"), None).ok()?;
        if !IsWindowVisible(window).as_bool() {
            return None;
        }
        let mut text = [0u16; 200];
        let length = GetWindowTextW(window, &mut text) as usize;
        Some((window, String::from_utf16_lossy(&text[..length])))
    }
}

fn describe() {
    unsafe {
        let mut pointer = POINT::default();
        let _ = GetCursorPos(&mut pointer);
        let under = GetAncestor(WindowFromPoint(pointer), GA_ROOT);
        for (what, window) in [("front", GetForegroundWindow()), ("under", under)] {
            let mut name = [0u16; 64];
            let length = GetClassNameW(window, &mut name) as usize;
            println!(
                "{what}: {window:?} {}",
                String::from_utf16_lossy(&name[..length])
            );
        }
        println!("pointer: {pointer:?}, popup: {:?}", popup());
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).unwrap();
        println!("front windows: {:?}", windows.Count());
        for index in 0..windows.Count().unwrap_or(0) {
            let Ok(entry) = windows.Item(&VARIANT::from(index)) else {
                continue;
            };
            let app: IWebBrowserApp = entry.cast().unwrap();
            let tab = FindWindowExW(
                Some(GetForegroundWindow()),
                None,
                w!("ShellTabWindowClass"),
                None,
            );
            println!("front window {index}: {:?}, tab {tab:?}", app.HWND());
            for service in [SID_STopLevelBrowser, IShellBrowser::IID] {
                let browser = app
                    .cast::<IServiceProvider>()
                    .and_then(|provider| provider.QueryService::<IShellBrowser>(&service));
                let window = browser.as_ref().map(|browser| browser.GetWindow());
                let view = browser.as_ref().map(|browser| {
                    browser
                        .QueryActiveShellView()
                        .and_then(|view| view.cast::<IFolderView2>())
                });
                println!("front browser: {window:?}, view {view:?}");
            }
        }
    }
}

fn area(window: HWND) -> RECT {
    let mut area = RECT::default();
    unsafe { GetWindowRect(window, &mut area).unwrap() };
    area
}

fn picture(name: &str) {
    let Some(folder) = env::var_os("EXEPLAIN_PICTURES") else {
        return;
    };
    unsafe {
        let (width, height) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        SelectObject(memory, bitmap.into());
        BitBlt(
            memory,
            0,
            0,
            width,
            height,
            Some(screen),
            0,
            0,
            SRCCOPY | CAPTUREBLT,
        )
        .unwrap();
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut info = BITMAPINFO {
            bmiHeader: header,
            ..Default::default()
        };
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        GetDIBits(
            memory,
            bitmap,
            0,
            height as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(memory);
        let _ = DeleteObject(bitmap.into());
        ReleaseDC(None, screen);
        let mut file = b"BM".to_vec();
        file.extend((54 + pixels.len() as u32).to_le_bytes());
        file.extend(0u32.to_le_bytes());
        file.extend(54u32.to_le_bytes());
        file.extend(40u32.to_le_bytes());
        file.extend(width.to_le_bytes());
        file.extend(height.to_le_bytes());
        file.extend(1u16.to_le_bytes());
        file.extend(32u16.to_le_bytes());
        file.extend([0u8; 24]);
        file.extend(pixels);
        fs::create_dir_all(&folder).unwrap();
        fs::write(Path::new(&folder).join(format!("{name}.bmp")), file).unwrap();
    }
}

impl Stage {
    fn open() -> Self {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
        }
        let folder = env::temp_dir().join("exeplain-hover");
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join("hello.cmd"),
            "@echo off\r\necho Hello\r\npause\r\n",
        )
        .unwrap();
        fs::write(folder.join("hello.txt"), "Hello").unwrap();
        fs::write(folder.join("tidy.cmd"), "del /q *.tmp\r\n").unwrap();
        let app = Command::new(env!("CARGO_BIN_EXE_exeplain"))
            .spawn()
            .unwrap();
        Command::new("explorer.exe").arg(&folder).status().unwrap();
        let explorer = wait("File Explorer", || unsafe {
            FindWindowW(w!("CabinetWClass"), None).ok()
        });
        let automation = unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) };
        let stage = Self {
            app,
            folder,
            explorer,
            automation: automation.unwrap(),
        };
        wait("the files", || (stage.items().len() == 3).then_some(()));
        unsafe {
            let _ = SetForegroundWindow(explorer);
        }
        stage
    }

    fn items(&self) -> Vec<IUIAutomationElement> {
        unsafe {
            let Ok(root) = self.automation.ElementFromHandle(self.explorer) else {
                return vec![];
            };
            let everything = self.automation.CreateTrueCondition().unwrap();
            let Ok(found) = root.FindAll(TreeScope_Descendants, &everything) else {
                return vec![];
            };
            (0..found.Length().unwrap_or(0))
                .filter_map(|index| found.GetElement(index).ok())
                .filter(|item| item.CurrentControlType() == Ok(UIA_ListItemControlTypeId))
                .filter(|item| {
                    item.CurrentName().is_ok_and(|name| {
                        let name = String::from_utf16_lossy(&name);
                        name.starts_with("hello") || name.starts_with("tidy")
                    })
                })
                .collect()
        }
    }

    fn point_at(&self, row: usize) {
        let item = &self.items()[row];
        let place = unsafe { item.CurrentBoundingRectangle().unwrap() };
        let (name, id) = unsafe { (item.CurrentName(), item.CurrentAutomationId()) };
        println!("row {row}: {place:?} {name:?} {id:?}");
        glide(POINT {
            x: place.left + 60,
            y: (place.top + place.bottom) / 2,
        });
    }
}

fn glide(to: POINT) {
    for step in (0..5).rev() {
        unsafe { SetCursorPos(to.x + step * 2, to.y).unwrap() };
        thread::sleep(Duration::from_millis(15));
    }
}

fn click() {
    let press = |flags| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let inputs = [press(MOUSEEVENTF_LEFTDOWN), press(MOUSEEVENTF_LEFTUP)];
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
}

#[test]
#[ignore = "moves the mouse and opens File Explorer"]
fn answers_beside_the_file() {
    let stage = Stage::open();

    stage.point_at(0);
    let (window, _) = wait("the answer for hello.cmd", || {
        popup().filter(|(_, text)| text == "hello.cmd: We think it’s safe")
    });
    thread::sleep(Duration::from_millis(1200));
    picture("safe");

    let small = area(window);
    glide(POINT {
        x: small.right - 24,
        y: (small.top + small.bottom) / 2,
    });
    thread::sleep(Duration::from_millis(400));
    assert!(popup().is_some(), "the popup closed on the way to it");
    click();
    wait("the reason", || {
        (area(window).bottom - area(window).top > (small.bottom - small.top) * 2).then_some(())
    });
    thread::sleep(Duration::from_millis(400));
    picture("why");

    stage.point_at(1);
    wait("no answer for hello.txt", || {
        popup().is_none().then_some(())
    });
    thread::sleep(Duration::from_millis(800));
    assert_eq!(popup().map(|(_, text)| text), None);

    stage.point_at(2);
    wait("the answer for tidy.cmd", || {
        popup().filter(|(_, text)| text == "tidy.cmd: Not sure about this one")
    });
    thread::sleep(Duration::from_millis(300));
    picture("unsure");

    unsafe { SetCursorPos(2, 2).unwrap() };
    wait("the popup to close", || popup().is_none().then_some(()));
}
