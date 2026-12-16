//! Audio file inspection with `symphonia`.
//!
//! Playback decoding is done by `rodio` (which itself uses symphonia); this
//! module only *probes* files at import time to validate them and extract
//! duration / codec information without decoding the audio samples.

use std::fs::File;
use std::path::Path;

use symphonia::core::codecs::CODEC_TYPE_NULL;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use thiserror::Error;

use crate::model::AudioMeta;

#[derive(Debug, Error)]
pub enum ProbeError {
    #[error("não foi possível abrir o arquivo: {0}")]
    Io(#[from] std::io::Error),
    #[error("formato não suportado ou arquivo corrompido")]
    Unsupported,
    #[error("o arquivo não contém uma faixa de áudio")]
    NoAudioTrack,
}

/// Reads container/codec headers and returns the file's metadata.
///
/// When the container does not declare the number of frames (e.g. MP3
/// without a Xing/VBRI header) the duration is computed by walking the
/// packets, which only parses frame headers and is still fast.
pub fn probe(path: &Path) -> Result<AudioMeta, ProbeError> {
    let file = File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| match e {
            SymError::IoError(io) => ProbeError::Io(io),
            _ => ProbeError::Unsupported,
        })?;
    let mut format = probed.format;

    let track = format
        .default_track()
        .filter(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .or_else(|| {
            format
                .tracks()
                .iter()
                .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        })
        .ok_or(ProbeError::NoAudioTrack)?;

    let params = track.codec_params.clone();
    let track_id = track.id;

    // The decoder registry knows whether we can actually play this codec.
    let codec_name = symphonia::default::get_codecs()
        .get_codec(params.codec)
        .map(|d| d.short_name.to_ascii_uppercase())
        .ok_or(ProbeError::Unsupported)?;

    let sample_rate = params.sample_rate;
    let channels = params.channels.map(|c| c.count() as u16);

    let frames = match params.n_frames {
        Some(n) => Some(n),
        None => {
            // Sum packet durations (no decoding involved).
            let mut total: u64 = 0;
            loop {
                match format.next_packet() {
                    Ok(p) if p.track_id() == track_id => total += p.dur,
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            (total > 0).then_some(total)
        }
    };

    let duration_ms = match (frames, params.time_base, sample_rate) {
        (Some(n), Some(tb), _) => {
            let t = tb.calc_time(n);
            Some(t.seconds * 1000 + (t.frac * 1000.0) as u64)
        }
        (Some(n), None, Some(sr)) if sr > 0 => Some(n * 1000 / sr as u64),
        _ => None,
    };

    Ok(AudioMeta {
        duration_ms,
        format: display_format(path, &codec_name),
        sample_rate,
        channels,
    })
}

/// Friendly format label: container extension when meaningful, else codec.
fn display_format(path: &Path, codec: &str) -> String {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_uppercase())
        .unwrap_or_default();
    match ext.as_str() {
        "M4A" | "MP4" => format!("M4A ({codec})"),
        "OGG" | "OGA" => format!("OGG ({codec})"),
        "WAV" | "WAVE" => "WAV".to_owned(),
        "" => codec.to_owned(),
        _ => ext,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Writes a 16-bit PCM WAV file with a sine wave. Used by several tests.
    pub fn write_test_wav(path: &Path, sample_rate: u32, channels: u16, seconds: f32) {
        let frames = (sample_rate as f32 * seconds) as u32;
        let data_len = frames * channels as u32 * 2;
        let mut b = Vec::with_capacity(44 + data_len as usize);
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data_len).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes()); // PCM
        b.extend_from_slice(&channels.to_le_bytes());
        b.extend_from_slice(&sample_rate.to_le_bytes());
        b.extend_from_slice(&(sample_rate * channels as u32 * 2).to_le_bytes());
        b.extend_from_slice(&(channels * 2).to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..frames {
            let v = ((i as f32 * 440.0 * std::f32::consts::TAU / sample_rate as f32).sin() * 8000.0)
                as i16;
            for _ in 0..channels {
                b.extend_from_slice(&v.to_le_bytes());
            }
        }
        std::fs::write(path, b).unwrap();
    }

    #[test]
    fn probes_wav_duration_and_format() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("tone.wav");
        write_test_wav(&p, 44_100, 2, 1.5);
        let meta = probe(&p).unwrap();
        assert_eq!(meta.format, "WAV");
        assert_eq!(meta.sample_rate, Some(44_100));
        assert_eq!(meta.channels, Some(2));
        let d = meta.duration_ms.unwrap();
        assert!((1490..=1510).contains(&d), "duration {d}");
    }

    #[test]
    fn rejects_garbage() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("fake.mp3");
        std::fs::write(&p, vec![0x42u8; 4096]).unwrap();
        assert!(probe(&p).is_err());
    }

    #[test]
    fn missing_file_is_io_error() {
        assert!(matches!(
            probe(Path::new("definitely/not/here.wav")),
            Err(ProbeError::Io(_))
        ));
    }
}
