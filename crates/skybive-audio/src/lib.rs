//! Microphone capture, PCM WAV encoding, and Windows audio playback for SkyBive voice features.

use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use std::sync::{Arc, Mutex};

/// Captures are capped at one minute so an unattended microphone cannot grow memory without bound.
const MAX_CAPTURE_SECONDS: usize = 60;

/// Encode mono floating-point samples in `[-1, 1]` as a 16-bit PCM RIFF/WAVE buffer.
pub fn encode_wav_pcm16(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes()); // byte rate
    wav.extend_from_slice(&2u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
        wav.extend_from_slice(&value.to_le_bytes());
    }
    wav
}

/// An active default-microphone recording. Dropping the recorder stops capture.
pub struct Recorder {
    _stream: Option<cpal::Stream>,
    samples: Arc<Mutex<Vec<f32>>>,
    sample_rate: u32,
    channels: u16,
}

impl Recorder {
    pub fn start() -> Result<Self> {
        let host = cpal::default_host();
        let device = host.default_input_device()
            .ok_or_else(|| anyhow!("No microphone input device is available"))?;
        let supported = device.default_input_config()
            .map_err(|error| anyhow!("Could not read the default microphone format: {error}"))?;
        let sample_rate = supported.sample_rate().0;
        let channels = supported.channels();
        let samples = Arc::new(Mutex::new(Vec::new()));
        let limit = sample_rate as usize * channels as usize * MAX_CAPTURE_SECONDS;
        let config: cpal::StreamConfig = supported.clone().into();
        let stream = match supported.sample_format() {
            cpal::SampleFormat::F32 => build_stream::<f32>(&device, &config, samples.clone(), limit)?,
            cpal::SampleFormat::I16 => build_stream::<i16>(&device, &config, samples.clone(), limit)?,
            cpal::SampleFormat::U16 => build_stream::<u16>(&device, &config, samples.clone(), limit)?,
            cpal::SampleFormat::I32 => build_stream::<i32>(&device, &config, samples.clone(), limit)?,
            cpal::SampleFormat::I8 => build_stream::<i8>(&device, &config, samples.clone(), limit)?,
            other => return Err(anyhow!("Unsupported microphone sample format: {other}")),
        };
        stream.play().map_err(|error| anyhow!("Could not start microphone capture: {error}"))?;
        Ok(Self { _stream: Some(stream), samples, sample_rate, channels })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Stop capture and return a mono 16-bit PCM WAV recording.
    pub fn stop(mut self) -> Result<Vec<u8>> {
        drop(self._stream.take());
        let samples = self.samples.lock().map_err(|_| anyhow!("Microphone buffer was unavailable"))?;
        if samples.is_empty() {
            return Err(anyhow!("No audio was captured from the microphone"));
        }
        let channels = self.channels.max(1) as usize;
        let mono: Vec<f32> = samples.chunks(channels)
            .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
            .collect();
        Ok(encode_wav_pcm16(&mono, self.sample_rate))
    }
}

fn build_stream<T>(device: &cpal::Device, config: &cpal::StreamConfig, samples: Arc<Mutex<Vec<f32>>>, limit: usize) -> Result<cpal::Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let error_callback = |error| eprintln!("SkyBive microphone warning: {error}");
    device.build_input_stream(
        config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            if let Ok(mut buffer) = samples.lock() {
                let remaining = limit.saturating_sub(buffer.len());
                buffer.extend(data.iter().take(remaining).map(|sample| sample.to_sample::<f32>()));
            }
        },
        error_callback,
        None,
    ).map_err(|error| anyhow!("Could not open the microphone stream: {error}"))
}

#[cfg(windows)]
static PLAYBACK_BUFFER: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// Play PCM WAV audio asynchronously. A new call replaces the previous sound.
#[cfg(windows)]
pub fn play_wav(wav: Vec<u8>) -> Result<()> {
    if wav.is_empty() {
        return Err(anyhow!("Audio buffer is empty"));
    }
    let mut buffer = PLAYBACK_BUFFER.lock().map_err(|_| anyhow!("Audio playback buffer was unavailable"))?;
    *buffer = wav;
    let played = unsafe { play_sound_w_native(buffer.as_ptr().cast(), std::ptr::null_mut(), SND_MEMORY | SND_ASYNC | SND_NODEFAULT) };
    if played == 0 {
        return Err(anyhow!("Windows could not play the synthesized audio"));
    }
    Ok(())
}

#[cfg(windows)]
pub fn stop_playback() {
    if let Ok(mut buffer) = PLAYBACK_BUFFER.lock() {
        unsafe { play_sound_w_native(std::ptr::null(), std::ptr::null_mut(), 0) };
        buffer.clear();
    }
}

#[cfg(not(windows))]
pub fn play_wav(_wav: Vec<u8>) -> Result<()> {
    Err(anyhow!("Audio playback is currently available only on Windows"))
}

#[cfg(not(windows))]
pub fn stop_playback() {}

#[cfg(windows)]
const SND_ASYNC: u32 = 0x0001;
#[cfg(windows)]
const SND_NODEFAULT: u32 = 0x0002;
#[cfg(windows)]
const SND_MEMORY: u32 = 0x0004;

#[cfg(windows)]
#[link(name = "winmm")]
unsafe extern "system" {
    #[link_name = "PlaySoundW"]
    fn play_sound_w_native(sound: *const std::ffi::c_void, module: *mut std::ffi::c_void, flags: u32) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_encoder_writes_a_valid_pcm_header_and_samples() {
        let wav = encode_wav_pcm16(&[0.0, 1.0, -1.0, 2.0], 16_000);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(wav.len(), 44 + 8);
        assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()), 44);
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 8);
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16_000);
        assert_eq!(i16::from_le_bytes(wav[44..46].try_into().unwrap()), 0);
        assert_eq!(i16::from_le_bytes(wav[46..48].try_into().unwrap()), i16::MAX);
        assert_eq!(i16::from_le_bytes(wav[48..50].try_into().unwrap()), -i16::MAX);
        assert_eq!(i16::from_le_bytes(wav[50..52].try_into().unwrap()), i16::MAX);
    }

    #[test]
    fn empty_playback_is_rejected_before_touching_the_audio_device() {
        #[cfg(windows)]
        assert!(play_wav(Vec::new()).is_err());
    }
}
