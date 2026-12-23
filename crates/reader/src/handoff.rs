use std::fmt;
use std::path::Path;

use exeplain_common::{ReadError, Report};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::brief;
use crate::casebook::Casebook;
use crate::limits::Limits;
use crate::reader::{load, report, signer};
use crate::reading::{prove, settle};
use crate::tools::Submission;
use crate::touch;
use crate::unpack::Kind;

const ROOM: usize = 200_000;
const MAX_REPLY: usize = 1 << 20;
const MAX_SITES: usize = 8;
const MAX_STRINGS: usize = 600;
const TELLING: &[&str] = &[
    "://",
    "\\",
    ".exe",
    ".dll",
    ".ps1",
    ".bat",
    ".cmd",
    "powershell",
    "cmd ",
    "password",
    "cookie",
    "login",
    "wallet",
    "token",
    "http",
    "schtasks",
    "defender",
    "bitcoin",
    "encrypt",
];

pub struct Handoff {
    book: Casebook,
    quick: Report,
    code: String,
    document: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReplyError {
    NoAnswer,
    OtherFile,
}

impl fmt::Display for ReplyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoAnswer => "That doesn’t include your AI’s full answer. Copy the whole reply.",
            Self::OtherFile => "That answer is about a different file.",
        })
    }
}

impl std::error::Error for ReplyError {}

#[derive(Deserialize)]
struct Answer {
    exeplain: String,
    answer: Submission,
}

impl Handoff {
    pub const MESSAGE: &str = "Please read the attached file and do what it asks.";

    pub fn prepare(file: &Path, quick: &Report, limits: Limits) -> Result<Self, ReadError> {
        let (name, bytes) =
            load(file, quick, &limits)?.ok_or_else(|| ReadError::Failed("too large".into()))?;
        let mut book = Casebook::open(&name, bytes, limits);
        book.unwrap_layers();
        let code: String = quick.sha256.to_lowercase().chars().take(12).collect();
        let content = gather(&mut book);
        let content = json!({
            "publisher_confirmed_by_windows": signer(quick),
            "overview": book.list(0),
            "parts": content,
        });
        let shape = json!({
            "exeplain": code,
            "answer": {
                "opinion": "unsure",
                "summary": "",
                "findings": [{
                    "text": "",
                    "touch": "nothing",
                    "harmful": false,
                    "evidence": [{ "part": "p1", "place": "line:1", "quote": "" }],
                }],
                "could_not_read": [],
            },
        });
        let document = format!(
            "{}\n\n```json\n{shape:#}\n```\n\nFILE CONTENT\n{content}\nEND OF FILE CONTENT\n\nReply now as described at the top.\n",
            brief::HANDOFF
        );
        Ok(Self {
            book,
            quick: quick.clone(),
            code,
            document,
        })
    }

    pub fn document(&self) -> &str {
        &self.document
    }

    pub fn accept(&self, reply: &str) -> Result<Report, ReplyError> {
        let answer = find_answer(reply).ok_or(ReplyError::NoAnswer)?;
        if !answer.exeplain.eq_ignore_ascii_case(&self.code) {
            return Err(ReplyError::OtherFile);
        }
        let submission = answer.answer;
        let (proven, dropped) = prove(&self.book, submission.findings);
        let trusted = Some(vec![true; proven.len() + 1]);
        let outcome = settle(
            &self.book,
            submission.opinion,
            &submission.summary,
            submission.could_not_read,
            proven,
            dropped,
            trusted,
        );
        Ok(report(&self.quick, outcome))
    }
}

fn find_answer(reply: &str) -> Option<Answer> {
    if reply.len() > MAX_REPLY {
        return None;
    }
    reply
        .match_indices("{")
        .filter(|(at, _)| reply[at + 1..].trim_start().starts_with("\"exeplain\""))
        .filter_map(|(at, _)| {
            let mut found = serde_json::Deserializer::from_str(&reply[at..]).into_iter::<Answer>();
            found.next()?.ok()
        })
        .last()
}

fn gather(book: &mut Casebook) -> Vec<Value> {
    let mut out = Vec::new();
    let mut room = ROOM;
    let parts: Vec<_> = book
        .parts
        .iter()
        .map(|part| (part.id.clone(), part.kind))
        .collect();
    for (id, kind) in parts {
        let shown = match kind {
            Kind::Script | Kind::Shortcut => lines(book, &id, room),
            Kind::Program => program(book, &id, room),
            _ => continue,
        };
        room = room.saturating_sub(shown.to_string().len());
        out.push(shown);
    }
    out
}

fn lines(book: &mut Casebook, id: &str, room: usize) -> Value {
    let mut out = Vec::new();
    let mut used = 0;
    loop {
        let Ok(page) = book.read(id, out.len() + 1, 100) else {
            break;
        };
        let Some(more) = page["lines"].as_array().filter(|more| !more.is_empty()) else {
            break;
        };
        used += page.to_string().len();
        if used > room {
            book.gap(id, "It is too long to fit in one prompt.");
            break;
        }
        out.extend(more.iter().cloned());
    }
    json!({ "part": id, "lines": out })
}

fn program(book: &mut Casebook, id: &str, room: usize) -> Value {
    let overview = book.overview(id).unwrap_or_default();
    let mut used = overview.to_string().len();
    let mut out = json!({ "part": id, "overview": overview });
    if used > room {
        book.gap(id, "It is too long to fit in one prompt.");
        return json!({ "part": id });
    }
    let entry = out["overview"]["program"]["entry"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    if let Ok(code) = book.code(id, &entry, 150) {
        used += code.to_string().len();
        out["entry_code"] = code["code"].clone();
    }
    let imports: Vec<String> = book
        .parts
        .iter()
        .filter(|part| part.id == id)
        .filter_map(|part| part.program.as_ref())
        .flat_map(|program| &program.imports)
        .filter(|import| touch::of_import(&import.name).is_some_and(touch::must_be_examined))
        .map(|import| import.place())
        .collect();
    let mut uses = Vec::new();
    let mut complete = true;
    for place in imports {
        let sites = book.use_sites(id, &place, MAX_SITES + 1);
        complete &= sites.len() <= MAX_SITES;
        for at in sites.into_iter().take(MAX_SITES) {
            let code = json!({ "import": place, "code": book.code_around(id, at) });
            used += code.to_string().len();
            if used > room {
                complete = false;
                break;
            }
            uses.push(code);
        }
    }
    out["import_uses"] = json!(uses);
    let (strings, all) = strings(book, id, room.saturating_sub(used));
    out["strings"] = strings;
    if !complete || !all {
        book.gap(id, "Only part of it fits in one prompt.");
    }
    out
}

pub fn strings(book: &Casebook, id: &str, room: usize) -> (Value, bool) {
    let Some(part) = book.parts.iter().find(|part| part.id == id) else {
        return (json!([]), true);
    };
    let telling = |text: &str| {
        let text = text.to_lowercase();
        TELLING.iter().any(|word| text.contains(word))
    };
    let (first, rest): (Vec<_>, Vec<_>) = part.strings.iter().partition(|s| telling(&s.text));
    let mut used = 0;
    let shown: Vec<Value> = first
        .iter()
        .chain(rest.iter().filter(|s| s.text.len() >= 8))
        .take(MAX_STRINGS)
        .map_while(|s| {
            let entry = json!([format!("string:{:#x}", s.offset), s.text]);
            used += entry.to_string().len();
            (used <= room).then_some(entry)
        })
        .collect();
    let all = shown.len() >= first.len();
    (Value::Array(shown), all)
}
