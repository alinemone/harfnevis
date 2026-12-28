//! The computer's microphone, as 100 ms pieces of mono 16 kHz audio.

use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use harfnevis::RATE;
use harfnevis::resample::Resampler;
use harfnevis::server::Capture;

const PIECE: usize = RATE as usize / 10;

fn stream<T>(device: &cpal::Device, config: cpal::StreamConfig, out: Sender<Vec<f32>>) -> Result<cpal::Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels).max(1);
    let mut resampler = Resampler::new(config.sample_rate);
    let mut buf: Vec<f32> = Vec::with_capacity(PIECE * 2);
    let stream = device.build_input_stream(
        config,
        move |data: &[T], _: &_| {
            let mono: Vec<f32> = data.chunks_exact(channels).map(|f| f.iter().map(|s| f32::from_sample_(*s)).sum::<f32>() / channels as f32).collect();
            buf.extend(resampler.push(&mono));
            while buf.len() >= PIECE {
                // Fails only when nobody listens any more; the stream is closed right after.
                let _ = out.send(buf.drain(..PIECE).collect());
            }
        },
        |e| eprintln!("microphone: {e}"),
        None,
    )?;
    stream.play()?;
    Ok(stream)
}

fn open_default(out: Sender<Vec<f32>>) -> Result<cpal::Stream> {
    let device = cpal::default_host().default_input_device().context("no microphone was found")?;
    let supported = device.default_input_config().map_err(|e| anyhow!("the microphone cannot be used: {e}"))?;
    let config = supported.config();
    match supported.sample_format() {
        SampleFormat::F32 => stream::<f32>(&device, config, out),
        SampleFormat::I16 => stream::<i16>(&device, config, out),
        SampleFormat::U16 => stream::<u16>(&device, config, out),
        SampleFormat::I32 => stream::<i32>(&device, config, out),
        SampleFormat::U8 => stream::<u8>(&device, config, out),
        other => bail!("the microphone's sample format {other} is not supported"),
    }
    .context("the microphone cannot be opened")
}

/// For tests: a recording instead of the microphone, four times as fast, then silence until stopped.
#[cfg(debug_assertions)]
fn open_file(path: &std::path::Path) -> Result<Capture> {
    let mut pcm = harfnevis::audio::AudioReader::open_path(path)?.collect::<Result<Vec<_>>>()?.concat();
    pcm.resize(pcm.len().next_multiple_of(PIECE), 0.0);
    let (audio, chunks) = channel();
    let (stop, stopped) = channel::<()>();
    std::thread::spawn(move || {
        for piece in pcm.chunks(PIECE).map(<[f32]>::to_vec).chain(std::iter::repeat_with(|| vec![0.0; PIECE])) {
            let waited = stopped.recv_timeout(Duration::from_millis(25));
            if waited != Err(std::sync::mpsc::RecvTimeoutError::Timeout) || audio.send(piece).is_err() {
                return;
            }
        }
    });
    Ok(Capture { chunks, stop: Box::new(move || drop(stop)) })
}

/// Starts listening. The audio ends after `stop` is called (or dropped).
pub fn open() -> Result<Capture> {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("HARFNEVIS_MIC_FILE") {
        return open_file(path.as_ref());
    }
    let (audio, chunks) = channel();
    let (ready, opened) = channel();
    let (stop, stopped) = channel::<()>();
    // A stream must stay on the thread that made it, on some systems.
    std::thread::Builder::new().name("microphone".into()).spawn(move || match open_default(audio) {
        Ok(stream) => {
            let _ = ready.send(Ok(()));
            let _ = stopped.recv();
            drop(stream);
        }
        Err(e) => {
            let _ = ready.send(Err(e));
        }
    })?;
    opened.recv_timeout(Duration::from_secs(10)).context("the microphone does not answer")??;
    Ok(Capture { chunks, stop: Box::new(move || drop(stop)) })
}
