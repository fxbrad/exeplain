use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::RANGE;
use sha2::{Digest, Sha256};

const PATIENCE: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LocalModel<'a> {
    pub file: &'a str,
    pub url: &'a str,
    pub bytes: u64,
    pub sha256: &'a str,
}

#[derive(Debug, Eq, PartialEq)]
pub enum FetchError {
    Offline,
    Stopped,
    Damaged,
    Disk(String),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Offline => "Exeplain couldn’t get online.",
            Self::Stopped => "The download was stopped.",
            Self::Damaged => "The download was damaged. Try again.",
            Self::Disk(_) => "The download couldn’t be saved. Check there is enough space.",
        })
    }
}

impl std::error::Error for FetchError {}

impl LocalModel<'static> {
    pub const SMALL: Self = Self {
        file: "Qwen3-0.6B-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/Qwen3-0.6B-GGUF/resolve/main/Qwen3-0.6B-Q4_K_M.gguf",
        bytes: 396_705_472,
        sha256: "ac2d97712095a558e31573f62f466a3f9d93990898b0ec79d7c974c1780d524a",
    };

    pub const LARGE: Self = Self {
        file: "gemma-4-E2B-it-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/gemma-4-E2B-it-GGUF/resolve/0314792d7f1f7e229411f620751375812bb9faf2/gemma-4-E2B-it-Q4_K_M.gguf",
        bytes: 3_106_738_272,
        sha256: "740185b21d22ceb83a11c3aa62ad5842ef32c70f6096d756bbee85a1e4ec34b8",
    };
}

impl LocalModel<'_> {
    pub fn installed(&self, folder: &Path) -> Option<PathBuf> {
        let file = folder.join(self.file);
        let size = fs::metadata(&file).ok()?.len();
        (size == self.bytes).then_some(file)
    }

    pub fn fetch(
        &self,
        folder: &Path,
        keep_going: impl FnMut(u64) -> bool,
    ) -> Result<PathBuf, FetchError> {
        if let Some(file) = self.installed(folder) {
            return Ok(file);
        }
        fs::create_dir_all(folder).map_err(disk)?;
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(disk)?
            .block_on(self.download(folder, keep_going))
    }

    async fn download(
        &self,
        folder: &Path,
        mut keep_going: impl FnMut(u64) -> bool,
    ) -> Result<PathBuf, FetchError> {
        let partial = folder.join(format!("{}.part", self.file));
        let mut hash = Sha256::new();
        let mut done = resume(&partial, &mut hash).map_err(disk)?;
        if done > self.bytes {
            fs::remove_file(&partial).map_err(disk)?;
            hash = Sha256::new();
            done = 0;
        }
        if done < self.bytes {
            let client = reqwest::Client::builder()
                .connect_timeout(PATIENCE)
                .read_timeout(PATIENCE)
                .build()
                .map_err(|_| FetchError::Offline)?;
            let mut reply = client
                .get(self.url)
                .header(RANGE, format!("bytes={done}-"))
                .send()
                .await
                .and_then(reqwest::Response::error_for_status)
                .map_err(|_| FetchError::Offline)?;
            if reply.status() != StatusCode::PARTIAL_CONTENT {
                hash = Sha256::new();
                done = 0;
            }
            let mut out = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .open(&partial)
                .map_err(disk)?;
            out.set_len(done).map_err(disk)?;
            std::io::Seek::seek(&mut out, std::io::SeekFrom::End(0)).map_err(disk)?;
            while let Some(chunk) = reply.chunk().await.map_err(|_| FetchError::Offline)? {
                done += chunk.len() as u64;
                if done > self.bytes {
                    break;
                }
                out.write_all(&chunk).map_err(disk)?;
                hash.update(&chunk);
                if !keep_going(done) {
                    return Err(FetchError::Stopped);
                }
            }
            out.sync_all().map_err(disk)?;
        }
        if done < self.bytes {
            return Err(FetchError::Offline);
        }
        let found: String = hash
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if done != self.bytes || found != self.sha256 {
            fs::remove_file(&partial).map_err(disk)?;
            return Err(FetchError::Damaged);
        }
        let file = folder.join(self.file);
        fs::rename(&partial, &file).map_err(disk)?;
        Ok(file)
    }
}

fn resume(partial: &Path, hash: &mut Sha256) -> std::io::Result<u64> {
    let mut file = match File::open(partial) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error),
    };
    let mut buffer = vec![0; 1 << 20];
    let mut done = 0;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(done);
        }
        hash.update(&buffer[..read]);
        done += read as u64;
    }
}

fn disk(error: std::io::Error) -> FetchError {
    FetchError::Disk(error.to_string())
}
