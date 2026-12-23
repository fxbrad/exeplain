use std::{fmt, path::Path};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Verdict {
    Safe,
    Unsafe,
    Unsure,
    Unchecked,
}

impl Verdict {
    pub fn headline(self) -> &'static str {
        match self {
            Self::Safe => "We think it’s safe",
            Self::Unsafe => "Not safe. Don’t open it",
            Self::Unsure => "Not sure about this one",
            Self::Unchecked => "Not checked yet",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum FactKind {
    Network,
    Passwords,
    Startup,
    Files,
    Keyboard,
    Screen,
    OtherPrograms,
    SecurityTools,
    SystemSettings,
    Money,
    Publisher,
}

impl FactKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Network => "Goes online",
            Self::Passwords => "Reads passwords",
            Self::Startup => "Starts with Windows",
            Self::Files => "Changes your files",
            Self::Keyboard => "Records what you type",
            Self::Screen => "Watches your screen",
            Self::OtherPrograms => "Controls other programs",
            Self::SecurityTools => "Turns off protection",
            Self::SystemSettings => "Changes Windows settings",
            Self::Money => "Touches money or wallets",
            Self::Publisher => "Made by",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Answer {
    Yes,
    No,
    Unknown,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Fact {
    pub kind: FactKind,
    pub answer: Answer,
    pub detail: Option<String>,
}

impl Fact {
    pub fn new(kind: FactKind, answer: Answer) -> Self {
        Self {
            kind,
            answer,
            detail: None,
        }
    }

    pub fn publisher(name: impl Into<String>) -> Self {
        Self {
            kind: FactKind::Publisher,
            answer: Answer::Yes,
            detail: Some(name.into()),
        }
    }

    pub fn text(&self) -> String {
        match (self.kind, self.answer, &self.detail) {
            (FactKind::Publisher, Answer::Yes, Some(name)) => name.clone(),
            (FactKind::Publisher, _, _) => "Unknown".into(),
            (_, Answer::Yes, Some(detail)) => format!("Yes, {detail}"),
            (_, Answer::Yes, None) => "Yes".into(),
            (_, Answer::No, _) => "No".into(),
            (_, Answer::Unknown, _) => "Couldn’t tell".into(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Evidence {
    pub claim: String,
    pub location: String,
    pub excerpt: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Source {
    Local,
    Reader,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Report {
    pub sha256: String,
    pub verdict: Verdict,
    pub summary: String,
    pub facts: Vec<Fact>,
    pub evidence: Vec<Evidence>,
    #[serde(default)]
    pub unread: Vec<String>,
    pub source: Source,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReadError {
    NotConfigured,
    Offline,
    LimitReached,
    Refused,
    Changed,
    Failed(String),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotConfigured => "Deep reads aren’t set up on this PC.",
            Self::Offline => "Exeplain couldn’t get online.",
            Self::LimitReached => "There are no deep reads left this month.",
            Self::Refused => "This file couldn’t be read.",
            Self::Changed => "The file changed while it was being checked.",
            Self::Failed(_) => "Something went wrong while reading the file.",
        })
    }
}

impl std::error::Error for ReadError {}

pub trait Reader: Send + Sync {
    fn read(&self, file: &Path, quick: &Report) -> Result<Report, ReadError>;
}
