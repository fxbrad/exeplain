use std::{
    collections::HashMap,
    fs,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender},
    thread,
    time::SystemTime,
};

use exeplain_common::{Report, Verdict};
use exeplain_engine::kind_of;

const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_OFFLINE: u32 = 0x1000;
const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Outcome {
    Checked(Box<Report>),
    InTheCloud,
    Unreadable,
}

impl Outcome {
    pub fn verdict(&self) -> Verdict {
        match self {
            Self::Checked(report) => report.verdict,
            Self::InTheCloud => Verdict::Unchecked,
            Self::Unreadable => Verdict::Unsure,
        }
    }

    pub fn undecided(&self) -> Option<&Report> {
        match self {
            Self::Checked(report) if report.verdict == Verdict::Unchecked => Some(report),
            _ => None,
        }
    }

    pub fn summary(&self) -> &str {
        match self {
            Self::Checked(report) => &report.summary,
            Self::InTheCloud => "This file is still in the cloud, so it hasn’t been read.",
            Self::Unreadable => {
                "Windows wouldn’t let us read this file. Another app may be using it."
            }
        }
    }
}

pub fn wanted(path: &Path) -> bool {
    kind_of(path).is_some()
        && fs::symlink_metadata(path)
            .is_ok_and(|found| found.file_attributes() & FILE_ATTRIBUTE_DIRECTORY == 0)
}

pub fn listen(paths: Receiver<PathBuf>, outcomes: Sender<(PathBuf, Outcome)>) {
    thread::spawn(move || {
        let mut seen: HashMap<PathBuf, (Stamp, Outcome)> = HashMap::new();
        while let Ok(mut path) = paths.recv() {
            while let Ok(newer) = paths.try_recv() {
                path = newer;
            }
            let stamp = stamp(&path);
            let known = seen
                .get(&path)
                .filter(|(then, _)| stamp.is_some() && stamp.as_ref() == Some(then));
            let outcome = match known {
                Some((_, outcome)) => outcome.clone(),
                None => {
                    let outcome = check(&path);
                    if let (Some(stamp), Outcome::Checked(_)) = (stamp, &outcome) {
                        seen.insert(path.clone(), (stamp, outcome.clone()));
                    }
                    outcome
                }
            };
            if outcomes.send((path, outcome)).is_err() {
                return;
            }
        }
    });
}

type Stamp = (u64, SystemTime);

fn stamp(path: &Path) -> Option<Stamp> {
    let found = fs::metadata(path).ok()?;
    Some((found.len(), found.modified().ok()?))
}

fn check(path: &Path) -> Outcome {
    let away = FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
    if fs::symlink_metadata(path).is_ok_and(|found| found.file_attributes() & away != 0) {
        return Outcome::InTheCloud;
    }
    match exeplain_engine::check(path) {
        Ok(Some(report)) => Outcome::Checked(Box::new(report)),
        _ => Outcome::Unreadable,
    }
}
