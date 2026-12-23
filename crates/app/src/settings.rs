use std::{
    env, fs,
    io::{self, Write},
    path::PathBuf,
};

use windows::{
    Win32::{
        Foundation::ERROR_SUCCESS,
        System::Registry::{
            HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegDeleteKeyValueW,
            RegGetValueW, RegSetKeyValueW,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const NAME: PCWSTR = w!("Exeplain");

pub fn number(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    (status == ERROR_SUCCESS).then_some(value)
}

pub fn starts_with_windows() -> bool {
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        ) == ERROR_SUCCESS
    }
}

pub fn set_starts_with_windows(on: bool) {
    if !on {
        unsafe {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME);
        }
        return;
    }
    let Ok(program) = env::current_exe() else {
        return;
    };
    let command = HSTRING::from(format!("\"{}\"", program.display()));
    let size = (command.len() + 1) * size_of::<u16>();
    unsafe {
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            REG_SZ.0,
            Some(command.as_ptr().cast()),
            size as u32,
        );
    }
}

fn kept_list() -> Option<PathBuf> {
    Some(
        PathBuf::from(env::var_os("LOCALAPPDATA")?)
            .join("Exeplain")
            .join("kept.txt"),
    )
}

pub fn was_kept(sha256: &str) -> bool {
    kept_list()
        .and_then(|list| fs::read_to_string(list).ok())
        .is_some_and(|list| list.lines().any(|line| line == sha256))
}

pub fn remember_kept(sha256: &str) -> io::Result<()> {
    let list = kept_list().ok_or(io::ErrorKind::NotFound)?;
    if let Some(folder) = list.parent() {
        fs::create_dir_all(folder)?;
    }
    writeln!(
        fs::File::options().create(true).append(true).open(list)?,
        "{sha256}"
    )
}
