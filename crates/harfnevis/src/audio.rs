//! Any common audio or video file -> mono 16 kHz samples, in pure Rust.

use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use opus_decoder::OpusDecoder;
use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;

use crate::RATE;
use crate::resample::Resampler;

/// What the app offers to open. (Also the only types it serves back to a browser.)
pub const EXTENSIONS: &[(&str, &str)] = &[
    ("wav", "audio/wav"),
    ("mp3", "audio/mpeg"),
    ("m4a", "audio/mp4"),
    ("aac", "audio/aac"),
    ("ogg", "audio/ogg"),
    ("oga", "audio/ogg"),
    ("opus", "audio/ogg"),
    ("flac", "audio/flac"),
    ("aiff", "audio/aiff"),
    ("caf", "audio/x-caf"),
    ("mka", "audio/x-matroska"),
    ("webm", "video/webm"),
    ("mp4", "video/mp4"),
    ("m4v", "video/mp4"),
    ("mov", "video/quicktime"),
    ("mkv", "video/x-matroska"),
];

/// The known extension of a file name, in lower case.
pub fn known_extension(name: &str) -> Option<&'static str> {
    let ext = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    EXTENSIONS.iter().find(|(e, _)| *e == ext).map(|(e, _)| *e)
}

/// Where the text of a recording goes: "talk.srt" for "talk.mp3"; "talk.mp3.srt" when the folder has another
/// recording called "talk".
pub fn result_path(recording: &Path, format: &str) -> PathBuf {
    let twin = EXTENSIONS.iter().any(|(e, _)| {
        let other = recording.with_extension(e);
        !recording.extension().is_some_and(|x| x.eq_ignore_ascii_case(e)) && other.exists()
    });
    if twin { recording.with_added_extension(format) } else { recording.with_extension(format) }
}

enum Decoder {
    Opus(Box<OpusDecoder>, Vec<f32>),
    Other(Box<dyn AudioDecoder>, Vec<f32>),
}

/// Iterates over chunks of about a second.
pub struct AudioReader {
    format: Box<dyn FormatReader>,
    track: u32,
    decoder: Decoder,
    resampler: Option<(u32, Resampler)>,
    /// Seconds, when the file says so.
    pub duration: Option<f32>,
    done: bool,
}

impl AudioReader {
    pub fn open_path(path: &Path) -> Result<AudioReader> {
        let file = std::fs::File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
        AudioReader::open(Box::new(file), path.file_name().and_then(|n| n.to_str()).unwrap_or(""))
    }

    pub fn open(source: Box<dyn MediaSource>, name: &str) -> Result<AudioReader> {
        let mut hint = Hint::new();
        if let Some(ext) = known_extension(name) {
            hint.with_extension(ext);
        }
        let stream = MediaSourceStream::new(source, Default::default());
        let format = symphonia::default::get_probe()
            .probe(&hint, stream, FormatOptions::default(), MetadataOptions::default())
            .map_err(|e| anyhow!("not a supported audio or video file ({e})"))?;
        let track = format.first_track_known_codec(TrackType::Audio).ok_or_else(|| anyhow!("the file has no audio track"))?;
        let Some(CodecParameters::Audio(params)) = &track.codec_params else { bail!("the file has no audio track") };
        let decoder = if params.codec == CODEC_ID_OPUS {
            // Opus decodes straight to 16 kHz mono; a packet is at most 120 ms.
            Decoder::Opus(Box::new(OpusDecoder::new(RATE, 1).map_err(|e| anyhow!("opus: {e}"))?), vec![0.0; RATE as usize / 1000 * 120])
        } else {
            let d = symphonia::default::get_codecs()
                .make_audio_decoder(params, &AudioDecoderOptions::default())
                .map_err(|e| anyhow!("the audio codec is not supported ({e})"))?;
            Decoder::Other(d, Vec::new())
        };
        let duration = match (track.num_frames, params.sample_rate) {
            (Some(n), Some(r)) if r > 0 => Some(n as f32 / r as f32),
            _ => None,
        };
        Ok(AudioReader { track: track.id, decoder, resampler: None, duration, done: false, format })
    }

    fn resample(&mut self, rate: u32, mono: &[f32]) -> Vec<f32> {
        let mut out = Vec::new();
        if self.resampler.as_ref().is_none_or(|(r, _)| *r != rate) {
            if let Some((_, old)) = &mut self.resampler {
                out = old.finish();
            }
            self.resampler = Some((rate, Resampler::new(rate)));
        }
        if let Some((_, r)) = &mut self.resampler {
            out.extend(r.push(mono));
        }
        out
    }

    fn read(&mut self) -> Result<Option<Vec<f32>>> {
        let mut out: Vec<f32> = Vec::with_capacity(RATE as usize * 5 / 4);
        while !self.done && out.len() < RATE as usize {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => {
                    self.done = true;
                    break;
                }
                // A recording that was cut off: keep what there is.
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    self.done = true;
                    break;
                }
                Err(e) => return Err(anyhow!("cannot read the file: {e}")),
            };
            if packet.track_id != self.track {
                continue;
            }
            let (rate, mono) = match &mut self.decoder {
                Decoder::Opus(d, buf) => {
                    // One damaged packet does not end the file.
                    if let Ok(n) = d.decode_float(&packet.data, buf, false) {
                        out.extend_from_slice(&buf[..n]);
                    }
                    continue;
                }
                Decoder::Other(d, buf) => match d.decode(&packet) {
                    Ok(audio) => {
                        let (rate, channels) = (audio.spec().rate(), audio.spec().channels().count().max(1));
                        audio.copy_to_vec_interleaved(buf);
                        let mono: Vec<f32> = buf.chunks_exact(channels).map(|f| f.iter().sum::<f32>() / channels as f32).collect();
                        (rate, mono)
                    }
                    Err(SymError::DecodeError(_)) => continue,
                    Err(e) => return Err(anyhow!("cannot decode the audio: {e}")),
                },
            };
            let x = self.resample(rate, &mono);
            out.extend(x);
        }
        if self.done && let Some((_, mut r)) = self.resampler.take() {
            out.extend(r.finish());
        }
        Ok(if out.is_empty() { None } else { Some(out) })
    }
}

impl Iterator for AudioReader {
    type Item = Result<Vec<f32>>;

    fn next(&mut self) -> Option<Self::Item> {
        let r = self.read().transpose();
        if matches!(r, Some(Err(_))) {
            self.done = true;
            self.resampler = None;
        }
        r
    }
}

/// Loudness for a level meter, 0 to 1: speech lies between about -50 and -10 dB.
pub fn level(x: &[f32]) -> f32 {
    let rms = (x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32).sqrt();
    ((20.0 * (rms + 1e-6).log10() + 50.0) / 40.0).clamp(0.0, 1.0)
}

/// Writes 16-bit mono 16 kHz WAV as the audio comes in.
pub struct WavWriter {
    file: BufWriter<std::fs::File>,
    samples: u32,
}

impl WavWriter {
    pub fn create(path: &Path) -> std::io::Result<WavWriter> {
        let mut w = WavWriter { file: BufWriter::new(std::fs::File::create(path)?), samples: 0 };
        w.header()?;
        Ok(w)
    }

    fn header(&mut self) -> std::io::Result<()> {
        let bytes = self.samples * 2;
        let mut h = Vec::with_capacity(44);
        h.extend(b"RIFF");
        h.extend((36 + bytes).to_le_bytes());
        h.extend(b"WAVEfmt ");
        h.extend(16u32.to_le_bytes());
        h.extend(1u16.to_le_bytes()); // PCM
        h.extend(1u16.to_le_bytes()); // mono
        h.extend(RATE.to_le_bytes());
        h.extend((RATE * 2).to_le_bytes());
        h.extend(2u16.to_le_bytes());
        h.extend(16u16.to_le_bytes());
        h.extend(b"data");
        h.extend(bytes.to_le_bytes());
        self.file.write_all(&h)
    }

    pub fn write(&mut self, x: &[f32]) -> std::io::Result<()> {
        for s in x {
            self.file.write_all(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())?;
        }
        self.samples += x.len() as u32;
        Ok(())
    }

    /// Completes the header; returns the length in seconds.
    pub fn finish(mut self) -> std::io::Result<f32> {
        self.file.seek(SeekFrom::Start(0))?;
        self.header()?;
        self.file.flush()?;
        Ok(self.samples as f32 / RATE as f32)
    }
}
