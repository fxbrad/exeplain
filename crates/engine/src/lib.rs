mod batch;
mod kind;
mod known;
mod program;
mod rules;
mod signature;

use std::{
    fs::File,
    io::{self, Read, Seek},
    panic,
    path::Path,
};

use exeplain_common::{Answer, Evidence, Fact, FactKind, Report, Source, Verdict};
use sha2::{Digest, Sha256};

pub use kind::{Kind, extensions, kind_of};
use rules::Matches;
use signature::Signature;

const READ_LIMIT: u64 = 128 * 1024 * 1024;

pub fn check(path: &Path) -> io::Result<Option<Report>> {
    let Some(kind) = kind_of(path) else {
        return Ok(None);
    };
    let mut file = open(path)?;
    let sha256 = fingerprint(&mut file)?;
    if let Some(known) = known::dangerous(&sha256) {
        return Ok(Some(report(
            sha256,
            Verdict::Unsafe,
            known.summary,
            vec![],
            vec![],
        )));
    }
    let bytes = if file.metadata()?.len() <= READ_LIMIT {
        file.rewind()?;
        let mut bytes = Vec::new();
        (&mut file).take(READ_LIMIT).read_to_end(&mut bytes)?;
        if hex(&Sha256::digest(&bytes)) != sha256 {
            return Err(io::Error::other("the file changed while it was being read"));
        }
        Some(bytes)
    } else {
        None
    };
    Ok(Some(match kind {
        Kind::Batch | Kind::Script => script(sha256, kind, bytes.as_deref()),
        Kind::Program | Kind::Installer => {
            program(sha256, signature::verify(path, &file), bytes.as_deref())
        }
    }))
}

#[cfg(windows)]
fn open(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 1;
    const FILE_SHARE_DELETE: u32 = 4;
    File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
        .open(path)
}

#[cfg(not(windows))]
fn open(path: &Path) -> io::Result<File> {
    File::open(path)
}

fn fingerprint(file: &mut File) -> io::Result<String> {
    let mut hash = Sha256::new();
    io::copy(file, &mut hash)?;
    Ok(hex(&hash.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn report(
    sha256: String,
    verdict: Verdict,
    summary: &str,
    facts: Vec<Fact>,
    evidence: Vec<Evidence>,
) -> Report {
    Report {
        sha256,
        verdict,
        summary: summary.into(),
        facts,
        evidence,
        unread: vec![],
        source: Source::Local,
    }
}

fn script(sha256: String, kind: Kind, bytes: Option<&[u8]>) -> Report {
    let Some(source) = bytes.and_then(decode) else {
        return report(
            sha256,
            Verdict::Unchecked,
            "This script couldn’t be read as text, so we can’t say what it does.",
            facts(&Matches::default(), Answer::Unknown),
            vec![],
        );
    };
    if kind == Kind::Batch && batch::only_harmless(&source) {
        return report(
            sha256,
            Verdict::Safe,
            "It only shows text and moves between folders. It doesn’t change or open anything.",
            facts(&Matches::default(), Answer::No),
            vec![],
        );
    }
    let found = rules::scan_script(&source);
    let facts = facts(&found, Answer::Unknown);
    let steals = found.passwords.is_some() && found.sends.is_some();
    let (verdict, summary) = if steals {
        (
            Verdict::Unsafe,
            "It looks for the passwords saved in your browser and can send them to someone else.",
        )
    } else if found.passwords.is_some() {
        (
            Verdict::Unchecked,
            "It touches the place where your browser keeps saved passwords.",
        )
    } else {
        (
            Verdict::Unchecked,
            "It runs commands that a quick check can’t vouch for.",
        )
    };
    report(sha256, verdict, summary, facts, evidence(found))
}

fn program(sha256: String, signature: Signature, bytes: Option<&[u8]>) -> Report {
    let inspected = bytes.and_then(|bytes| {
        panic::catch_unwind(|| program::inspect(bytes))
            .ok()
            .flatten()
    });
    let mut found = Matches::default();
    if let Some(program) = &inspected {
        found = rules::scan_text(&program.text);
        found.network = program.network.as_ref().map(|library| Evidence {
            claim: "Goes online".into(),
            location: "list of Windows features it uses".into(),
            excerpt: library.clone(),
        });
    }
    let mut facts = facts(&found, Answer::Unknown);
    let (verdict, summary) = match &signature {
        Signature::Valid(publisher) => (
            Verdict::Safe,
            format!("This comes from {publisher}, and nobody has changed it since they signed it."),
        ),
        Signature::Tampered => (
            Verdict::Unsure,
            "Someone changed this file after its maker signed it.".into(),
        ),
        Signature::Untrusted => (
            Verdict::Unchecked,
            "It has a signature, but Windows can’t confirm who made it.".into(),
        ),
        Signature::Missing => (
            Verdict::Unchecked,
            "It doesn’t say who made it, so we can’t confirm where it came from.".into(),
        ),
    };
    facts.push(match signature {
        Signature::Valid(publisher) => Fact::publisher(publisher),
        _ => Fact::new(FactKind::Publisher, Answer::Unknown),
    });
    report(sha256, verdict, &summary, facts, evidence(found))
}

fn facts(found: &Matches, otherwise: Answer) -> Vec<Fact> {
    let answer = |hit: bool| if hit { Answer::Yes } else { otherwise };
    vec![
        Fact::new(
            FactKind::Network,
            answer(found.network.is_some() || found.sends.is_some()),
        ),
        Fact::new(FactKind::Passwords, answer(found.passwords.is_some())),
        Fact::new(FactKind::Startup, answer(found.startup.is_some())),
    ]
}

fn evidence(found: Matches) -> Vec<Evidence> {
    [found.passwords, found.sends, found.network, found.startup]
        .into_iter()
        .flatten()
        .collect()
}

fn decode(bytes: &[u8]) -> Option<String> {
    let wide = |bytes: &[u8], read: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| read(*pair))
            .collect();
        String::from_utf16(&units).ok()
    };
    match bytes {
        [0xff, 0xfe, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8(rest.to_vec()).ok(),
        _ if bytes.contains(&0) => None,
        _ => Some(String::from_utf8_lossy(bytes).into_owned()),
    }
}
