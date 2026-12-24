//! Which sound card to play through. The musician's choice is used while it is
//! plugged in, and the system's default otherwise.
use anyhow::{Context, Result};
use cpal::{
    FromSample, SizedSample,
    traits::{DeviceTrait, HostTrait},
};
use std::sync::{Mutex, PoisonError};

/// Buffer sizes to choose from, in frames.
pub const BUFFERS: [u32; 7] = [64, 128, 256, 512, 1024, 2048, 4096];

/// How to play. Anything left out follows the system.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub name: Option<String>,
    pub rate: Option<u32>,
    pub buffer: Option<u32>,
    /// Which two outputs carry the mix, counted in pairs from 0.
    pub pair: u16,
}
static OUTPUT: Mutex<Choice> = Mutex::new(Choice {
    name: None,
    rate: None,
    buffer: None,
    pair: 0,
});
pub fn play_through(choice: Choice) {
    *OUTPUT.lock().unwrap_or_else(PoisonError::into_inner) = choice;
}

/// The system's own way to reach sound devices.
pub(super) fn system() -> cpal::Host {
    // cpal shares one COM object between threads. Windows can free it when the
    // thread that asked first ends, so keep COM running as long as Vibe does.
    #[cfg(windows)]
    {
        static KEEP: std::sync::Once = std::sync::Once::new();
        KEEP.call_once(|| {
            let mut cookie = std::ptr::null_mut();
            // SAFETY: Windows writes one cookie, which is never given back.
            unsafe { windows_sys::Win32::System::Com::CoIncrementMTAUsage(&mut cookie) };
        });
    }
    cpal::default_host()
}
/// Every way this build reaches sound devices, and what to put before the names
/// of its devices. The system's own comes first.
fn hosts() -> Vec<(&'static str, cpal::Host)> {
    #[allow(unused_mut)]
    let mut hosts = vec![("", system())];
    #[cfg(all(windows, feature = "asio"))]
    if let Ok(host) = cpal::host_from_id(cpal::HostId::Asio) {
        hosts.push(("ASIO · ", host));
    }
    hosts
}
fn devices(input: bool) -> Vec<(String, cpal::Device)> {
    let mut found = vec![];
    for (prefix, host) in hosts() {
        let list = if input {
            host.input_devices()
        } else {
            host.output_devices()
        };
        for d in list.into_iter().flatten() {
            if let Ok(name) = d.name() {
                found.push((format!("{prefix}{name}"), d));
            }
        }
    }
    found
}
/// Microphones and interfaces by name, the system's own choice first.
pub fn inputs() -> Vec<(String, cpal::Device)> {
    let first = system().default_input_device();
    let first = first.and_then(|d| d.name().ok());
    let mut list = devices(true);
    list.sort_by_key(|(name, _)| Some(name) != first.as_ref());
    list
}

/// An output with everything needed to start a stream on it.
pub(super) struct Opened {
    pub device: cpal::Device,
    pub format: cpal::SampleFormat,
    pub config: cpal::StreamConfig,
    pub pair: usize,
}
pub(super) fn output() -> Result<Opened> {
    let choice = OUTPUT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let named = choice.name.as_ref().and_then(|name| {
        let mut list = devices(false).into_iter();
        list.find(|(n, _)| n == name).map(|(_, d)| d)
    });
    let device = named
        .or_else(|| system().default_output_device())
        .context("No audio output found")?;
    let usual = device.default_output_config()?;
    let rate = choice.rate.filter(|r| rates(&device).contains(r));
    let mut config = usual.config();
    if let Some(rate) = rate {
        config.sample_rate = cpal::SampleRate(rate);
    }
    if let Some(frames) = choice.buffer {
        let frames = match usual.buffer_size() {
            cpal::SupportedBufferSize::Range { min, max } if min < max => frames.clamp(*min, *max),
            _ => frames,
        };
        config.buffer_size = cpal::BufferSize::Fixed(frames);
    }
    Ok(Opened {
        device,
        format: usual.sample_format(),
        // A pair that is gone falls back to the first.
        pair: usize::from(choice.pair)
            .checked_mul(2)
            .filter(|first| first + 1 < usize::from(config.channels))
            .unwrap_or(0),
        config,
    })
}
/// Rates the device plays in its usual format.
fn rates(device: &cpal::Device) -> Vec<u32> {
    let Ok(usual) = device.default_output_config() else {
        return vec![];
    };
    let ranges: Vec<_> = device
        .supported_output_configs()
        .into_iter()
        .flatten()
        .filter(|c| c.channels() == usual.channels() && c.sample_format() == usual.sample_format())
        .map(|c| c.min_sample_rate().0..=c.max_sample_rate().0)
        .collect();
    let mut rates: Vec<_> = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000]
        .into_iter()
        .filter(|r| ranges.iter().any(|range| range.contains(r)))
        .collect();
    if !rates.contains(&usual.sample_rate().0) {
        rates.push(usual.sample_rate().0);
        rates.sort_unstable();
    }
    rates
}
/// Writes one frame of the mix to the outputs that carry it.
pub(super) fn place<T: SizedSample + FromSample<f32>>(out: &mut [T], mix: [f32; 2], first: usize) {
    if let [only] = out {
        *only = T::from_sample((mix[0] + mix[1]) * 0.5);
        return;
    }
    for (i, s) in out.iter_mut().enumerate() {
        *s = T::from_sample(match i.checked_sub(first) {
            Some(k @ 0..2) => mix[k],
            _ => 0.,
        });
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Port {
    pub name: String,
    pub rate: u32,
    pub channels: u16,
    /// Rates to choose from.
    pub rates: Vec<u32>,
}
/// Everything connected now. The system's own choice comes first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ports {
    pub outputs: Vec<Port>,
    pub inputs: Vec<Port>,
}
/// Asks the system, which can take a moment.
pub fn ports() -> Ports {
    let port = |name: String, config: cpal::SupportedStreamConfig, rates| Port {
        name,
        rate: config.sample_rate().0,
        channels: config.channels(),
        rates,
    };
    let first = system().default_output_device();
    let first = first.and_then(|d| d.name().ok());
    let mut outputs: Vec<_> = devices(false)
        .into_iter()
        .filter_map(|(name, d)| Some(port(name, d.default_output_config().ok()?, rates(&d))))
        .collect();
    outputs.sort_by_key(|p| Some(&p.name) != first.as_ref());
    let inputs = inputs()
        .into_iter()
        .filter_map(|(name, d)| Some(port(name, d.default_input_config().ok()?, vec![])))
        .collect();
    Ports { outputs, inputs }
}

#[test]
fn the_mix_goes_to_the_chosen_pair_and_nowhere_else() {
    let mut out = [9_f32; 6];
    place(&mut out, [0.25, -0.5], 2);
    assert_eq!(out, [0., 0., 0.25, -0.5, 0., 0.]);
    let mut mono = [0_f32];
    place(&mut mono, [0.5, 0.25], 0);
    assert_eq!(mono, [0.375]);
}
#[test]
#[ignore = "lists this computer's sound devices"]
fn live_ports() {
    println!("{:#?}", ports());
}
