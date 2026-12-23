use std::io::{Cursor, Read};
use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::decode::bounded;
use crate::program::Program;
use crate::text;

const SCRIPTS: &[&str] = &[
    "ps1", "psm1", "psd1", "bat", "cmd", "js", "mjs", "cjs", "vbs", "wsf", "wsc", "hta", "py",
    "pyw", "sh", "reg", "url", "inf", "ahk", "au3", "lua", "sct", "scf", "rb", "pl", "php",
];
const UNREADABLE: &[&str] = &[
    "class", "pyc", "asar", "dex", "jse", "vbe", "swf", "chm", "so", "dylib",
];
const MAX_CARVED: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Program,
    BrokenProgram,
    Script,
    Shortcut,
    Archive,
    Installer,
    Packed,
    Unreadable,
    Text,
    Data,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Program => "program",
            Self::BrokenProgram => "damaged program",
            Self::Script => "script",
            Self::Shortcut => "shortcut",
            Self::Archive => "archive",
            Self::Installer => "windows installer",
            Self::Packed => "unsupported archive",
            Self::Unreadable => "compiled code that can't be read",
            Self::Text => "text",
            Self::Data => "data",
        }
    }
}

pub fn extension(name: &str) -> String {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match file.rsplit_once('.') {
        Some((_, extension)) => extension.trim().to_lowercase(),
        None => String::new(),
    }
}

pub fn identify(name: &str, bytes: &[u8]) -> Kind {
    let extension = extension(name);
    if bytes.starts_with(b"MZ") {
        return match Program::parse(bytes) {
            Some(_) => Kind::Program,
            None => Kind::BrokenProgram,
        };
    }
    if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"MSCF") {
        return Kind::Archive;
    }
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        return Kind::Installer;
    }
    let packed: [&[u8]; 5] = [
        b"7z\xBC\xAF\x27\x1C",
        b"Rar!\x1A\x07",
        b"\xFD7zXZ\0",
        b"\x1F\x8B",
        b"ITSF",
    ];
    if packed.iter().any(|magic| bytes.starts_with(magic)) {
        return Kind::Packed;
    }
    if bytes.starts_with(&[0x4C, 0, 0, 0, 1, 0x14, 2, 0]) {
        return Kind::Shortcut;
    }
    if bytes.starts_with(b"\x7FELF")
        || bytes.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE])
        || UNREADABLE.contains(&extension.as_str())
    {
        return Kind::Unreadable;
    }
    match text::decode(bytes) {
        Some(_) if SCRIPTS.contains(&extension.as_str()) => Kind::Script,
        Some(text) if text.starts_with("#!") => Kind::Script,
        Some(_) => Kind::Text,
        None if SCRIPTS.contains(&extension.as_str()) => Kind::Unreadable,
        None => Kind::Data,
    }
}

pub struct Child {
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(Default)]
pub struct Opened {
    pub children: Vec<Child>,
    pub gaps: Vec<String>,
}

pub fn open(kind: Kind, bytes: &[u8], limit: usize, room: usize, count: usize) -> Opened {
    let budget = Budget { limit, room, count };
    let work = || match kind {
        Kind::Archive if bytes.starts_with(b"MSCF") => cabinet(bytes, budget),
        Kind::Archive => archive(bytes, budget),
        Kind::Installer => compound(bytes, budget),
        Kind::Program => embedded(bytes, budget),
        _ => Opened::default(),
    };
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Opened {
        children: Vec::new(),
        gaps: vec!["It is damaged and couldn’t be opened.".to_owned()],
    })
}

#[derive(Clone, Copy)]
struct Budget {
    limit: usize,
    room: usize,
    count: usize,
}

impl Budget {
    fn read(&mut self, reader: impl Read) -> std::io::Result<Vec<u8>> {
        let bytes = bounded(reader, self.limit.min(self.room))?;
        self.room -= bytes.len();
        self.count -= 1;
        Ok(bytes)
    }
}

fn archive(bytes: &[u8], mut budget: Budget) -> Opened {
    let mut out = Opened::default();
    let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(bytes)) else {
        out.gaps
            .push("The archive is damaged and couldn’t be opened.".to_owned());
        return out;
    };
    for index in 0..archive.len() {
        if budget.count == 0 {
            out.gaps
                .push("It holds too many files to read them all.".to_owned());
            break;
        }
        let name = match archive.name_for_index(index) {
            Some(Ok(name)) => name.into_owned(),
            _ => format!("item {index}"),
        };
        if name.ends_with('/') || name.ends_with('\\') {
            continue;
        }
        let read = archive
            .by_index(index)
            .map_err(std::io::Error::other)
            .and_then(|file| budget.read(file));
        match read {
            Ok(bytes) => out.children.push(Child { name, bytes }),
            Err(_) => out.gaps.push(format!(
                "“{}” inside it is locked with a password, too large or damaged.",
                text::plain(&name, 80)
            )),
        }
    }
    out
}

fn cabinet(bytes: &[u8], mut budget: Budget) -> Opened {
    let mut out = Opened::default();
    let Ok(mut cabinet) = cab::Cabinet::new(Cursor::new(bytes)) else {
        out.gaps
            .push("The archive is damaged and couldn’t be opened.".to_owned());
        return out;
    };
    let names: Vec<String> = cabinet
        .folder_entries()
        .flat_map(|folder| folder.file_entries())
        .map(|file| file.name().to_owned())
        .collect();
    for name in names {
        if budget.count == 0 {
            out.gaps
                .push("It holds too many files to read them all.".to_owned());
            break;
        }
        let read = cabinet.read_file(&name).and_then(|file| budget.read(file));
        match read {
            Ok(bytes) => out.children.push(Child { name, bytes }),
            Err(_) => out.gaps.push(format!(
                "“{}” inside it is too large or damaged.",
                text::plain(&name, 80)
            )),
        }
    }
    out
}

fn compound(bytes: &[u8], mut budget: Budget) -> Opened {
    let mut out = Opened::default();
    out.gaps
        .push("Its install steps could only be read as text.".to_owned());
    let Ok(mut file) = cfb::CompoundFile::open(Cursor::new(bytes)) else {
        return out;
    };
    let paths: Vec<_> = file
        .walk()
        .filter(|entry| entry.is_stream())
        .map(|entry| (entry.path().to_owned(), stream_name(entry.name())))
        .collect();
    for (path, name) in paths {
        if budget.count == 0 {
            out.gaps
                .push("It holds too many files to read them all.".to_owned());
            break;
        }
        if let Ok(bytes) = file.open_stream(&path).and_then(|s| budget.read(s)) {
            out.children.push(Child { name, bytes });
        }
    }
    out
}

fn stream_name(raw: &str) -> String {
    let digit = |value: u32| match value {
        0..=9 => (b'0' + value as u8) as char,
        10..=35 => (b'A' + (value - 10) as u8) as char,
        36..=61 => (b'a' + (value - 36) as u8) as char,
        62 => '.',
        _ => '_',
    };
    let mut out = String::new();
    for c in raw.chars() {
        match c as u32 {
            code @ 0x3800..=0x47ff => {
                out.push(digit((code - 0x3800) & 0x3f));
                out.push(digit((code - 0x3800) >> 6));
            }
            code @ 0x4800..=0x483f => out.push(digit(code - 0x4800)),
            0x4840 => out.push('!'),
            _ if c.is_control() => {}
            _ => out.push(c),
        }
    }
    out
}

fn embedded(bytes: &[u8], mut budget: Budget) -> Opened {
    let mut out = Opened::default();
    let mut at = 1;
    while out.children.len() < MAX_CARVED && budget.count > 0 {
        let Some(found) = find(&bytes[at..], b"MZ").map(|i| i + at) else {
            break;
        };
        at = found + 2;
        let Some(size) = program_size(&bytes[found..]) else {
            continue;
        };
        let body = &bytes[found..found + size];
        if let Ok(copy) = budget.read(body) {
            let name = format!("program hidden at {found:#x}.exe");
            out.children.push(Child { name, bytes: copy });
        }
        at = found + size;
    }
    let tail = &bytes[bytes.len().saturating_sub(66_000)..];
    if find(tail, b"PK\x05\x06").is_some() && budget.count > 0 {
        let inner = archive(bytes, budget);
        out.children.extend(inner.children);
        out.gaps.extend(inner.gaps);
    }
    out
}

fn program_size(bytes: &[u8]) -> Option<usize> {
    let header = u32::from_le_bytes(bytes.get(0x3c..0x40)?.try_into().ok()?) as usize;
    if !(0x40..0x1000).contains(&header) || bytes.get(header..header + 4)? != b"PE\0\0" {
        return None;
    }
    let program = Program::parse(bytes)?;
    let end = program.sections.iter().map(|s| s.start + s.size).max()?;
    (end > header).then_some(end.min(bytes.len()))
}

pub fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}
