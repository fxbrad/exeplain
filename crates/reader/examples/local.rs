use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use exeplain_common::{Fact, FactKind, Reader, Report, Source, Verdict};
use exeplain_reader::{Limits, Llama, LocalReader, fingerprint};

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let Some(model) = args.next() else {
        eprintln!("usage: local <model.gguf> <file>...");
        return ExitCode::FAILURE;
    };
    let llama = match Llama::load(&model) {
        Ok(llama) => llama,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let reader = LocalReader::with_writer(Box::new(llama), Limits::default());
    for file in args {
        let Ok(bytes) = std::fs::read(&file) else {
            eprintln!("{} can’t be opened", file.display());
            return ExitCode::FAILURE;
        };
        let quick = Report {
            sha256: fingerprint(&bytes),
            verdict: Verdict::Unchecked,
            summary: String::new(),
            facts: vec![Fact::new(
                FactKind::Publisher,
                exeplain_common::Answer::Unknown,
            )],
            evidence: Vec::new(),
            unread: Vec::new(),
            source: Source::Local,
        };
        let started = Instant::now();
        match reader.read(&file, &quick) {
            Ok(report) => {
                let seconds = started.elapsed().as_secs_f32();
                println!("{} ({seconds:.1}s): {:?}", file.display(), report.verdict);
                println!("  {}", report.summary);
                for item in &report.evidence {
                    println!("  - {} [{}] {}", item.claim, item.location, item.excerpt);
                }
                for item in &report.unread {
                    println!("  ? {item}");
                }
            }
            Err(error) => println!("{}: {error} {error:?}", file.display()),
        }
    }
    ExitCode::SUCCESS
}
