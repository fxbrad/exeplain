use std::path::Path;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Program,
    Installer,
    Batch,
    Script,
}

const KINDS: &[(&str, Kind)] = &[
    ("exe", Kind::Program),
    ("dll", Kind::Program),
    ("scr", Kind::Program),
    ("cpl", Kind::Program),
    ("ocx", Kind::Program),
    ("sys", Kind::Program),
    ("msi", Kind::Installer),
    ("bat", Kind::Batch),
    ("cmd", Kind::Batch),
    ("ps1", Kind::Script),
    ("psm1", Kind::Script),
    ("vbs", Kind::Script),
    ("vbe", Kind::Script),
    ("js", Kind::Script),
    ("jse", Kind::Script),
    ("wsf", Kind::Script),
    ("hta", Kind::Script),
];

pub fn kind_of(path: &Path) -> Option<Kind> {
    let extension = path.extension()?.to_str()?;
    KINDS
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(extension))
        .map(|(_, kind)| *kind)
}

pub fn extensions() -> impl Iterator<Item = &'static str> {
    KINDS.iter().map(|(extension, _)| *extension)
}
