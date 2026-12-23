use std::{
    env,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::Duration,
};

use exeplain_common::{Answer, Reader, Report, Source};
use exeplain_reader::{FetchError, Limits, Llama, LocalModel, LocalReader};
use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};

use crate::dialog::{Choice, ask};

const MODEL: LocalModel<'static> = LocalModel::SMALL;
const IDLE: Duration = Duration::from_secs(300);
const DOWNLOAD: i32 = 100;
const LATER: i32 = 101;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Step {
    #[default]
    Waiting,
    Fetching(u8),
    Reading,
}

#[derive(Default)]
pub struct Desk {
    step: Mutex<(PathBuf, Step)>,
    stop: AtomicBool,
}

impl Desk {
    pub fn step(&self, path: &Path) -> Step {
        let step = self.lock();
        match step.1 {
            Step::Reading if step.0 != path => Step::Waiting,
            step => step,
        }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    fn set(&self, path: &Path, step: Step) {
        *self.lock() = (path.to_path_buf(), step);
    }

    fn lock(&self) -> MutexGuard<'_, (PathBuf, Step)> {
        self.step.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct Finished {
    pub path: PathBuf,
    pub sha256: String,
    pub result: Result<Report, Option<String>>,
}

pub fn listen(jobs: Receiver<(PathBuf, Report)>, finished: Sender<Finished>) -> Arc<Desk> {
    let desk = Arc::new(Desk::default());
    let shared = desk.clone();
    thread::spawn(move || {
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        }
        let mut reader = None;
        loop {
            let (path, quick) = match jobs.recv_timeout(IDLE) {
                Ok(job) => job,
                Err(RecvTimeoutError::Timeout) => {
                    reader = None;
                    match jobs.recv() {
                        Ok(job) => job,
                        Err(_) => return,
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let result = read(&shared, &mut reader, &path, &quick);
            shared.set(&path, Step::Waiting);
            let sha256 = quick.sha256;
            if finished
                .send(Finished {
                    path,
                    sha256,
                    result,
                })
                .is_err()
            {
                return;
            }
        }
    });
    desk
}

fn read(
    desk: &Desk,
    reader: &mut Option<LocalReader>,
    path: &Path,
    quick: &Report,
) -> Result<Report, Option<String>> {
    let reader = match reader {
        Some(reader) => reader,
        None => reader.insert(prepare(desk, path)?),
    };
    desk.set(path, Step::Reading);
    let report = reader
        .read(path, quick)
        .map_err(|error| Some(error.to_string()))?;
    Ok(combine(quick, report))
}

fn prepare(desk: &Desk, path: &Path) -> Result<LocalReader, Option<String>> {
    let folder = env::var_os("LOCALAPPDATA")
        .map(|base| PathBuf::from(base).join("Exeplain").join("model"))
        .ok_or_else(|| Some("Exeplain couldn’t find a place to keep its AI.".to_string()))?;
    let model = match MODEL.installed(&folder) {
        Some(model) => model,
        None => {
            if !agreed() {
                return Err(None);
            }
            desk.stop.store(false, Ordering::Relaxed);
            desk.set(path, Step::Fetching(0));
            let fetched = MODEL.fetch(&folder, |done| {
                desk.set(path, Step::Fetching((done * 100 / MODEL.bytes) as u8));
                !desk.stop.load(Ordering::Relaxed)
            });
            match fetched {
                Ok(model) => model,
                Err(FetchError::Stopped) => return Err(None),
                Err(error) => return Err(Some(error.to_string())),
            }
        }
    };
    desk.set(path, Step::Reading);
    let llama = Llama::load(&model)
        .map_err(|_| Some("The AI couldn’t start. This PC may be short of memory.".to_string()))?;
    Ok(LocalReader::with_writer(Box::new(llama), Limits::default()))
}

fn agreed() -> bool {
    let size = MODEL.bytes / 1_000_000;
    let choice = ask(
        None,
        "Download Exeplain’s AI?",
        &format!(
            "It’s {size} MB and only downloads once. It reads files on this PC, so they never leave it."
        ),
        vec![
            Choice {
                id: DOWNLOAD,
                text: "Download",
                main: true,
            },
            Choice {
                id: LATER,
                text: "Not now",
                main: false,
            },
        ],
    );
    choice == Ok(DOWNLOAD)
}

fn combine(quick: &Report, mut report: Report) -> Report {
    for fact in &mut report.facts {
        let known = quick
            .facts
            .iter()
            .find(|known| known.kind == fact.kind && known.answer != Answer::Unknown);
        if let Some(known) = known.filter(|_| fact.answer == Answer::Unknown) {
            *fact = known.clone();
        }
    }
    for known in &quick.facts {
        if !report.facts.iter().any(|fact| fact.kind == known.kind) {
            report.facts.push(known.clone());
        }
    }
    report.source = Source::Reader;
    report
}
