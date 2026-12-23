use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread;

use exeplain_reader::{FetchError, LocalModel, fingerprint};

const BODY: &[u8] = b"a small pretend model that arrives in pieces";

fn folder(name: &str) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("model-{name}"));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn serve(resumes: bool) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut from = 0;
            for line in BufReader::new(&stream).lines() {
                let line = line.unwrap().to_lowercase();
                if let Some(range) = line.strip_prefix("range: bytes=") {
                    from = range.trim_end_matches('-').parse().unwrap();
                }
                if line.is_empty() {
                    break;
                }
            }
            let (status, body) = if resumes {
                ("206 Partial Content", &BODY[from..])
            } else {
                ("200 OK", BODY)
            };
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(body).unwrap();
        }
    });
    format!("http://{address}/model")
}

fn model<'a>(url: &'a str, sha256: &'a str) -> LocalModel<'a> {
    LocalModel {
        file: "model.gguf",
        url,
        bytes: BODY.len() as u64,
        sha256,
    }
}

#[test]
fn a_model_is_downloaded_once() {
    let (folder, url, sha256) = (folder("once"), serve(true), fingerprint(BODY));
    let model = model(&url, &sha256);
    assert_eq!(model.installed(&folder), None);
    let mut seen = 0;
    let file = model
        .fetch(&folder, |done| {
            seen = done;
            true
        })
        .unwrap();
    assert_eq!(seen, BODY.len() as u64);
    assert_eq!(std::fs::read(&file).unwrap(), BODY);
    assert_eq!(model.installed(&folder), Some(file.clone()));
    assert_eq!(model.fetch(&folder, |_| false), Ok(file));
}

#[test]
fn a_download_carries_on_where_it_stopped() {
    for resumes in [true, false] {
        let folder = folder(&format!("resume-{resumes}"));
        let (url, sha256) = (serve(resumes), fingerprint(BODY));
        std::fs::write(folder.join("model.gguf.part"), &BODY[..10]).unwrap();
        let file = model(&url, &sha256).fetch(&folder, |_| true).unwrap();
        assert_eq!(std::fs::read(file).unwrap(), BODY);
    }
}

#[test]
fn a_changed_model_is_thrown_away() {
    let (folder, url, sha256) = (folder("changed"), serve(true), fingerprint(b"other"));
    let model = model(&url, &sha256);
    assert_eq!(model.fetch(&folder, |_| true), Err(FetchError::Damaged));
    assert_eq!(model.installed(&folder), None);
    assert!(!folder.join("model.gguf.part").exists());
}

#[test]
fn a_download_can_be_stopped() {
    let (folder, url, sha256) = (folder("stopped"), serve(true), fingerprint(BODY));
    let model = model(&url, &sha256);
    assert_eq!(model.fetch(&folder, |_| false), Err(FetchError::Stopped));
    assert_eq!(model.installed(&folder), None);
}

#[test]
fn no_connection_is_reported() {
    let folder = folder("offline");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/model", listener.local_addr().unwrap());
    drop(listener);
    let sha256 = fingerprint(BODY);
    let model = model(&url, &sha256);
    assert_eq!(model.fetch(&folder, |_| true), Err(FetchError::Offline));
}
