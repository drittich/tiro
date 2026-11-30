//! Local models: which ones Tiro offers, and downloading, checking and deleting them in the models folder.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Read};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

/// The models local transcription offers: whisper large-v3 and large-v3-turbo, quantized to 8 bits (q8_0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LocalModel {
    /// Fast, and nearly as accurate. The default.
    #[default]
    LargeV3Turbo,
    /// More accurate, but slower and about twice the size.
    LargeV3,
}

const MIB: u64 = 1 << 20;

impl LocalModel {
    pub const ALL: [LocalModel; 2] = [LocalModel::LargeV3Turbo, LocalModel::LargeV3];

    /// As the user sees it, and as settings store it.
    pub fn name(self) -> &'static str {
        match self {
            Self::LargeV3Turbo => "large-v3-turbo",
            Self::LargeV3 => "large-v3",
        }
    }

    /// The model id its Chunks are recorded under in the spend ledger.
    pub fn spend_model(self) -> String {
        format!("local/{}-q8_0", self.name())
    }

    /// The pinned download. turbo is whisper.cpp's own build. whisper.cpp publishes no q8_0 of large-v3; this one
    /// is byte-identical to quantizing its `ggml-large-v3.bin` with whisper.cpp 1.8.3's `whisper-quantize` (checked
    /// for ticket 46), so the checksum ties it to the official weights.
    pub fn file(self) -> ModelFile {
        let (file_name, url, sha256, size) = match self {
            Self::LargeV3Turbo => (
                "ggml-large-v3-turbo-q8_0.bin",
                "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q8_0.bin",
                "317eb69c11673c9de1e1f0d459b253999804ec71ac4c23c17ecf5fbe24e259a1",
                874_188_075,
            ),
            Self::LargeV3 => (
                "ggml-large-v3-q8_0.bin",
                "https://huggingface.co/Pomni/whisper-large-v3-ggml-allquants/resolve/main/ggml-large-v3-q8_0.bin",
                "24bc434f372355688ab9a623077a63e5361a1c41f4d8d648977e39f9b060f09e",
                1_656_538_283,
            ),
        };
        ModelFile { file_name: file_name.into(), url: url.into(), sha256: sha256.into(), size }
    }

    /// Free GPU memory to require before loading it: the weights, whisper.cpp's state (measured: 0.25 GB for
    /// turbo, 0.54 GB for large-v3) and room for DTW and the driver.
    pub fn memory_needed(self) -> u64 {
        match self {
            Self::LargeV3Turbo => 1_600 * MIB,
            Self::LargeV3 => 2_700 * MIB,
        }
    }
}

/// A model file to download: where from, and the SHA-256 it must have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFile {
    pub file_name: String,
    pub url: String,
    /// Lowercase hex.
    pub sha256: String,
    /// Bytes.
    pub size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelState {
    Missing,
    /// Part of the file is on disk; a download resumes from there.
    Partial { downloaded: u64 },
    Ready,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DownloadError {
    #[error("download cancelled")]
    Cancelled,
    #[error("download failed: {0}")]
    Network(String),
    #[error("the downloaded model didn't match its checksum, so it was discarded")]
    Checksum,
    #[error("could not save the model: {0}")]
    Io(String),
}

impl From<io::Error> for DownloadError {
    fn from(e: io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

/// HTTP GET with a byte range, behind a trait so tests can serve files without a network.
#[async_trait]
pub trait Fetcher: Send + Sync {
    /// The file at `url`, from byte `offset` on if the server allows it.
    async fn fetch(&self, url: &str, offset: u64) -> Result<Box<dyn Body>, String>;
}

#[async_trait]
pub trait Body: Send {
    /// The byte the body starts at: the requested offset, or 0 when the server sent the whole file instead.
    fn start(&self) -> u64;
    /// The next piece, or `None` at the end.
    async fn next(&mut self) -> Result<Option<Vec<u8>>, String>;
}

/// The models folder, `~/.local/share/tiro/models`. A download in progress is `<file>.part` until its checksum is
/// checked.
pub struct ModelStore {
    dir: PathBuf,
}

impl ModelStore {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn path(&self, model: &ModelFile) -> PathBuf {
        self.dir.join(&model.file_name)
    }

    fn part_path(&self, model: &ModelFile) -> PathBuf {
        self.dir.join(format!("{}.part", model.file_name))
    }

    pub fn state(&self, model: &ModelFile) -> ModelState {
        if self.path(model).is_file() {
            return ModelState::Ready;
        }
        match fs::metadata(self.part_path(model)) {
            Ok(meta) if meta.len() > 0 => ModelState::Partial { downloaded: meta.len() },
            _ => ModelState::Missing,
        }
    }

    /// Deletes the model and any partial download of it.
    pub fn delete(&self, model: &ModelFile) -> io::Result<()> {
        for path in [self.path(model), self.part_path(model)] {
            match fs::remove_file(&path) {
                Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        Ok(())
    }

    /// Downloads the model, resuming a partial download, and keeps it only if its SHA-256 matches. `progress`
    /// hears the bytes on disk after every piece. Setting `cancel` stops it after the current piece, keeping
    /// what has arrived; so does a network error.
    pub async fn download(
        &self,
        model: &ModelFile,
        fetcher: &dyn Fetcher,
        cancel: &AtomicBool,
        progress: &(dyn Fn(u64) + Sync),
    ) -> Result<(), DownloadError> {
        tokio::fs::create_dir_all(&self.dir).await?;
        let part = self.part_path(model);
        let mut done = tokio::fs::metadata(&part).await.map_or(0, |m| m.len());
        if done < model.size {
            let mut body = fetcher.fetch(&model.url, done).await.map_err(DownloadError::Network)?;
            if body.start() != done {
                // The server sent the file from the start: begin again.
                done = 0;
            }
            let mut file = tokio::fs::OpenOptions::new().create(true).append(true).open(&part).await?;
            file.set_len(done).await?;
            let result = loop {
                if cancel.load(Ordering::SeqCst) {
                    break Err(DownloadError::Cancelled);
                }
                match body.next().await {
                    Ok(Some(piece)) => {
                        file.write_all(&piece).await?;
                        done += piece.len() as u64;
                        progress(done);
                    }
                    Ok(None) => break Ok(()),
                    Err(e) => break Err(DownloadError::Network(e)),
                }
            };
            file.flush().await?;
            result?;
        }

        let check = part.clone();
        let sha256 = tokio::task::spawn_blocking(move || sha256_of(&check)).await.map_err(|e| DownloadError::Io(e.to_string()))??;
        if sha256 != model.sha256 {
            let _ = tokio::fs::remove_file(&part).await;
            return Err(DownloadError::Checksum);
        }
        tokio::fs::rename(&part, self.path(model)).await?;
        Ok(())
    }
}

fn sha256_of(path: &std::path::Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Downloads over HTTPS with reqwest.
pub struct HttpFetcher {
    client: reqwest::Client,
}

impl Default for HttpFetcher {
    fn default() -> Self {
        // No overall timeout: a model takes minutes. A stalled connection still fails on the read timeout.
        let client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(15))
            .read_timeout(std::time::Duration::from_secs(60))
            .build()
            .expect("reqwest client");
        Self { client }
    }
}

struct HttpBody {
    response: reqwest::Response,
    start: u64,
}

#[async_trait]
impl Fetcher for HttpFetcher {
    async fn fetch(&self, url: &str, offset: u64) -> Result<Box<dyn Body>, String> {
        let mut request = self.client.get(url);
        if offset > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={offset}-"));
        }
        let response = request.send().await.map_err(|e| format!("could not reach {url}: {e}"))?;
        let start = match response.status().as_u16() {
            206 => offset,
            200 => 0,
            status => return Err(format!("{url} returned {status}")),
        };
        Ok(Box::new(HttpBody { response, start }))
    }
}

#[async_trait]
impl Body for HttpBody {
    fn start(&self) -> u64 {
        self.start
    }

    async fn next(&mut self) -> Result<Option<Vec<u8>>, String> {
        self.response.chunk().await.map(|piece| piece.map(|b| b.to_vec())).map_err(|e| e.to_string())
    }
}
