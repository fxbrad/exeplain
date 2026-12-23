use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{self, Command},
    thread,
    time::Duration,
};

use exeplain_engine::extensions;
use windows::{
    Win32::{
        Foundation::{CloseHandle, LPARAM, WAIT_OBJECT_0, WPARAM},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, IPersistFile,
            },
            Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
        },
        UI::{
            Shell::{
                FOLDERID_Programs, FOLDERID_UserProgramFiles, IShellLinkW, KF_FLAG_CREATE,
                SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, SHGetKnownFolderPath, ShellLink,
            },
            WindowsAndMessaging::{GetWindowThreadProcessId, PostMessageW, WM_CLOSE},
        },
    },
    core::{GUID, HSTRING, Interface, Result},
};

use crate::{
    dialog::{Choice, ask},
    hover, settings,
};

const YES: i32 = 100;
const NO: i32 = 101;
const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Exeplain";
const CLOSING_MS: u32 = 10_000;

struct Places {
    folder: PathBuf,
    program: PathBuf,
    shortcut: PathBuf,
}

impl Places {
    fn find() -> Result<Self> {
        let folder = known_folder(&FOLDERID_UserProgramFiles)?.join("Exeplain");
        Ok(Self {
            program: folder.join("exeplain.exe"),
            shortcut: known_folder(&FOLDERID_Programs)?.join("Exeplain.lnk"),
            folder,
        })
    }
}

pub fn start() -> Result<()> {
    let here = env::current_exe()?;
    let places = Places::find()?;
    if same_place(&here, &places.program) {
        if hover::running().is_none() {
            return hover::run(None);
        }
        return ready();
    }
    let installed = places.program.exists();
    if installed && fs::read(&here)? == fs::read(&places.program)? {
        Command::new(&places.program).arg("--quiet").spawn()?;
        return ready();
    }
    let (title, detail) = if installed {
        (
            "Update Exeplain?",
            "This replaces the copy on your PC. Your settings stay as they are.",
        )
    } else {
        (
            "Install Exeplain?",
            "It adds a small popup to File Explorer that says whether a file looks safe. \
             It starts with Windows, and you can turn that off from its icon beside the clock.",
        )
    };
    let agree = if installed { "Update" } else { "Install" };
    if question(title, detail, agree, "Not now")? != YES {
        return Ok(());
    }
    match put(&here, &places, !installed) {
        Ok(()) => ready(),
        Err(problem) => tell(
            "Exeplain couldn’t be installed",
            &format!("Quit Exeplain if it’s running, then try again. Windows said: {problem}"),
        ),
    }
}

pub fn remove() -> Result<()> {
    let agreed = question(
        "Remove Exeplain?",
        "Its AI and settings are removed too. Your own files aren’t touched.",
        "Remove",
        "Keep it",
    )?;
    if agreed != YES {
        return Ok(());
    }
    let places = Places::find()?;
    match take_away(&places) {
        Ok(()) => tell(
            "Exeplain has been removed",
            "It’s gone from File Explorer and won’t start with Windows any more.",
        ),
        Err(problem) => tell(
            "Exeplain couldn’t be removed",
            &format!("Quit Exeplain if it’s running, then try again. Windows said: {problem}"),
        ),
    }
}

fn put(here: &Path, places: &Places, first_time: bool) -> io::Result<()> {
    let program = fs::read(here)?;
    fs::create_dir_all(&places.folder)?;
    let fresh = places.folder.join("exeplain.new");
    let placed = fs::write(&fresh, &program)
        .and_then(|()| stop_running())
        .and_then(|()| patiently(|| fs::rename(&fresh, &places.program)));
    if let Err(problem) = placed {
        let _ = fs::remove_file(&fresh);
        return Err(problem);
    }
    if first_time {
        settings::start_with_windows(&places.program);
    }
    add_shortcut(places)?;
    register(places, program.len());
    add_menu_item(&places.program);
    Command::new(&places.program).arg("--quiet").spawn()?;
    Ok(())
}

fn take_away(places: &Places) -> io::Result<()> {
    stop_running()?;
    settings::set_starts_with_windows(false);
    for extension in extensions() {
        settings::delete(&menu_key(extension));
    }
    changed();
    let _ = fs::remove_file(&places.shortcut);
    if let Some(data) = settings::data_folder().filter(|data| data.exists()) {
        patiently(|| fs::remove_dir_all(&data))?;
    }
    if places.program.exists() {
        let aside = env::temp_dir();
        let _ = env::set_current_dir(&aside);
        let aside = aside.join(format!("exeplain-removed-{}.exe", process::id()));
        fs::rename(&places.program, aside)?;
    }
    let _ = fs::remove_dir(&places.folder);
    settings::delete(UNINSTALL);
    Ok(())
}

fn stop_running() -> io::Result<()> {
    let Some(window) = hover::running() else {
        return Ok(());
    };
    unsafe {
        let mut id = 0;
        GetWindowThreadProcessId(window, Some(&mut id));
        let process = OpenProcess(PROCESS_SYNCHRONIZE, false, id)?;
        let asked = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
        let closed = asked.is_ok() && WaitForSingleObject(process, CLOSING_MS) == WAIT_OBJECT_0;
        let _ = CloseHandle(process);
        if closed {
            Ok(())
        } else {
            Err(io::Error::other("Exeplain is still running."))
        }
    }
}

fn patiently(mut attempt: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    for _ in 0..20 {
        if attempt().is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(250));
    }
    attempt()
}

fn add_shortcut(places: &Places) -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(places.program.as_path()))?;
        let file: IPersistFile = link.cast()?;
        file.Save(&HSTRING::from(places.shortcut.as_path()), true)
    }
}

fn register(places: &Places, size: usize) {
    let program = places.program.display();
    let text = |name, value: &str| settings::write_text(UNINSTALL, name, value);
    let number = |name, value| settings::write_number(UNINSTALL, name, value);
    text("DisplayName", "Exeplain");
    text("DisplayVersion", env!("CARGO_PKG_VERSION"));
    text("Publisher", "Exeplain");
    text("DisplayIcon", &program.to_string());
    text("InstallLocation", &places.folder.display().to_string());
    text("URLInfoAbout", env!("CARGO_PKG_REPOSITORY"));
    text("UninstallString", &format!("\"{program}\" --uninstall"));
    number("EstimatedSize", (size / 1024) as u32);
    number("NoModify", 1);
    number("NoRepair", 1);
}

fn add_menu_item(program: &Path) {
    let program = program.display();
    for extension in extensions() {
        let key = menu_key(extension);
        settings::write_text(&key, "", "What does this do?");
        settings::write_text(&key, "Icon", &program.to_string());
        settings::write_text(&key, "MultiSelectModel", "Single");
        settings::write_text(
            &format!(r"{key}\command"),
            "",
            &format!("\"{program}\" --explain \"%1\""),
        );
    }
    changed();
}

fn menu_key(extension: &str) -> String {
    format!(r"Software\Classes\SystemFileAssociations\.{extension}\shell\Exeplain")
}

fn changed() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

fn known_folder(id: &GUID) -> Result<PathBuf> {
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_CREATE, None)?;
        let folder = path.to_hstring().to_os_string();
        CoTaskMemFree(Some(path.0.cast()));
        Ok(folder.into())
    }
}

fn same_place(one: &Path, other: &Path) -> bool {
    match (fs::canonicalize(one), fs::canonicalize(other)) {
        (Ok(one), Ok(other)) => one == other,
        _ => false,
    }
}

fn ready() -> Result<()> {
    tell(
        "Exeplain is ready",
        "Rest the pointer on a program or script in File Explorer to see whether it looks safe. \
         For the full answer, right-click it, pick “Show more options”, then “What does this do?”",
    )
}

fn question(title: &str, detail: &str, yes: &'static str, no: &'static str) -> Result<i32> {
    ask(
        None,
        title,
        detail,
        vec![
            Choice {
                id: YES,
                text: yes,
                main: true,
            },
            Choice {
                id: NO,
                text: no,
                main: false,
            },
        ],
    )
}

fn tell(title: &str, detail: &str) -> Result<()> {
    ask(
        None,
        title,
        detail,
        vec![Choice {
            id: YES,
            text: "OK",
            main: true,
        }],
    )
    .map(|_| ())
}
