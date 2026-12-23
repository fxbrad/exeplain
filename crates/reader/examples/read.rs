use std::path::Path;

use exeplain_common::{Reader, Report, Source, Verdict};
use exeplain_reader::{AiReader, Limits, fingerprint};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(file), Some(answer)) = (args.next(), args.next()) else {
        eprintln!("usage: read <file> --send-to-ai");
        std::process::exit(2);
    };
    if answer != "--send-to-ai" {
        eprintln!(
            "Reading sends the file's contents to the AI service. Add --send-to-ai to agree."
        );
        std::process::exit(2);
    }
    let key = std::env::var("ANTHROPIC_API_KEY").unwrap_or_default();
    let quick = Report {
        sha256: fingerprint(&std::fs::read(&file)?),
        verdict: Verdict::Unchecked,
        summary: String::new(),
        facts: Vec::new(),
        evidence: Vec::new(),
        unread: Vec::new(),
        source: Source::Local,
    };
    let report = AiReader::new(&key, Limits::default()).read(Path::new(&file), &quick)?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
