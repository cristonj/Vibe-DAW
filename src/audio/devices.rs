//! Which sound card to play through. The musician's choice is used while it is
//! plugged in, and the system's default otherwise.
use anyhow::{Context, Result};
use cpal::traits::{DeviceTrait, HostTrait};
use std::sync::{Mutex, PoisonError};

static OUTPUT: Mutex<Option<String>> = Mutex::new(None);

/// Chooses an output by name. `None` follows the system.
pub fn play_through(name: Option<String>) {
    *OUTPUT.lock().unwrap_or_else(PoisonError::into_inner) = name;
}
pub(super) fn output() -> Result<cpal::Device> {
    let host = cpal::default_host();
    let name = OUTPUT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    name.and_then(|name| {
        host.output_devices()
            .ok()?
            .find(|d| d.name().is_ok_and(|n| n == name))
    })
    .or_else(|| host.default_output_device())
    .context("No audio output found")
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Port {
    pub name: String,
    pub rate: u32,
    pub channels: u16,
}
/// Everything connected now. The system's own choice comes first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ports {
    pub outputs: Vec<Port>,
    pub inputs: Vec<Port>,
}
/// Asks the system, which can take a moment.
pub fn ports() -> Ports {
    let host = cpal::default_host();
    let port = |d: cpal::Device, config: Option<cpal::SupportedStreamConfig>| {
        let config = config?;
        Some(Port {
            name: d.name().ok()?,
            rate: config.sample_rate().0,
            channels: config.channels(),
        })
    };
    let sorted = |mut list: Vec<Port>, first: Option<cpal::Device>| {
        let first = first.and_then(|d| d.name().ok());
        list.sort_by_key(|p| Some(&p.name) != first.as_ref());
        list
    };
    let outputs = host.output_devices().into_iter().flatten().filter_map(|d| {
        let config = d.default_output_config().ok();
        port(d, config)
    });
    let inputs = host.input_devices().into_iter().flatten().filter_map(|d| {
        let config = d.default_input_config().ok();
        port(d, config)
    });
    Ports {
        outputs: sorted(outputs.collect(), host.default_output_device()),
        inputs: sorted(inputs.collect(), host.default_input_device()),
    }
}

#[test]
#[ignore = "lists this computer's sound devices"]
fn live_ports() {
    println!("{:#?}", ports());
}
