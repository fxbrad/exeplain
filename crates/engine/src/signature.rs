use std::{fs::File, path::Path};

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Signature {
    Valid(String),
    Tampered,
    Untrusted,
    Missing,
}

#[cfg(not(windows))]
pub fn verify(_path: &Path, _file: &File) -> Signature {
    Signature::Missing
}

#[cfg(windows)]
pub fn verify(path: &Path, file: &File) -> Signature {
    use std::{
        ffi::c_void,
        mem::size_of,
        os::windows::{ffi::OsStrExt, io::AsRawHandle},
    };

    use windows::{
        Win32::{
            Foundation::{
                HANDLE, HWND, TRUST_E_BAD_DIGEST, TRUST_E_NOSIGNATURE, TRUST_E_PROVIDER_UNKNOWN,
                TRUST_E_SUBJECT_FORM_UNKNOWN,
            },
            Security::WinTrust::{
                WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0,
                WINTRUST_FILE_INFO, WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE, WTD_REVOKE_NONE,
                WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE, WinVerifyTrust,
            },
        },
        core::{HRESULT, PCWSTR},
    };

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(wide.as_ptr()),
        hFile: HANDLE(file.as_raw_handle()),
        ..Default::default()
    };
    let mut request = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let window = HWND(-1isize as *mut c_void);
    let data = &raw mut request;
    let status = HRESULT(unsafe { WinVerifyTrust(window, &mut action, data.cast()) });
    let result = if status.is_ok() {
        match unsafe { signer((*data).hWVTStateData) } {
            Some(name) => Signature::Valid(name),
            None => Signature::Untrusted,
        }
    } else if status == TRUST_E_BAD_DIGEST {
        Signature::Tampered
    } else if [
        TRUST_E_NOSIGNATURE,
        TRUST_E_SUBJECT_FORM_UNKNOWN,
        TRUST_E_PROVIDER_UNKNOWN,
    ]
    .contains(&status)
    {
        Signature::Missing
    } else {
        Signature::Untrusted
    };
    unsafe {
        (*data).dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(window, &mut action, data.cast());
    }
    result
}

#[cfg(windows)]
unsafe fn signer(state: windows::Win32::Foundation::HANDLE) -> Option<String> {
    use windows::Win32::Security::{
        Cryptography::{CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW},
        WinTrust::{
            WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain,
            WTHelperProvDataFromStateData,
        },
    };

    unsafe {
        let provider = WTHelperProvDataFromStateData(state);
        if provider.is_null() {
            return None;
        }
        let signer = WTHelperGetProvSignerFromChain(provider, 0, false, 0);
        if signer.is_null() {
            return None;
        }
        let certificate = WTHelperGetProvCertFromChain(signer, 0);
        if certificate.is_null() {
            return None;
        }
        let mut name = [0u16; 256];
        let length = CertGetNameStringW(
            (*certificate).pCert,
            CERT_NAME_SIMPLE_DISPLAY_TYPE,
            0,
            None,
            Some(&mut name),
        ) as usize;
        let name = String::from_utf16_lossy(&name[..length.saturating_sub(1)]);
        (!name.trim().is_empty()).then(|| name.trim().to_string())
    }
}
