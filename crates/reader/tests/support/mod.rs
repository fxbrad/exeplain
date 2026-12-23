#![allow(dead_code)]

use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use exeplain_common::{ReadError, Reader, Report, Source, Verdict};
use exeplain_reader::{
    AiReader, Brief, Call, Conversation, Input, Limits, Provider, ProviderError, Stop, Turn,
    fingerprint,
};
use serde_json::{Value, json};

static NEXT: AtomicUsize = AtomicUsize::new(0);

pub type Log = Arc<Mutex<Vec<String>>>;

#[derive(Clone, Default)]
pub struct Script {
    steps: Arc<Mutex<VecDeque<Result<Turn, ProviderError>>>>,
    pub log: Log,
}

impl Script {
    pub fn call(self, name: &str, input: Value) -> Self {
        self.calls(&[(name, input)])
    }

    pub fn calls(self, calls: &[(&str, Value)]) -> Self {
        let calls = calls
            .iter()
            .enumerate()
            .map(|(i, (name, input))| Call {
                id: format!("call{i}"),
                name: (*name).to_owned(),
                input: input.clone(),
            })
            .collect();
        self.turn(Ok(Turn {
            calls,
            stop: Stop::Tools,
            cost_usd: 0.01,
        }))
    }

    pub fn stop(self, stop: Stop) -> Self {
        self.turn(Ok(Turn {
            calls: Vec::new(),
            stop,
            cost_usd: 0.01,
        }))
    }

    pub fn turn(self, turn: Result<Turn, ProviderError>) -> Self {
        self.steps.lock().unwrap().push_back(turn);
        self
    }

    pub fn agree(self, claims: usize) -> Self {
        self.judge(&(0..=claims).map(|_| true).collect::<Vec<_>>())
    }

    pub fn judge(self, results: &[bool]) -> Self {
        let results: Vec<_> = results
            .iter()
            .enumerate()
            .map(|(claim, supported)| json!({ "claim": claim, "supported": supported }))
            .collect();
        self.call("judge", json!({ "results": results }))
    }

    pub fn said(&self) -> String {
        self.log.lock().unwrap().join("\n")
    }

    pub fn left(&self) -> usize {
        self.steps.lock().unwrap().len()
    }
}

impl Provider for Script {
    fn open(&self, brief: Brief) -> Box<dyn Conversation> {
        self.log.lock().unwrap().push(brief.opening);
        Box::new(self.clone())
    }
}

#[async_trait]
impl Conversation for Script {
    async fn next(&mut self, input: Input) -> Result<Turn, ProviderError> {
        match input {
            Input::Start => {}
            Input::Say(text) => self.log.lock().unwrap().push(text),
            Input::Results(replies) => {
                let mut log = self.log.lock().unwrap();
                log.extend(replies.into_iter().map(|reply| reply.content));
            }
        }
        let step = self.steps.lock().unwrap().pop_front();
        step.unwrap_or_else(|| Err(ProviderError::Failed("script ended".into())))
    }
}

pub fn save(name: &str, bytes: &[u8]) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::File::create(&path)
        .unwrap()
        .write_all(bytes)
        .unwrap();
    path
}

pub fn quick(bytes: &[u8]) -> Report {
    Report {
        sha256: fingerprint(bytes),
        verdict: Verdict::Unchecked,
        summary: String::new(),
        facts: Vec::new(),
        evidence: Vec::new(),
        unread: Vec::new(),
        source: Source::Local,
    }
}

pub fn read(name: &str, bytes: &[u8], script: &Script) -> Result<Report, ReadError> {
    read_with(name, bytes, script, Limits::default())
}

pub fn read_with(
    name: &str,
    bytes: &[u8],
    script: &Script,
    limits: Limits,
) -> Result<Report, ReadError> {
    let reader = AiReader::with_provider(Box::new(script.clone()), limits);
    reader.read(&save(name, bytes), &quick(bytes))
}

pub fn finding(text: &str, touch: &str, harmful: bool, proof: [&str; 3]) -> Value {
    json!({
        "text": text,
        "touch": touch,
        "harmful": harmful,
        "evidence": [{ "part": proof[0], "place": proof[1], "quote": proof[2] }],
    })
}

pub fn submission(opinion: &str, summary: &str, findings: &[Value]) -> Value {
    json!({
        "opinion": opinion,
        "summary": summary,
        "findings": findings,
        "could_not_read": [],
    })
}

pub fn program(message: &str) -> Vec<u8> {
    const BASE: u64 = 0x1_4000_0000;
    const CODE: u32 = 0x1000;
    const DATA: u32 = 0x2000;
    let mut data = vec![0u8; 0x200];
    let put = |data: &mut Vec<u8>, at: usize, bytes: &[u8]| {
        data[at..at + bytes.len()].copy_from_slice(bytes);
    };
    put(&mut data, 0x00, &(DATA + 0x40).to_le_bytes());
    put(&mut data, 0x0c, &(DATA + 0x80).to_le_bytes());
    put(&mut data, 0x10, &(DATA + 0x60).to_le_bytes());
    let name = u64::from(DATA + 0x90).to_le_bytes();
    put(&mut data, 0x40, &name);
    put(&mut data, 0x60, &name);
    put(&mut data, 0x80, b"KERNEL32.dll\0");
    put(&mut data, 0x92, b"WinExec\0");
    put(&mut data, 0x100, message.as_bytes());

    let mut code = vec![0u8; 0x200];
    let mut body = vec![0x48, 0x83, 0xec, 0x28, 0x48, 0x8d, 0x0d];
    body.extend((DATA + 0x100 - (CODE + 11)).to_le_bytes());
    body.extend([0xff, 0x15]);
    body.extend((DATA + 0x60 - (CODE + 17)).to_le_bytes());
    body.extend([0x48, 0x83, 0xc4, 0x28, 0xc3]);
    code[..body.len()].copy_from_slice(&body);

    let mut out = vec![0u8; 0x200];
    out[..2].copy_from_slice(b"MZ");
    out[0x3c] = 0x40;
    let mut head = b"PE\0\0".to_vec();
    head.extend(0x8664u16.to_le_bytes());
    head.extend(2u16.to_le_bytes());
    head.extend([0; 12]);
    head.extend(240u16.to_le_bytes());
    head.extend(0x22u16.to_le_bytes());
    let mut optional = vec![0u8; 240];
    let mut set = |at: usize, bytes: &[u8]| {
        optional[at..at + bytes.len()].copy_from_slice(bytes);
    };
    set(0, &0x20bu16.to_le_bytes());
    set(4, &0x200u32.to_le_bytes());
    set(16, &CODE.to_le_bytes());
    set(20, &CODE.to_le_bytes());
    set(24, &BASE.to_le_bytes());
    set(32, &0x1000u32.to_le_bytes());
    set(36, &0x200u32.to_le_bytes());
    set(40, &6u16.to_le_bytes());
    set(48, &6u16.to_le_bytes());
    set(56, &0x3000u32.to_le_bytes());
    set(60, &0x200u32.to_le_bytes());
    set(68, &3u16.to_le_bytes());
    set(108, &16u32.to_le_bytes());
    set(120, &DATA.to_le_bytes());
    set(124, &40u32.to_le_bytes());
    head.extend(optional);
    for (name, address, start, flags) in [
        (b".text\0\0\0", CODE, 0x200u32, 0x6000_0020u32),
        (b".rdata\0\0", DATA, 0x400, 0x4000_0040),
    ] {
        head.extend(name);
        for value in [0x200, address, 0x200, start, 0, 0, 0, flags] {
            head.extend(value.to_le_bytes());
        }
    }
    out[0x40..0x40 + head.len()].copy_from_slice(&head);
    out.extend(code);
    out.extend(data);
    out
}
