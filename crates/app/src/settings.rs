use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use windows::{
    Win32::{
        Foundation::ERROR_SUCCESS,
        System::Registry::{
            HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
            RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW,
        },
    },
    core::{HSTRING, PCWSTR},
};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "Exeplain";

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
            &HSTRING::from(RUN),
            &HSTRING::from(NAME),
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        ) == ERROR_SUCCESS
    }
}

pub fn set_starts_with_windows(on: bool) {
    if on {
        if let Ok(program) = env::current_exe() {
            start_with_windows(&program);
        }
        return;
    }
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(RUN), &HSTRING::from(NAME));
    }
}

pub fn start_with_windows(program: &Path) {
    write_text(RUN, NAME, &format!("\"{}\" --quiet", program.display()));
}

pub fn write_text(key: &str, name: &str, value: &str) {
    let value = HSTRING::from(value);
    let size = (value.len() + 1) * size_of::<u16>();
    unsafe {
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            REG_SZ.0,
            Some(value.as_ptr().cast()),
            size as u32,
        );
    }
}

pub fn write_number(key: &str, name: &str, value: u32) {
    unsafe {
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            REG_DWORD.0,
            Some((&raw const value).cast()),
            size_of::<u32>() as u32,
        );
    }
}

pub fn delete(key: &str) {
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key));
    }
}

pub fn data_folder() -> Option<PathBuf> {
    Some(PathBuf::from(env::var_os("LOCALAPPDATA")?).join("Exeplain"))
}

fn kept_list() -> Option<PathBuf> {
    Some(data_folder()?.join("kept.txt"))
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
