use std::{path::Path, thread};

use exeplain_common::Report;
use windows::{
    Win32::{
        System::Com::{
            CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
        },
        UI::{
            Controls::{
                TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TD_WARNING_ICON,
                TDF_ALLOW_DIALOG_CANCELLATION, TDF_SIZE_TO_CONTENT, TaskDialogIndirect,
            },
            Shell::{
                FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOFX_RECYCLEONDELETE,
                FileOperation, IFileOperation, IShellItem, SHCreateItemFromParsingName,
            },
        },
    },
    core::{HSTRING, PCWSTR, Result, w},
};

use crate::settings;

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
            &format!("{name} isn’t safe"),
            &format!(
                "{} It has not been opened by Exeplain, and nothing has been deleted.",
                report.summary
            ),
            &[(DELETE, w!("Delete it")), (KEEP, w!("Keep it"))],
        );
        match choice {
            Ok(DELETE) => {
                if delete(&path).is_err() || path.exists() {
                    let _ = ask(
                        &format!("{name} couldn’t be deleted"),
                        "It is still on your PC. Don’t open it. Another app may be using it.",
                        &[(KEEP, w!("OK"))],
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

fn ask(title: &str, detail: &str, choices: &[(i32, PCWSTR)]) -> Result<i32> {
    let (title, detail) = (HSTRING::from(title), HSTRING::from(detail));
    let buttons: Vec<TASKDIALOG_BUTTON> = choices
        .iter()
        .map(|(id, text)| TASKDIALOG_BUTTON {
            nButtonID: *id,
            pszButtonText: *text,
        })
        .collect();
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_SIZE_TO_CONTENT,
        pszWindowTitle: w!("Exeplain"),
        Anonymous1: TASKDIALOGCONFIG_0 {
            pszMainIcon: TD_WARNING_ICON,
        },
        pszMainInstruction: PCWSTR(title.as_ptr()),
        pszContent: PCWSTR(detail.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: choices[0].0,
        ..Default::default()
    };
    let mut choice = 0;
    unsafe { TaskDialogIndirect(&config, Some(&mut choice), None, None)? };
    Ok(choice)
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
