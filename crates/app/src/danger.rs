use std::{path::Path, thread};

use exeplain_common::{Report, Verdict};
use windows::{
    Win32::{
        System::Com::{
            CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
        },
        UI::Shell::{
            FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOFX_RECYCLEONDELETE,
            FileOperation, IFileOperation, IShellItem, SHCreateItemFromParsingName,
        },
    },
    core::{HSTRING, Result},
};

use crate::{
    dialog::{Choice, ask},
    settings,
};

const DELETE: i32 = 100;
const KEEP: i32 = 101;

pub fn warn(path: &Path, report: &Report) {
    let (path, report) = (path.to_path_buf(), report.clone());
    thread::spawn(move || {
        if settings::was_kept(&report.sha256) {
            return;
        }
        if unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_err() {
            return;
        }
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let choice = ask(
            Some(Verdict::Unsafe),
            &format!("{name} isn’t safe"),
            &format!("{} Nothing has been deleted.", report.summary),
            vec![
                Choice {
                    id: DELETE,
                    text: "Delete it",
                    main: true,
                },
                Choice {
                    id: KEEP,
                    text: "Keep it",
                    main: false,
                },
            ],
        );
        match choice {
            Ok(DELETE) => {
                if delete(&path).is_err() || path.exists() {
                    let _ = ask(
                        Some(Verdict::Unsafe),
                        &format!("{name} couldn’t be deleted"),
                        "It is still on your PC. Don’t open it. Another app may be using it.",
                        vec![Choice {
                            id: KEEP,
                            text: "OK",
                            main: false,
                        }],
                    );
                }
            }
            Ok(_) => {
                let _ = settings::remember_kept(&report.sha256);
            }
            Err(_) => {}
        }
        unsafe { CoUninitialize() };
    });
}

fn delete(path: &Path) -> Result<()> {
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        let operation: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        operation.SetOperationFlags(
            FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI,
        )?;
        operation.DeleteItem(&item, None)?;
        operation.PerformOperations()
    }
}
