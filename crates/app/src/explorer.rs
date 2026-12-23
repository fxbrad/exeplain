use std::{
    path::PathBuf,
    sync::mpsc::{Receiver, Sender},
    thread,
};

use windows::{
    Win32::{
        Foundation::{HWND, POINT},
        System::{
            Com::{
                CLSCTX_ALL, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance,
                CoInitializeEx, CoTaskMemFree, IServiceProvider,
            },
            Variant::VARIANT,
        },
        UI::{
            Accessibility::{
                CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationElement,
                IUIAutomationTreeWalker, UIA_ListItemControlTypeId,
            },
            Shell::{
                IFolderView2, IShellBrowser, IShellItem, IShellWindows, IWebBrowserApp,
                SID_STopLevelBrowser, SIGDN, SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY, SVGIO_ALLVIEW,
                ShellWindows,
            },
            WindowsAndMessaging::{
                FindWindowExW, GA_ROOT, GetAncestor, GetClassNameW, WindowFromPoint,
            },
        },
    },
    core::{Interface, PWSTR, Result, w},
};

use crate::place::Rect;

const SEARCH_LIMIT: i32 = 500;
const REPLY_LIMIT_MS: u32 = 1000;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Item {
    pub path: PathBuf,
    pub area: Rect,
}

#[derive(Clone, Copy)]
pub struct Question {
    pub id: u64,
    pub point: POINT,
}

pub fn window_at(point: POINT) -> Option<HWND> {
    let window = unsafe { GetAncestor(WindowFromPoint(point), GA_ROOT) };
    let mut name = [0u16; 32];
    let length = unsafe { GetClassNameW(window, &mut name) } as usize;
    (String::from_utf16_lossy(&name[..length]) == "CabinetWClass").then_some(window)
}

pub fn listen(questions: Receiver<Question>, answers: Sender<(u64, Option<Item>)>) {
    thread::spawn(move || {
        if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
            return;
        }
        let Ok(finder) = Finder::new() else { return };
        while let Ok(mut question) = questions.recv() {
            while let Ok(newer) = questions.try_recv() {
                question = newer;
            }
            let item = finder.item_at(question.point).ok().flatten();
            if answers.send((question.id, item)).is_err() {
                return;
            }
        }
    });
}

struct Finder {
    automation: IUIAutomation,
    walker: IUIAutomationTreeWalker,
    windows: IShellWindows,
}

impl Finder {
    fn new() -> Result<Self> {
        unsafe {
            let automation: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            automation.SetConnectionTimeout(REPLY_LIMIT_MS)?;
            automation.SetTransactionTimeout(REPLY_LIMIT_MS)?;
            let automation: IUIAutomation = automation.cast()?;
            Ok(Self {
                walker: automation.ControlViewWalker()?,
                automation,
                windows: CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?,
            })
        }
    }

    fn item_at(&self, point: POINT) -> Result<Option<Item>> {
        let Some(window) = window_at(point) else {
            return Ok(None);
        };
        let Some(element) = self.list_item_at(point)? else {
            return Ok(None);
        };
        let Some(view) = self.view_in(window)? else {
            return Ok(None);
        };
        let (name, index, area) = unsafe {
            (
                String::from_utf16_lossy(&element.CurrentName()?),
                String::from_utf16_lossy(&element.CurrentAutomationId()?)
                    .parse()
                    .ok(),
                element.CurrentBoundingRectangle()?,
            )
        };
        Ok(find(&view, &name, index)?.map(|path| Item {
            path,
            area: Rect {
                left: area.left,
                top: area.top,
                right: area.right,
                bottom: area.bottom,
            },
        }))
    }

    fn list_item_at(&self, point: POINT) -> Result<Option<IUIAutomationElement>> {
        let mut element = unsafe { self.automation.ElementFromPoint(point)? };
        for _ in 0..5 {
            if unsafe { element.CurrentControlType()? } == UIA_ListItemControlTypeId {
                return Ok(Some(element));
            }
            match unsafe { self.walker.GetParentElement(&element) } {
                Ok(parent) => element = parent,
                Err(_) => break,
            }
        }
        Ok(None)
    }

    fn view_in(&self, window: HWND) -> Result<Option<IFolderView2>> {
        let tab =
            unsafe { FindWindowExW(Some(window), None, w!("ShellTabWindowClass"), None) }.ok();
        for index in 0..unsafe { self.windows.Count()? } {
            let Ok(entry) = (unsafe { self.windows.Item(&VARIANT::from(index)) }) else {
                continue;
            };
            let Ok(app) = entry.cast::<IWebBrowserApp>() else {
                continue;
            };
            if !unsafe { app.HWND() }.is_ok_and(|handle| handle.0 == window.0 as isize) {
                continue;
            }
            let browser: IShellBrowser = unsafe {
                app.cast::<IServiceProvider>()?
                    .QueryService(&SID_STopLevelBrowser)?
            };
            if tab.is_some() && unsafe { browser.GetWindow() }.ok() != tab {
                continue;
            }
            return Ok(Some(unsafe { browser.QueryActiveShellView()?.cast()? }));
        }
        Ok(None)
    }
}

fn find(view: &IFolderView2, name: &str, index: Option<i32>) -> Result<Option<PathBuf>> {
    let item = |index: i32| unsafe { view.GetItem::<IShellItem>(index) };
    let matches =
        |item: &IShellItem| text(item, SIGDN_NORMALDISPLAY).is_ok_and(|text| text == name);
    if let Some(found) = index.and_then(|index| item(index).ok()).filter(matches) {
        return Ok(path(&found));
    }
    let count = unsafe { view.ItemCount(SVGIO_ALLVIEW)? };
    if count > SEARCH_LIMIT {
        return Ok(None);
    }
    let mut same = (0..count)
        .filter_map(|index| item(index).ok())
        .filter(matches);
    Ok(match (same.next(), same.next()) {
        (Some(only), None) => path(&only),
        _ => None,
    })
}

fn path(item: &IShellItem) -> Option<PathBuf> {
    text(item, SIGDN_FILESYSPATH).ok().map(PathBuf::from)
}

fn text(item: &IShellItem, form: SIGDN) -> Result<String> {
    unsafe {
        let raw: PWSTR = item.GetDisplayName(form)?;
        let text = raw.to_string();
        CoTaskMemFree(Some(raw.0.cast()));
        Ok(text?)
    }
}
