//! Bounded host-side conversion. Data stays in memory; no shell is invoked.
use std::{process::Stdio, time::Duration};
use thiserror::Error;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};

const INPUT_LIMIT: usize = 20 * 1024 * 1024;
const WAV_LIMIT: usize = 60 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum AudioError {
    #[error("required audio program is unavailable")]
    Unavailable,
    #[error("audio input or output is invalid")]
    Invalid,
    #[error("audio processing failed")]
    Failed,
}

pub async fn process(
    executable: &str,
    args: &[&str],
    data: Vec<u8>,
    limit: usize,
    timeout: Duration,
) -> Result<Vec<u8>, AudioError> {
    let mut child = Command::new(executable)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| AudioError::Unavailable)?;
    let mut stdin = child.stdin.take().ok_or(AudioError::Failed)?;
    let mut stdout = child.stdout.take().ok_or(AudioError::Failed)?;
    let result = tokio::time::timeout(timeout, async {
        let feed = async {
            stdin
                .write_all(&data)
                .await
                .map_err(|_| AudioError::Failed)?;
            drop(stdin);
            Ok::<(), AudioError>(())
        };
        let receive = async {
            let mut output = Vec::new();
            let mut chunk = [0u8; 65536];
            loop {
                let count = stdout
                    .read(&mut chunk)
                    .await
                    .map_err(|_| AudioError::Failed)?;
                if count == 0 {
                    break;
                }
                if count > limit.saturating_sub(output.len()) {
                    return Err(AudioError::Invalid);
                }
                output.extend_from_slice(&chunk[..count]);
            }
            Ok::<Vec<u8>, AudioError>(output)
        };
        let (_, output) = tokio::try_join!(feed, receive)?;
        let status = child.wait().await.map_err(|_| AudioError::Failed)?;
        if !status.success() {
            return Err(AudioError::Failed);
        }
        Ok(output)
    })
    .await;
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
    result.map_err(|_| AudioError::Failed)?
}

fn normalize_wav(data: &[u8]) -> Result<Vec<u8>, AudioError> {
    if data.len() < 12 || &data[..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err(AudioError::Invalid);
    }
    let mut offset = 12usize;
    while offset.checked_add(8).is_some_and(|end| end <= data.len()) {
        let size = u32::from_le_bytes(
            data[offset + 4..offset + 8]
                .try_into()
                .map_err(|_| AudioError::Invalid)?,
        ) as usize;
        let start = offset + 8;
        if &data[offset..offset + 4] == b"data" {
            let end = start.saturating_add(size).min(data.len());
            let pcm = &data[start..end];
            if pcm.is_empty() || !pcm.len().is_multiple_of(2) || pcm.len() > WAV_LIMIT - 44 {
                return Err(AudioError::Invalid);
            }
            let size = u32::try_from(pcm.len()).map_err(|_| AudioError::Invalid)?;
            let mut wav = Vec::with_capacity(pcm.len() + 44);
            wav.extend_from_slice(b"RIFF");
            wav.extend_from_slice(&(size + 36).to_le_bytes());
            wav.extend_from_slice(b"WAVEfmt ");
            wav.extend_from_slice(&16u32.to_le_bytes());
            wav.extend_from_slice(&1u16.to_le_bytes());
            wav.extend_from_slice(&1u16.to_le_bytes());
            wav.extend_from_slice(&48000u32.to_le_bytes());
            wav.extend_from_slice(&96000u32.to_le_bytes());
            wav.extend_from_slice(&2u16.to_le_bytes());
            wav.extend_from_slice(&16u16.to_le_bytes());
            wav.extend_from_slice(b"data");
            wav.extend_from_slice(&size.to_le_bytes());
            wav.extend_from_slice(pcm);
            return Ok(wav);
        }
        offset = start
            .checked_add(size)
            .and_then(|n| n.checked_add(size % 2))
            .ok_or(AudioError::Invalid)?;
    }
    Err(AudioError::Invalid)
}

/// Playback length of a PCM WAV in seconds, when the header is valid.
pub fn wav_duration(data: &[u8]) -> Option<f64> {
    let reader = hound::WavReader::new(std::io::Cursor::new(data)).ok()?;
    let spec = reader.spec();
    if spec.sample_rate == 0 {
        return None;
    }
    Some(f64::from(reader.duration()) / f64::from(spec.sample_rate))
}

pub async fn convert(data: Vec<u8>) -> Result<Vec<u8>, AudioError> {
    if data.is_empty() || data.len() > INPUT_LIMIT {
        return Err(AudioError::Invalid);
    }
    let output = process(
        "ffmpeg",
        &[
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            "-protocol_whitelist",
            "pipe",
            "-i",
            "pipe:0",
            "-map",
            "0:a:0",
            "-vn",
            "-t",
            "600",
            "-ac",
            "1",
            "-ar",
            "48000",
            "-c:a",
            "pcm_s16le",
            "-f",
            "wav",
            "pipe:1",
        ],
        data,
        WAV_LIMIT,
        Duration::from_secs(90),
    )
    .await?;
    normalize_wav(&output)
}

pub async fn tts(text: &str) -> Result<Vec<u8>, AudioError> {
    if text.trim().is_empty() || text.chars().count() > 1500 || text.contains('\0') {
        return Err(AudioError::Invalid);
    }
    let output = process(
        "espeak-ng",
        &["--stdout", "-v", "ru", "--stdin"],
        text.as_bytes().to_vec(),
        INPUT_LIMIT,
        Duration::from_secs(30),
    )
    .await?;
    convert(output).await
}

/// Generate the legacy effects at the same sample rate and envelope as Python.
/// Run on a blocking worker when called from an asynchronous handler.
pub fn effect(name: &str, seconds: u32) -> Result<Vec<u8>, AudioError> {
    let notes: &[f64] = match name {
        "yandex" => &[660.0, 880.0],
        "windows" => &[523.0, 659.0, 784.0],
        "cyberpunk" => &[220.0, 440.0, 330.0],
        "portal" => &[880.0, 660.0, 440.0],
        "mario" => &[659.0, 659.0, 523.0, 659.0, 784.0],
        "ringtone" => &[440.0, 660.0],
        "siren" | "ban" | "alarm" => &[880.0, 440.0],
        _ => return Err(AudioError::Invalid),
    };
    if !(1..=30).contains(&seconds) {
        return Err(AudioError::Invalid);
    }
    let mut buffer = std::io::Cursor::new(Vec::new());
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    {
        let mut writer =
            hound::WavWriter::new(&mut buffer, spec).map_err(|_| AudioError::Failed)?;
        for i in 0..seconds * 48000 {
            let t = f64::from(i) / 48000.0;
            let frequency = if name == "siren" {
                700.0 + 400.0 * (t * 8.0).sin()
            } else {
                notes[((t * 5.0) as usize) % notes.len()]
            };
            let within = t % 0.2;
            let envelope = (within * 30.0).min(1.0) * ((0.2 - within) * 30.0).min(1.0);
            let sample =
                (4500.0 * envelope * (2.0 * std::f64::consts::PI * frequency * t).sin()) as i16;
            writer
                .write_sample(sample)
                .map_err(|_| AudioError::Failed)?;
        }
        writer.finalize().map_err(|_| AudioError::Failed)?;
    }
    Ok(buffer.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn subprocess_output_and_timeout_are_bounded() {
        if cfg!(windows) {
            return;
        }
        let result = process(
            "sh",
            &["-c", "printf 12345"],
            vec![],
            4,
            Duration::from_secs(2),
        )
        .await;
        assert!(matches!(result, Err(AudioError::Invalid)));
        let result = process(
            "sh",
            &["-c", "exec sleep 5"],
            vec![],
            64,
            Duration::from_millis(100),
        )
        .await;
        assert!(matches!(result, Err(AudioError::Failed)));
    }

    #[tokio::test]
    async fn converts_pcm_to_finite_wav_when_ffmpeg_is_available() {
        if std::process::Command::new("ffmpeg")
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_err()
        {
            return;
        }
        let mut bytes = std::io::Cursor::new(Vec::new());
        {
            let spec = hound::WavSpec {
                channels: 1,
                sample_rate: 48000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut writer = hound::WavWriter::new(&mut bytes, spec).unwrap();
            for _ in 0..4800 {
                writer.write_sample(1000i16).unwrap();
            }
            writer.finalize().unwrap();
        }
        let wav = convert(bytes.into_inner()).await.unwrap();
        let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).unwrap();
        assert_eq!(reader.spec().sample_rate, 48000);
        assert_eq!(reader.samples::<i16>().count(), 4800);
        assert!(convert(b"not audio".to_vec()).await.is_err());
    }

    #[test]
    fn effects_are_bounded_pcm_with_expected_duration() {
        for name in [
            "yandex",
            "windows",
            "cyberpunk",
            "portal",
            "mario",
            "ringtone",
            "siren",
            "ban",
            "alarm",
        ] {
            let wav = effect(name, 1).unwrap();
            let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).unwrap();
            assert_eq!(reader.spec().sample_rate, 48000);
            assert_eq!(reader.samples::<i16>().count(), 48000);
        }
        assert!(effect("unknown", 1).is_err());
        assert!(effect("siren", 0).is_err());
        assert!(effect("siren", 31).is_err());
    }
}
