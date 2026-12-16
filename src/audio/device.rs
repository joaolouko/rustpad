//! Output device discovery and opening (via `cpal`, re-exported by rodio).

use rodio::cpal::traits::{DeviceTrait, HostTrait};
use rodio::cpal::{self, BufferSize};
use rodio::{DeviceSinkBuilder, MixerDeviceSink};

/// An output device as shown in the UI and stored in the settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputDevice {
    /// Stable id (`cpal::DeviceId` string form) used for persistence.
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

fn device_name(d: &cpal::Device) -> String {
    d.description()
        .map(|desc| desc.name().to_owned())
        .unwrap_or_else(|_| "Dispositivo desconhecido".to_owned())
}

fn device_id(d: &cpal::Device) -> Option<String> {
    d.id().ok().map(|id| id.to_string())
}

/// Lists the output devices of the default host. Can take ~100 ms on
/// Windows, so it is only called from the engine thread.
pub fn list_output_devices() -> Vec<OutputDevice> {
    let host = cpal::default_host();
    let default_id = host.default_output_device().as_ref().and_then(device_id);
    let Ok(devices) = host.output_devices() else {
        return Vec::new();
    };
    let mut out: Vec<OutputDevice> = devices
        .filter_map(|d| {
            let id = device_id(&d)?;
            Some(OutputDevice {
                is_default: Some(&id) == default_id.as_ref(),
                name: device_name(&d),
                id,
            })
        })
        .collect();
    out.sort_by(|a, b| b.is_default.cmp(&a.is_default).then(a.name.cmp(&b.name)));
    out
}

fn find_device(id: &str) -> Option<cpal::Device> {
    let host = cpal::default_host();
    if let Ok(parsed) = id.parse::<cpal::DeviceId>()
        && let Some(d) = host.device_by_id(&parsed)
    {
        return Some(d);
    }
    host.output_devices()
        .ok()?
        .find(|d| device_id(d).as_deref() == Some(id))
}

/// An opened output plus a human readable description of it.
pub struct OpenedOutput {
    pub sink: MixerDeviceSink,
    pub device_name: String,
    pub sample_rate: u32,
    /// Set when the requested device was not available and the default
    /// device was used instead.
    pub fell_back: bool,
}

/// Opens `preferred` (or the system default), trying a low-latency buffer
/// first and falling back to rodio's safe defaults if the driver refuses it.
pub fn open_output<E>(
    preferred: Option<&str>,
    low_latency: bool,
    on_error: E,
) -> Result<OpenedOutput, String>
where
    E: FnMut(cpal::Error) + Send + Clone + 'static,
{
    let host = cpal::default_host();
    let mut fell_back = false;
    let device = match preferred.map(find_device) {
        Some(Some(d)) => d,
        other => {
            fell_back = other.is_some();
            host.default_output_device()
                .ok_or("nenhum dispositivo de saída de áudio encontrado")?
        }
    };
    let device_name = device_name(&device);

    // The builder is not `Clone`, so build a fresh one per attempt.
    let make_builder = || {
        DeviceSinkBuilder::from_device(device.clone())
            .map(|b| b.with_error_callback(on_error.clone()))
            .map_err(|e| format!("dispositivo \"{device_name}\" indisponível: {e}"))
    };

    let mut attempt = None;
    if low_latency {
        // ~20 ms buffer. Rodio defaults to ~50 ms, which is very safe but
        // noticeably laggy for a soundpad.
        let rate = device
            .default_output_config()
            .map(|c| c.sample_rate())
            .unwrap_or(48_000);
        let frames = (rate / 50).next_power_of_two();
        attempt = make_builder()?
            .with_buffer_size(BufferSize::Fixed(frames))
            .open_stream()
            .map_err(|e| log::warn!("low-latency buffer refused ({e}); using default"))
            .ok();
    }
    let mut sink = match attempt {
        Some(s) => s,
        None => make_builder()?
            .open_sink_or_fallback()
            .map_err(|e| format!("não foi possível abrir \"{device_name}\": {e}"))?,
    };
    sink.log_on_drop(false);
    let sample_rate = sink.config().sample_rate().get();
    Ok(OpenedOutput {
        sink,
        device_name,
        sample_rate,
        fell_back,
    })
}
