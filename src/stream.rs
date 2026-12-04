use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::process::{Child, ChildStdout, Command};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio::time::{Instant, timeout, timeout_at};
use tokio_stream::{StreamExt, wrappers::ReceiverStream};
use tokio_util::io::ReaderStream;
use tokio_util::sync::CancellationToken;
use tokio_util::task::{AbortOnDropHandle, TaskTracker};
use url::Url;

const STARTUP_TIMEOUT: Duration = Duration::from_secs(8);
const READ_TIMEOUT: Duration = Duration::from_secs(10);
const TS_PACKET_SIZE: usize = 188;
const AUDIO_SAMPLE_SIZE: usize = 128 * 1024;

#[derive(Clone)]
pub struct Tuner {
    ffmpeg: Arc<str>,
    ffprobe: Arc<Path>,
    upstream: reqwest::Client,
    slots: Arc<Semaphore>,
    test_slot: Arc<Semaphore>,
    shutdown: CancellationToken,
    tasks: TaskTracker,
}

struct PreparedStream {
    input: Input,
    first: Bytes,
    hls: bool,
    provider_status: Option<u16>,
    first_data_ms: u128,
    playback_ready_ms: u128,
    media: Result<MediaProbe, &'static str>,
}

enum OpenError {
    ShuttingDown,
    ConnectTimedOut,
    ConnectFailed(io::Error),
    NoVideoData(String),
    AudioPrepFailed(io::Error),
}

impl Tuner {
    pub fn new(ffmpeg: String, slots: usize) -> crate::Result<Self> {
        let upstream = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .read_timeout(READ_TIMEOUT)
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()?;
        let ffprobe = ffprobe_path(&ffmpeg);
        Ok(Self {
            ffmpeg: ffmpeg.into(),
            ffprobe: ffprobe.into(),
            upstream,
            slots: Arc::new(Semaphore::new(slots)),
            test_slot: Arc::new(Semaphore::new(1)),
            shutdown: CancellationToken::new(),
            tasks: TaskTracker::new(),
        })
    }

    pub fn shutdown(&self) {
        self.shutdown.cancel();
    }

    pub async fn wait(&self) {
        self.tasks.close();
        self.tasks.wait().await;
    }

    pub async fn tune_upstream(&self, url: Url) -> Response {
        let Ok(slot) = self.slots.clone().try_acquire_owned() else {
            return tune_error(StatusCode::SERVICE_UNAVAILABLE, "805", "All tuners in use");
        };
        match self.open_prepared(url).await {
            Ok(prepared) => self.stream_response(prepared.input, prepared.first, slot),
            Err(OpenError::ShuttingDown) => tune_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "806",
                "Tuner is shutting down",
            ),
            Err(OpenError::ConnectTimedOut) => tune_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "807",
                "Upstream tune timed out",
            ),
            Err(OpenError::ConnectFailed(error)) => {
                eprintln!("Could not open upstream stream: {error}");
                tune_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "806",
                    "Upstream tune failed",
                )
            }
            Err(OpenError::NoVideoData(_)) => {
                tune_error(StatusCode::SERVICE_UNAVAILABLE, "807", "No video data")
            }
            Err(OpenError::AudioPrepFailed(_)) => tune_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "806",
                "Could not prepare stream audio",
            ),
        }
    }

    pub async fn test_channel(&self, url: Url) -> Result<ChannelTest, (StatusCode, String)> {
        let _test = self.test_slot.try_acquire().map_err(|_| {
            (
                StatusCode::CONFLICT,
                "Another channel test is running".into(),
            )
        })?;
        let _tuner = self
            .slots
            .try_acquire()
            .map_err(|_| (StatusCode::CONFLICT, "All tuner slots are in use".into()))?;
        let prepared = self.open_prepared(url).await.map_err(|error| match error {
            OpenError::ShuttingDown => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Tuner is shutting down".into(),
            ),
            OpenError::ConnectTimedOut => (
                StatusCode::BAD_GATEWAY,
                "Timed out opening the provider stream".into(),
            ),
            OpenError::ConnectFailed(error) => (
                StatusCode::BAD_GATEWAY,
                format!("Could not open provider stream: {error}"),
            ),
            OpenError::NoVideoData(detail) => (StatusCode::BAD_GATEWAY, detail),
            OpenError::AudioPrepFailed(error) => (
                StatusCode::BAD_GATEWAY,
                format!("Could not prepare playback: {error}"),
            ),
        })?;
        prepared.input.stop().await;
        let (streams, converted_audio_tracks, audio_warning) = match prepared.media {
            Ok(media) => (media.streams, media.incompatible.len(), None),
            Err(warning) => (Vec::new(), 0, Some(warning)),
        };
        Ok(ChannelTest {
            format: if prepared.hls { "HLS" } else { "MPEG-TS" },
            provider_status: prepared.provider_status,
            first_data_ms: prepared.first_data_ms,
            playback_ready_ms: prepared.playback_ready_ms,
            streams,
            converted_audio_tracks,
            audio_warning,
        })
    }

    async fn open_prepared(&self, url: Url) -> Result<PreparedStream, OpenError> {
        let started = Instant::now();
        let mut input = tokio::select! {
            _ = self.shutdown.cancelled() => return Err(OpenError::ShuttingDown),
            result = timeout(STARTUP_TIMEOUT, self.connect(url)) => match result {
                Ok(Ok(input)) => input,
                Ok(Err(error)) => return Err(OpenError::ConnectFailed(error)),
                Err(_) => return Err(OpenError::ConnectTimedOut),
            },
        };
        let hls = matches!(input, Input::Ffmpeg(..));
        let provider_status = match &input {
            Input::Http(response) => Some(response.status().as_u16()),
            _ => None,
        };
        let prefix = tokio::select! {
            _ = self.shutdown.cancelled() => {
                input.stop().await;
                return Err(OpenError::ShuttingDown);
            }
            result = timeout(STARTUP_TIMEOUT, read_transport_start(&mut input)) => match result {
                Ok(Ok(Some(prefix))) => prefix,
                Ok(Ok(None)) => {
                    input.stop().await;
                    return Err(OpenError::NoVideoData("Provider stream ended without valid MPEG-TS data".into()));
                }
                Ok(Err(error)) => {
                    input.stop().await;
                    return Err(OpenError::NoVideoData(format!("Could not read provider stream: {error}")));
                }
                Err(_) => {
                    input.stop().await;
                    return Err(OpenError::NoVideoData("Timed out waiting for transport data".into()));
                }
            }
        };
        let first_data_ms = started.elapsed().as_millis();
        let (input, first, media) = tokio::select! {
            _ = self.shutdown.cancelled() => return Err(OpenError::ShuttingDown),
            result = self.prepare_audio(input, prefix) => result.map_err(OpenError::AudioPrepFailed)?,
        };
        let playback_ready_ms = started.elapsed().as_millis();
        Ok(PreparedStream {
            input,
            first,
            hls,
            provider_status,
            first_data_ms,
            playback_ready_ms,
            media,
        })
    }

    async fn connect(&self, url: Url) -> io::Result<Input> {
        if hls_path(&url) {
            return self.open_hls(&url);
        }
        let response = self
            .upstream
            .get(url)
            .send()
            .await
            .map_err(upstream_error)?;
        if !response.status().is_success() {
            return Err(io::Error::other(format!(
                "HTTP {}",
                response.status().as_u16()
            )));
        }
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next())
            .unwrap_or("")
            .trim();
        if hls_path(response.url())
            || [
                "application/vnd.apple.mpegurl",
                "application/x-mpegurl",
                "audio/mpegurl",
                "audio/x-mpegurl",
            ]
            .iter()
            .any(|mime| content_type.eq_ignore_ascii_case(mime))
        {
            let url = response.url().clone();
            drop(response);
            return self.open_hls(&url);
        }
        Ok(Input::Http(response))
    }

    fn open_hls(&self, url: &Url) -> io::Result<Input> {
        let child = Command::new(self.ffmpeg.as_ref())
            .args([
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-i",
                url.as_str(),
                "-map",
                "0:v?",
                "-map",
                "0:a?",
                "-c",
                "copy",
                "-f",
                "mpegts",
                "pipe:1",
            ])
            .env_remove("FFREPORT")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        Ok(Input::ffmpeg(child))
    }

    fn stream_response(
        &self,
        mut input: Input,
        first: Bytes,
        slot: OwnedSemaphorePermit,
    ) -> Response {
        let (sender, receiver) = mpsc::channel(2);
        let shutdown = self.shutdown.clone();
        self.tasks.spawn(async move {
            let forward = async {
                if sender.send(Ok(first)).await.is_err() {
                    return;
                }
                loop {
                    let chunk = match timeout(READ_TIMEOUT, input.next()).await {
                        Ok(Ok(Some(chunk))) => Ok(chunk),
                        Ok(Ok(None)) => break,
                        Ok(Err(error)) => Err(error),
                        Err(_) => Err(io::Error::new(io::ErrorKind::TimedOut, "Stream stalled")),
                    };
                    let failed = chunk.is_err();
                    if sender.send(chunk).await.is_err() || failed {
                        break;
                    }
                }
            };
            tokio::select! {
                _ = shutdown.cancelled() => {},
                _ = sender.closed() => {},
                _ = forward => {},
            }
            input.stop().await;
            drop(slot);
        });

        transport_stream(Body::from_stream(ReceiverStream::<io::Result<Bytes>>::new(
            receiver,
        )))
    }

    async fn prepare_audio(
        &self,
        mut input: Input,
        first: Bytes,
    ) -> io::Result<(Input, Bytes, Result<MediaProbe, &'static str>)> {
        let sample = if first.len() >= AUDIO_SAMPLE_SIZE {
            first
        } else {
            let mut sample = first.to_vec();
            let deadline = Instant::now() + Duration::from_millis(800);
            while sample.len() < AUDIO_SAMPLE_SIZE {
                match timeout_at(deadline, input.next()).await {
                    Ok(Ok(Some(chunk))) => sample.extend_from_slice(&chunk),
                    _ => break,
                }
            }
            Bytes::from(sample)
        };
        let media = probe_media(
            &self.ffprobe,
            &sample[..sample.len().min(AUDIO_SAMPLE_SIZE)],
        )
        .await;
        let Ok(probe) = &media else {
            return Ok((input, sample, media));
        };
        if probe.incompatible.is_empty() {
            return Ok((input, sample, media));
        }

        let mut command = Command::new(self.ffmpeg.as_ref());
        command.args([
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "mpegts",
            "-i",
            "pipe:0",
            "-map",
            "0:v?",
            "-map",
            "0:a?",
            "-c",
            "copy",
        ]);
        for index in &probe.incompatible {
            command.arg(format!("-c:a:{index}")).arg("ac3");
        }
        let mut child = command
            .args(["-f", "mpegts", "pipe:1"])
            .env_remove("FFREPORT")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let mut stdin = child.stdin.take().expect("FFmpeg stdin is piped");
        let feed = self.tasks.spawn(async move {
            if stdin.write_all(&sample).await.is_ok() {
                while let Ok(Ok(Some(chunk))) = timeout(READ_TIMEOUT, input.next()).await {
                    if stdin.write_all(&chunk).await.is_err() {
                        break;
                    }
                }
            }
            drop(stdin);
            input.stop().await;
        });
        let mut output = Input::ffmpeg_with_feed(child, Some(AbortOnDropHandle::new(feed)));
        let prefix = timeout(STARTUP_TIMEOUT, read_transport_start(&mut output))
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "Audio conversion timed out"))??
            .ok_or_else(|| io::Error::other("Audio conversion produced no video data"))?;
        Ok((output, prefix, media))
    }
}

fn hls_path(url: &Url) -> bool {
    url.path()
        .rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("m3u8"))
}

fn ffprobe_path(ffmpeg: &str) -> PathBuf {
    match Path::new(ffmpeg).parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join("ffprobe"),
        _ => PathBuf::from("ffprobe"),
    }
}

#[derive(Serialize)]
pub struct ChannelTest {
    format: &'static str,
    provider_status: Option<u16>,
    first_data_ms: u128,
    playback_ready_ms: u128,
    streams: Vec<ProbeStream>,
    converted_audio_tracks: usize,
    audio_warning: Option<&'static str>,
}

#[derive(Deserialize, Serialize)]
struct ProbeStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
}

#[derive(Deserialize)]
struct MediaProbe {
    #[serde(default)]
    streams: Vec<ProbeStream>,
    #[serde(skip)]
    incompatible: Vec<usize>,
}

async fn probe_media(ffprobe: &Path, sample: &[u8]) -> Result<MediaProbe, &'static str> {
    let probe = async {
        let mut child = Command::new(ffprobe)
            .args([
                "-v",
                "error",
                "-f",
                "mpegts",
                "-show_entries",
                "stream=codec_type,codec_name",
                "-of",
                "json",
                "pipe:0",
            ])
            .env_remove("FFREPORT")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let mut stdin = child.stdin.take().expect("ffprobe stdin is piped");
        let (_, result) = tokio::join!(
            async move { stdin.write_all(sample).await },
            child.wait_with_output()
        );
        result
    };
    let output = timeout(Duration::from_secs(2), probe)
        .await
        .map_err(|_| "ffprobe timed out")?
        .map_err(|_| "Could not run ffprobe")?;
    if !output.status.success() {
        return Err("ffprobe could not read the transport sample");
    }
    let mut data: MediaProbe = serde_json::from_slice(&output.stdout)
        .map_err(|_| "ffprobe returned unreadable stream information")?;
    if data.streams.is_empty() {
        return Err("ffprobe detected no streams in the transport sample");
    }
    if data
        .streams
        .iter()
        .any(|stream| stream.codec_type.as_deref() == Some("audio") && stream.codec_name.is_none())
    {
        return Err("ffprobe could not identify an audio codec");
    }
    data.incompatible = data
        .streams
        .iter()
        .filter(|stream| stream.codec_type.as_deref() == Some("audio"))
        .enumerate()
        .filter_map(|(index, stream)| match stream.codec_name.as_deref() {
            None | Some("aac" | "ac3") => None,
            Some(_) => Some(index),
        })
        .collect();
    Ok(data)
}

enum Input {
    Http(reqwest::Response),
    Ffmpeg(
        ReaderStream<ChildStdout>,
        Child,
        Option<AbortOnDropHandle<()>>,
    ),
}

impl Input {
    fn ffmpeg(child: Child) -> Self {
        Self::ffmpeg_with_feed(child, None)
    }

    fn ffmpeg_with_feed(mut child: Child, feed: Option<AbortOnDropHandle<()>>) -> Self {
        let stdout = child.stdout.take().expect("FFmpeg stdout is piped");
        Self::Ffmpeg(ReaderStream::with_capacity(stdout, 16 * 1024), child, feed)
    }

    async fn next(&mut self) -> io::Result<Option<Bytes>> {
        match self {
            Self::Http(response) => response.chunk().await.map_err(upstream_error),
            Self::Ffmpeg(stream, _, _) => stream.next().await.transpose(),
        }
    }

    async fn stop(self) {
        if let Self::Ffmpeg(_, mut child, feed) = self {
            drop(feed);
            let _ = child.kill().await;
        }
    }
}

fn upstream_error(error: reqwest::Error) -> io::Error {
    if error.is_timeout() {
        io::Error::new(io::ErrorKind::TimedOut, "Upstream connection timed out")
    } else {
        io::Error::other("Upstream connection failed")
    }
}

async fn read_transport_start(input: &mut Input) -> io::Result<Option<Bytes>> {
    let Some(first) = input.next().await? else {
        return Ok(None);
    };
    let bytes = if first.len() >= TS_PACKET_SIZE * 2 {
        first
    } else {
        let mut buffered = first.to_vec();
        while buffered.len() < TS_PACKET_SIZE * 2 {
            let Some(chunk) = input.next().await? else {
                return Ok(None);
            };
            buffered.extend_from_slice(&chunk);
        }
        buffered.into()
    };
    Ok(transport_offset(&bytes).map(|offset| bytes.slice(offset..)))
}

fn transport_offset(bytes: &[u8]) -> Option<usize> {
    (0..TS_PACKET_SIZE).find(|&offset| {
        bytes.get(offset) == Some(&0x47) && bytes.get(offset + TS_PACKET_SIZE) == Some(&0x47)
    })
}

pub fn transport_stream(body: Body) -> Response {
    ([(header::CONTENT_TYPE, "video/mp2t")], body).into_response()
}

pub fn tune_error(status: StatusCode, error_code: &'static str, message: &'static str) -> Response {
    (status, [("x-hdhomerun-error", error_code)], message).into_response()
}

#[cfg(test)]
#[path = "tests/stream.rs"]
mod tests;
