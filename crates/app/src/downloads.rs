use std::{
    fs::File,
    os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use exeplain_common::Verdict;
use windows::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{
        FILE_ACTION_ADDED, FILE_ACTION_RENAMED_NEW_NAME, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_NOTIFY_CHANGE_FILE_NAME, ReadDirectoryChangesW,
    },
    System::Com::CoTaskMemFree,
    UI::Shell::{FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
};

use crate::{checks, danger};

const TRIES: u32 = 60;

pub fn watch() {
    thread::spawn(|| {
        let Some(folder) = folder() else { return };
        let Ok(handle) = File::options()
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(&folder)
        else {
            return;
        };
        let mut buffer = vec![0u32; 16 * 1024];
        loop {
            let mut length = 0;
            let waited = unsafe {
                ReadDirectoryChangesW(
                    HANDLE(handle.as_raw_handle()),
                    buffer.as_mut_ptr().cast(),
                    size_of_val(buffer.as_slice()) as u32,
                    false,
                    FILE_NOTIFY_CHANGE_FILE_NAME,
                    Some(&mut length),
                    None,
                    None,
                )
            };
            if waited.is_err() {
                return;
            }
            let bytes: Vec<u8> = buffer
                .iter()
                .flat_map(|word| word.to_ne_bytes())
                .take(length as usize)
                .collect();
            for name in arrivals(&bytes) {
                let path = folder.join(name);
                if exeplain_engine::kind_of(&path).is_some() {
                    thread::spawn(move || inspect(&path));
                }
            }
        }
    });
}

fn folder() -> Option<PathBuf> {
    unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok()?;
        let path = std::ffi::OsString::from_wide(raw.as_wide());
        CoTaskMemFree(Some(raw.0.cast()));
        Some(path.into())
    }
}

fn arrivals(bytes: &[u8]) -> Vec<String> {
    let number = |at: usize| -> Option<usize> {
        let field = bytes.get(at..at + 4)?;
        Some(u32::from_le_bytes(field.try_into().ok()?) as usize)
    };
    let mut names = vec![];
    let mut at = 0;
    while let (Some(next), Some(action), Some(length)) =
        (number(at), number(at + 4), number(at + 8))
    {
        let new = [FILE_ACTION_ADDED.0, FILE_ACTION_RENAMED_NEW_NAME.0].contains(&(action as u32));
        if let Some(name) = bytes.get(at + 12..at + 12 + length).filter(|_| new) {
            let units: Vec<u16> = name
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect();
            names.push(String::from_utf16_lossy(&units));
        }
        if next == 0 {
            break;
        }
        at += next;
    }
    names
}

fn inspect(path: &Path) {
    for _ in 0..TRIES {
        thread::sleep(Duration::from_secs(1));
        if !checks::wanted(path) {
            return;
        }
        if let Ok(report) = exeplain_engine::check(path) {
            if let Some(report) = report.filter(|report| report.verdict == Verdict::Unsafe) {
                danger::warn(path, &report);
            }
            return;
        }
    }
}
