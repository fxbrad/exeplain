use std::path::Path;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Program,
    Installer,
    Batch,
    Script,
}

pub fn kind_of(path: &Path) -> Option<Kind> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "exe" | "dll" | "scr" | "cpl" | "ocx" | "sys" => Kind::Program,
        "msi" => Kind::Installer,
        "bat" | "cmd" => Kind::Batch,
        "ps1" | "psm1" | "vbs" | "vbe" | "js" | "jse" | "wsf" | "hta" => Kind::Script,
        _ => return None,
    })
}
