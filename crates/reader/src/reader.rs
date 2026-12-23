use std::path::Path;

use exeplain_common::{
    Answer, Evidence, Fact, FactKind, ReadError, Reader, Report, Source, Verdict,
};
use sha2::{Digest, Sha256};

use crate::anthropic::{Anthropic, Model};
use crate::limits::Limits;
use crate::provider::{Provider, ProviderError};
use crate::reading::{self, Outcome};
use crate::tools::Opinion;
use crate::touch::Touch;

const KINDS: [(Touch, FactKind); 10] = [
    (Touch::Network, FactKind::Network),
    (Touch::Passwords, FactKind::Passwords),
    (Touch::Startup, FactKind::Startup),
    (Touch::Files, FactKind::Files),
    (Touch::Keyboard, FactKind::Keyboard),
    (Touch::Screen, FactKind::Screen),
    (Touch::OtherPrograms, FactKind::OtherPrograms),
    (Touch::SecurityTools, FactKind::SecurityTools),
    (Touch::SystemSettings, FactKind::SystemSettings),
    (Touch::Money, FactKind::Money),
];

pub struct AiReader {
    provider: Option<Box<dyn Provider>>,
    limits: Limits,
}

impl AiReader {
    pub fn new(key: &str, limits: Limits) -> Self {
        let key = Some(key.trim()).filter(|key| !key.is_empty());
        let provider = key
            .and_then(|key| Anthropic::new(key, Model::default()))
            .map(|provider| Box::new(provider) as Box<dyn Provider>);
        Self { provider, limits }
    }

    pub fn with_provider(provider: Box<dyn Provider>, limits: Limits) -> Self {
        Self {
            provider: Some(provider),
            limits,
        }
    }
}

impl Reader for AiReader {
    fn read(&self, file: &Path, quick: &Report) -> Result<Report, ReadError> {
        let provider = self.provider.as_deref().ok_or(ReadError::NotConfigured)?;
        let Some((name, bytes)) = load(file, quick, &self.limits)? else {
            return Ok(too_large(quick));
        };
        let signer = signer(quick);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(failed)?;
        let outcome = runtime
            .block_on(reading::read(&name, bytes, signer, provider, &self.limits))
            .map_err(|error| match error {
                ProviderError::Key => ReadError::NotConfigured,
                ProviderError::Offline => ReadError::Offline,
                ProviderError::Limit => ReadError::LimitReached,
                ProviderError::Failed(reason) => ReadError::Failed(reason),
            })?;
        if outcome.refused {
            return Err(ReadError::Refused);
        }
        Ok(report(quick, outcome))
    }
}

pub fn load(
    file: &Path,
    quick: &Report,
    limits: &Limits,
) -> Result<Option<(String, Vec<u8>)>, ReadError> {
    if std::fs::metadata(file).map_err(failed)?.len() > limits.file_bytes as u64 {
        return Ok(None);
    }
    let bytes = std::fs::read(file).map_err(failed)?;
    if !fingerprint(&bytes).eq_ignore_ascii_case(&quick.sha256) {
        return Err(ReadError::Changed);
    }
    let name = file
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(Some((name, bytes)))
}

pub fn signer(quick: &Report) -> Option<&str> {
    quick
        .facts
        .iter()
        .find(|fact| fact.kind == FactKind::Publisher && fact.answer == Answer::Yes)
        .and_then(|fact| fact.detail.as_deref())
}

pub fn fingerprint(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn failed(error: impl std::fmt::Display) -> ReadError {
    ReadError::Failed(error.to_string())
}

pub fn report(quick: &Report, outcome: Outcome) -> Report {
    let mut facts: Vec<Fact> = KINDS
        .iter()
        .map(|(touch, kind)| {
            let answer = if outcome.findings.iter().any(|f| f.touch == *touch) {
                Answer::Yes
            } else if outcome.opinion == Opinion::Safe {
                Answer::No
            } else {
                Answer::Unknown
            };
            Fact::new(*kind, answer)
        })
        .collect();
    facts.extend(publisher(quick));
    let evidence = outcome
        .findings
        .iter()
        .flat_map(|finding| {
            finding.evidence.iter().map(|(location, excerpt)| Evidence {
                claim: finding.text.clone(),
                location: location.clone(),
                excerpt: excerpt.clone(),
            })
        })
        .collect();
    Report {
        sha256: quick.sha256.clone(),
        verdict: match outcome.opinion {
            Opinion::Safe => Verdict::Safe,
            Opinion::Dangerous => Verdict::Unsafe,
            Opinion::Unsure => Verdict::Unsure,
        },
        summary: outcome.summary,
        facts,
        evidence,
        unread: outcome.unread,
        source: Source::Reader,
    }
}

fn publisher(quick: &Report) -> Option<Fact> {
    quick
        .facts
        .iter()
        .find(|fact| fact.kind == FactKind::Publisher)
        .cloned()
}

pub fn too_large(quick: &Report) -> Report {
    Report {
        sha256: quick.sha256.clone(),
        verdict: Verdict::Unsure,
        summary: "This file is too large for Exeplain to read.".to_owned(),
        facts: publisher(quick).into_iter().collect(),
        evidence: Vec::new(),
        unread: vec!["The file is too large to read.".to_owned()],
        source: Source::Reader,
    }
}
