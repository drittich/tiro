use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use async_trait::async_trait;
use sha2::{Digest, Sha256};
use tiro_core::local::models::{Body, DownloadError, Fetcher, ModelFile, ModelState};
use tiro_core::platform::DataFolder;

/// Serves `data` in 10-byte pieces, from the requested offset unless it ignores ranges. Can fail after a number of
/// pieces, as a dropped connection would.
struct FakeServer {
    data: Vec<u8>,
    ignores_ranges: bool,
    fail_after_pieces: Option<usize>,
    offsets: Mutex<Vec<u64>>,
}

impl FakeServer {
    fn new(data: &[u8]) -> Self {
        Self { data: data.to_vec(), ignores_ranges: false, fail_after_pieces: None, offsets: Mutex::default() }
    }
}

struct FakeBody {
    pieces: Vec<Vec<u8>>,
    start: u64,
    fail_after: Option<usize>,
    sent: usize,
}

#[async_trait]
impl Fetcher for FakeServer {
    async fn fetch(&self, _url: &str, offset: u64) -> Result<Box<dyn Body>, String> {
        self.offsets.lock().unwrap().push(offset);
        let start = if self.ignores_ranges { 0 } else { offset };
        let pieces = self.data[start as usize..].chunks(10).map(<[u8]>::to_vec).collect();
        Ok(Box::new(FakeBody { pieces, start, fail_after: self.fail_after_pieces, sent: 0 }))
    }
}

#[async_trait]
impl Body for FakeBody {
    fn start(&self) -> u64 {
        self.start
    }

    async fn next(&mut self) -> Result<Option<Vec<u8>>, String> {
        if self.fail_after == Some(self.sent) {
            return Err("connection reset".into());
        }
        self.sent += 1;
        Ok((!self.pieces.is_empty()).then(|| self.pieces.remove(0)))
    }
}

fn model_of(data: &[u8]) -> ModelFile {
    ModelFile {
        file_name: "ggml-test-q8_0.bin".into(),
        url: "https://example.test/ggml-test-q8_0.bin".into(),
        sha256: format!("{:x}", Sha256::digest(data)),
        size: data.len() as u64,
    }
}

fn data() -> Vec<u8> {
    (0..95u8).collect()
}

#[tokio::test]
async fn a_downloaded_model_is_ready_and_progress_reaches_its_size() {
    let dir = tempfile::tempdir().unwrap();
    let store = DataFolder::new(dir.path().to_owned()).models();
    let model = model_of(&data());
    let progress = Mutex::new(Vec::new());
    assert_eq!(store.state(&model), ModelState::Missing);

    let result = store.download(&model, &FakeServer::new(&data()), &AtomicBool::new(false), &|done| progress.lock().unwrap().push(done)).await;

    assert_eq!(result, Ok(()));
    assert_eq!(store.state(&model), ModelState::Ready);
    assert_eq!(std::fs::read(store.path(&model)).unwrap(), data());
    let progress = progress.into_inner().unwrap();
    assert_eq!(progress.last(), Some(&95));
    assert!(progress.windows(2).all(|w| w[0] <= w[1]), "{progress:?}");
}

#[tokio::test]
async fn a_cancelled_download_keeps_what_it_has_and_resumes_from_there() {
    let dir = tempfile::tempdir().unwrap();
    let store = DataFolder::new(dir.path().to_owned()).models();
    let model = model_of(&data());
    let cancel = AtomicBool::new(false);

    let result = store
        .download(&model, &FakeServer::new(&data()), &cancel, &|done| {
            if done >= 30 {
                cancel.store(true, Ordering::SeqCst);
            }
        })
        .await;

    assert_eq!(result, Err(DownloadError::Cancelled));
    assert_eq!(store.state(&model), ModelState::Partial { downloaded: 30 });

    let server = FakeServer::new(&data());
    let result = store.download(&model, &server, &AtomicBool::new(false), &|_| {}).await;

    assert_eq!(result, Ok(()));
    assert_eq!(*server.offsets.lock().unwrap(), [30]);
    assert_eq!(std::fs::read(store.path(&model)).unwrap(), data());
}

#[tokio::test]
async fn a_dropped_connection_keeps_the_partial_download() {
    let dir = tempfile::tempdir().unwrap();
    let store = DataFolder::new(dir.path().to_owned()).models();
    let model = model_of(&data());
    let server = FakeServer { fail_after_pieces: Some(4), ..FakeServer::new(&data()) };

    let result = store.download(&model, &server, &AtomicBool::new(false), &|_| {}).await;

    assert!(matches!(result, Err(DownloadError::Network(_))), "{result:?}");
    assert_eq!(store.state(&model), ModelState::Partial { downloaded: 40 });
}

#[tokio::test]
async fn a_server_that_ignores_the_range_sends_the_whole_file_again_and_it_is_not_doubled() {
    let dir = tempfile::tempdir().unwrap();
    let store = DataFolder::new(dir.path().to_owned()).models();
    let model = model_of(&data());
    let cancel = AtomicBool::new(false);
    let _ = store
        .download(&model, &FakeServer::new(&data()), &cancel, &|done| {
            if done >= 30 {
                cancel.store(true, Ordering::SeqCst);
            }
        })
        .await;

    let server = FakeServer { ignores_ranges: true, ..FakeServer::new(&data()) };
    let result = store.download(&model, &server, &AtomicBool::new(false), &|_| {}).await;

    assert_eq!(result, Ok(()));
    assert_eq!(std::fs::read(store.path(&model)).unwrap(), data());
}

#[tokio::test]
async fn a_download_that_does_not_match_its_checksum_is_discarded() {
    let dir = tempfile::tempdir().unwrap();
    let store = DataFolder::new(dir.path().to_owned()).models();
    let model = model_of(&data());
    let mut tampered = data();
    tampered[50] ^= 0xff;

    let result = store.download(&model, &FakeServer::new(&tampered), &AtomicBool::new(false), &|_| {}).await;

    assert_eq!(result, Err(DownloadError::Checksum));
    assert_eq!(store.state(&model), ModelState::Missing);
}

#[tokio::test]
async fn a_deleted_model_is_missing_and_its_partial_download_goes_too() {
    let dir = tempfile::tempdir().unwrap();
    let store = DataFolder::new(dir.path().to_owned()).models();
    let model = model_of(&data());
    store.download(&model, &FakeServer::new(&data()), &AtomicBool::new(false), &|_| {}).await.unwrap();

    store.delete(&model).unwrap();

    assert_eq!(store.state(&model), ModelState::Missing);
    let server = FakeServer { fail_after_pieces: Some(2), ..FakeServer::new(&data()) };
    let _ = store.download(&model, &server, &AtomicBool::new(false), &|_| {}).await;
    store.delete(&model).unwrap();
    assert_eq!(store.state(&model), ModelState::Missing);
    // Deleting what isn't there is fine.
    store.delete(&model).unwrap();
}
