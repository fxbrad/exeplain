use std::path::Path;

use exeplain_common::{ReadError, Reader, Report};
use serde::Deserialize;
use serde_json::json;

use crate::brief;
use crate::casebook::Casebook;
use crate::handoff::strings;
use crate::limits::Limits;
use crate::notes::{self, Note, Weight};
use crate::reader::{load, report, signer, too_large};
use crate::reading::{Checked, Outcome};
use crate::text;
use crate::tools::Opinion;
use crate::touch::{self, Touch};
use crate::unpack::Kind;

const PAGE: usize = 5_000;
const MAX_PAGES: usize = 8;
const TEXT_ROOM: usize = 3_000;
const PAGE_ANSWER: &str = r#"{"type":"object","properties":{"findings":{"type":"array","minItems":1,"maxItems":6,"items":{"type":"object","properties":{"line":{"type":"integer","minimum":1,"maximum":999999},"quote":{"type":"string","maxLength":160},"does":{"type":"string","maxLength":200}},"required":["line","quote","does"],"additionalProperties":false}},"summary":{"type":"string","maxLength":280},"verdict":{"enum":["safe","unsafe","unsure"]}},"required":["findings","summary","verdict"],"additionalProperties":false}"#;
const SUMMARY: &str = r#"{"type":"object","properties":{"summary":{"type":"string","maxLength":280}},"required":["summary"],"additionalProperties":false}"#;

pub struct Ask {
    pub instructions: String,
    pub content: String,
    pub notes: String,
    pub schema: &'static str,
}

pub trait Writer: Send + Sync {
    fn can_judge(&self) -> bool;
    fn write(&self, ask: &Ask) -> Result<String, String>;
}

pub struct LocalReader {
    writer: Box<dyn Writer>,
    limits: Limits,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum View {
    Safe,
    Unsafe,
    Unsure,
}

#[derive(Deserialize)]
struct Point {
    line: usize,
    quote: String,
    does: String,
}

#[derive(Deserialize)]
struct PageAnswer {
    findings: Vec<Point>,
    summary: String,
    verdict: View,
}

#[derive(Deserialize)]
struct Summary {
    summary: String,
}

struct Page {
    part: String,
    name: String,
    lines: Vec<(usize, String)>,
}

type Noted = Vec<(usize, Vec<Note>)>;

#[derive(Default)]
struct Notebook {
    findings: Vec<Checked>,
    summaries: Vec<String>,
    warnings: Vec<String>,
    accused: Option<String>,
    all_safe: bool,
    noted: bool,
}

impl Page {
    fn noted(&self) -> Noted {
        self.lines
            .iter()
            .map(|(number, line)| (*number, notes::on(line)))
            .filter(|(_, notes)| !notes.is_empty())
            .collect()
    }

    fn hints(&self, noted: &Noted) -> String {
        if noted.is_empty() {
            return "No worrying commands were recognised.\n".to_owned();
        }
        noted
            .iter()
            .flat_map(|(number, notes)| {
                notes
                    .iter()
                    .map(move |note| format!("Line {number}: this line {}.\n", note.text))
            })
            .collect()
    }
}

fn record(book: &Casebook, page: &Page, noted: &Noted, into: &mut Notebook) {
    into.noted |= !noted.is_empty();
    for (number, notes) in noted {
        let line = page.lines.iter().find(|(at, _)| at == number);
        let excerpt = line.map_or("", |(_, line)| line.as_str());
        for note in notes {
            into.findings.push(Checked {
                text: sentence(note.text),
                touch: note.touch,
                harmful: note.weight > Weight::Ordinary,
                evidence: vec![(
                    book.place_label(&page.part, &format!("line:{number}")),
                    text::plain(excerpt, 240),
                )],
            });
        }
    }
}

fn signs(noted: &Noted) -> Vec<Note> {
    let mut signs: Vec<Note> = Vec::new();
    for note in noted.iter().flat_map(|(_, notes)| notes) {
        if note.weight > Weight::Ordinary && !signs.contains(note) {
            signs.push(*note);
        }
    }
    signs
}

fn backed(signs: &[Note]) -> bool {
    signs.len() > 1 || signs.iter().any(|note| note.weight == Weight::Harmful)
}

fn describe(subject: &str, actions: impl Iterator<Item = &'static str>) -> String {
    let actions: Vec<_> = actions.take(3).collect();
    match actions.as_slice() {
        [] => String::new(),
        [only] => format!("{subject} {only}."),
        [first, last] => format!("{subject} {first} and {last}."),
        [first, second, last, ..] => format!("{subject} {first}, {second} and {last}."),
    }
}

impl LocalReader {
    pub fn with_writer(writer: Box<dyn Writer>, limits: Limits) -> Self {
        Self { writer, limits }
    }

    fn ask<T: for<'a> Deserialize<'a>>(&self, ask: &Ask) -> Result<T, ReadError> {
        let reply = self.writer.write(ask).map_err(ReadError::Failed)?;
        serde_json::from_str(&reply).map_err(|error| ReadError::Failed(error.to_string()))
    }

    fn plain_page(
        &self,
        book: &Casebook,
        page: &Page,
        into: &mut Notebook,
    ) -> Result<(), ReadError> {
        let noted = page.noted();
        record(book, page, &noted, into);
        into.all_safe = false;
        let signs = signs(&noted);
        if !signs.is_empty() {
            let summary = describe("This file", signs.iter().map(|note| note.text));
            if backed(&signs) && into.accused.is_none() {
                into.accused = Some(summary.clone());
            }
            into.warnings.push(summary);
            return Ok(());
        }
        let content: String = page
            .lines
            .iter()
            .filter(|(_, line)| !notes::is_talk(line))
            .map(|(number, line)| format!("{number}| {line}\n"))
            .collect();
        if content.is_empty() {
            return Ok(());
        }
        let answer: Summary = self.ask(&Ask {
            instructions: brief::LOCAL_PLAIN.to_owned(),
            content,
            notes: page.hints(&noted),
            schema: SUMMARY,
        })?;
        into.summaries.push(text::plain(&answer.summary, 280));
        Ok(())
    }

    fn page(&self, book: &Casebook, page: &Page, into: &mut Notebook) -> Result<(), ReadError> {
        let noted = page.noted();
        let hints = page.hints(&noted);
        let content = page
            .lines
            .iter()
            .map(|(number, line)| format!("{number}| {line}\n"))
            .collect::<String>();
        let answer: PageAnswer = self.ask(&Ask {
            instructions: brief::LOCAL.to_owned(),
            content: format!("File name: {}\n{content}", text::plain(&page.name, 120)),
            notes: hints,
            schema: PAGE_ANSWER,
        })?;
        record(book, page, &noted, into);
        let place = |number: usize| format!("line:{number}");
        for point in answer.findings {
            let known = noted.iter().any(|(number, _)| *number == point.line);
            if known || !book.proves(&page.part, &place(point.line), &point.quote) {
                continue;
            }
            into.findings.push(Checked {
                text: text::plain(&point.does, 240),
                touch: Touch::Nothing,
                harmful: false,
                evidence: vec![(
                    book.place_label(&page.part, &place(point.line)),
                    text::plain(&point.quote, 240),
                )],
            });
        }
        let signs = signs(&noted);
        let backed = backed(&signs);
        let summary = text::plain(&answer.summary, 280);
        if backed && answer.verdict == View::Unsafe && into.accused.is_none() {
            into.accused = Some(summary.clone());
        }
        into.all_safe &= answer.verdict == View::Safe;
        into.summaries.push(summary);
        Ok(())
    }

    fn program(
        &self,
        book: &mut Casebook,
        id: &str,
        name: &str,
        signer: Option<&str>,
        into: &mut Notebook,
    ) -> Result<(), ReadError> {
        let Some(program) = book
            .parts
            .iter()
            .find(|part| part.id == id)
            .and_then(|part| part.program.as_ref())
        else {
            return Ok(());
        };
        let mut can: Vec<(Touch, String)> = Vec::new();
        for import in &program.imports {
            if let Some(touch) = touch::of_import(&import.name)
                && !can.iter().any(|(known, _)| *known == touch)
            {
                can.push((touch, import.place()));
            }
        }
        for (touch, place) in &can {
            into.findings.push(Checked {
                text: ability(*touch).to_owned(),
                touch: *touch,
                harmful: false,
                evidence: vec![(
                    book.place_label(id, place),
                    text::plain(place.trim_start_matches("import:"), 240),
                )],
            });
        }
        if !self.writer.can_judge() {
            into.summaries.push(match can.is_empty() {
                true => "This is a program. What it is for isn’t clear.".to_owned(),
                false => describe(
                    "This program is able to",
                    can.iter().map(|(touch, _)| ability(*touch)).map(|text| {
                        text.trim_start_matches("It is able to ")
                            .trim_end_matches('.')
                    }),
                ),
            });
            return Ok(());
        }
        let abilities: String = can
            .iter()
            .map(|(touch, _)| format!("{}\n", ability(*touch)))
            .collect();
        let (found, _) = strings(book, id, TEXT_ROOM);
        let answer: Summary = self.ask(&Ask {
            instructions: brief::LOCAL_PROGRAM.to_owned(),
            content: json!({ "file_name": text::plain(name, 120), "text_inside": found })
                .to_string(),
            notes: format!(
                "Publisher confirmed by Windows: {}\n{abilities}",
                signer.map_or("none".to_owned(), |name| text::plain(name, 120)),
            ),
            schema: SUMMARY,
        })?;
        into.summaries.push(text::plain(&answer.summary, 280));
        Ok(())
    }

    fn study(&self, book: &mut Casebook, signer: Option<&str>) -> Result<Outcome, ReadError> {
        let mut notebook = Notebook {
            all_safe: true,
            ..Notebook::default()
        };
        let parts: Vec<_> = book
            .parts
            .iter()
            .map(|part| (part.id.clone(), part.name.clone(), part.kind))
            .collect();
        let mut left = MAX_PAGES;
        let mut programs = false;
        for (id, name, kind) in parts {
            match kind {
                Kind::Script | Kind::Shortcut => {
                    for page in pages(book, &id, &name) {
                        if left == 0 {
                            book.gap(&id, "It is too long for the AI on this PC to read in full.");
                            break;
                        }
                        left -= 1;
                        if self.writer.can_judge() {
                            self.page(book, &page, &mut notebook)?;
                        } else {
                            self.plain_page(book, &page, &mut notebook)?;
                        }
                    }
                }
                Kind::Program => {
                    programs = true;
                    if left == 0 {
                        book.gap(&id, "It is too long for the AI on this PC to read in full.");
                        continue;
                    }
                    left -= 1;
                    self.program(book, &id, &name, signer, &mut notebook)?;
                }
                _ => {}
            }
        }
        let warning = notebook.accused.as_ref().or(notebook.warnings.first());
        let summary = match (warning, notebook.summaries.as_slice()) {
            (Some(summary), _) => summary.clone(),
            (None, []) => {
                "Exeplain couldn’t read enough of this file to be sure what it does.".to_owned()
            }
            (None, [only]) => only.clone(),
            (None, many) => {
                let all: Summary = self.ask(&Ask {
                    instructions: brief::LOCAL_JOIN.to_owned(),
                    content: many.join("\n"),
                    notes: String::new(),
                    schema: SUMMARY,
                })?;
                text::plain(&all.summary, 280)
            }
        };
        let mut unread = book.gap_sentences();
        if !programs && !self.writer.can_judge() {
            unread.push("The small AI can describe files but can’t clear them as safe.".to_owned());
        }
        if programs {
            unread.push(
                "The AI on this PC can describe programs but can’t clear them as safe.".to_owned(),
            );
        }
        if book.aimed_at_reader {
            unread.push("It contains text written to mislead AI checkers.".to_owned());
        }
        let opinion = if notebook.accused.is_some() {
            Opinion::Dangerous
        } else if notebook.all_safe
            && !notebook.noted
            && !notebook.summaries.is_empty()
            && unread.is_empty()
            && book.outstanding().is_empty()
        {
            Opinion::Safe
        } else {
            Opinion::Unsure
        };
        notebook
            .findings
            .sort_by_key(|finding| (!finding.harmful, finding.touch == Touch::Nothing));
        Ok(Outcome {
            opinion,
            summary,
            findings: notebook.findings,
            unread,
            refused: false,
        })
    }
}

impl Reader for LocalReader {
    fn read(&self, file: &Path, quick: &Report) -> Result<Report, ReadError> {
        let Some((name, bytes)) = load(file, quick, &self.limits)? else {
            return Ok(too_large(quick));
        };
        let mut book = Casebook::open(&name, bytes, self.limits.clone());
        book.unwrap_layers();
        let outcome = self.study(&mut book, signer(quick))?;
        Ok(report(quick, outcome))
    }
}

fn pages(book: &mut Casebook, id: &str, name: &str) -> Vec<Page> {
    let mut lines = Vec::new();
    while let Ok(more) = book.read(id, lines.len() + 1, 600) {
        let more = more["lines"].as_array().cloned().unwrap_or_default();
        if more.is_empty() {
            break;
        }
        for line in more {
            lines.push(line[1].as_str().unwrap_or("").to_owned());
        }
    }
    let mut out: Vec<Page> = Vec::new();
    let mut used = PAGE;
    for (index, line) in lines.into_iter().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        if line.len() > PAGE {
            book.gap(id, "It has a line too long for the AI on this PC to read.");
        }
        let line = text::clip(&line, PAGE);
        if used + line.len() > PAGE {
            out.push(Page {
                part: id.to_owned(),
                name: name.to_owned(),
                lines: Vec::new(),
            });
            used = 0;
        }
        used += line.len();
        if let Some(page) = out.last_mut() {
            page.lines.push((index + 1, line));
        }
    }
    out
}

fn sentence(note: &str) -> String {
    let mut letters = note.chars();
    match letters.next() {
        Some(first) => format!("{}{}.", first.to_uppercase(), letters.as_str()),
        None => String::new(),
    }
}

fn ability(touch: Touch) -> &'static str {
    match touch {
        Touch::Network => "It is able to go online.",
        Touch::Passwords => "It is able to read saved sign-ins.",
        Touch::Startup => "It is able to start by itself with Windows.",
        Touch::Files => "It is able to read or change files.",
        Touch::Keyboard => "It is able to notice what is typed or copied.",
        Touch::Screen => "It is able to copy what is on the screen.",
        Touch::OtherPrograms => "It is able to start or control other programs.",
        Touch::SecurityTools => "It is able to ask Windows for extra powers.",
        Touch::SystemSettings => "It is able to change Windows settings.",
        Touch::Money | Touch::Nothing => "It is able to use ordinary Windows features.",
    }
}
