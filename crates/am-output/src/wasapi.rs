//! WASAPI exclusive-mode output.
//!
//! This is the only path on Windows that can be bit-perfect, so the rules here are
//! stricter than in `shared.rs`:
//!
//! * the device is asked for the rate of the song and for a layout with room for
//!   every bit of it (see [`Wire`]); if it takes none, that is an error the caller
//!   hears about, never a conversion;
//! * the stream is event-driven: Windows allocates two buffers of one period and
//!   wants a whole one filled at each event;
//! * everything of COM lives and dies on the thread of the stream.

use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use am_core::SampleKind;
use windows::core::{w, GUID, HRESULT};
use windows::Win32::Foundation::{CloseHandle, HANDLE, RPC_E_CHANGED_MODE};
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioClient, IAudioRenderClient, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED, AUDCLNT_E_DEVICE_IN_USE,
    AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED, AUDCLNT_E_UNSUPPORTED_FORMAT,
    AUDCLNT_SHAREMODE_EXCLUSIVE, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, WAVEFORMATEX,
    WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0, WAVE_FORMAT_PCM,
};

/// `WAVE_FORMAT_PCM` narrowed to the `u16` width used by `WAVEFORMATEX`.
const WAVE_FORMAT_PCM_16: u16 = WAVE_FORMAT_PCM as u16;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::System::Com::STGM_READ;
use windows::Win32::System::Com::{
    CoCreateInstance, CoIncrementMTAUsage, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    CLSCTX_ALL, COINIT, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW,
    WaitForSingleObject,
};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;

/// One thread's COM initialization. It must be released on that same thread.
#[must_use = "keep this guard until after the last COM object has been released"]
pub struct ComApartment {
    initialized: bool,
    thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

impl ComApartment {
    fn enter(mode: COINIT) -> Result<Self, OutputError> {
        // SAFETY: no reserved pointer. Both S_OK and S_FALSE acquire a count.
        let status = unsafe { CoInitializeEx(None, mode) };
        // A caller such as the window thread may already own the other apartment.
        // In that case COM is usable, but this call acquired nothing to release.
        if status != RPC_E_CHANGED_MODE {
            status.ok().map_err(failed)?;
        }
        Ok(Self {
            initialized: status.is_ok(),
            thread: std::marker::PhantomData,
        })
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.initialized {
            // SAFETY: the guard cannot move across threads and owns one successful call.
            unsafe { CoUninitialize() };
        }
    }
}

use super::wire::{Feed, Status, Wire};
use super::{
    AudioSink, DeviceFormat, DeviceInfo, OpenMode, OpenRequest, OutputError, Packer, SinkCaps,
};

/// `WAVE_FORMAT_IEEE_FLOAT`, kept local so no extra feature is needed.
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
/// `WAVE_FORMAT_EXTENSIBLE`, likewise.
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

/// `KSDATAFORMAT_SUBTYPE_PCM`.
const SUBTYPE_PCM: GUID = GUID::from_u128(0x0000_0001_0000_0010_8000_00aa_0038_9b71);
/// `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT`.
const SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x0000_0003_0000_0010_8000_00aa_0038_9b71);

fn failed(error: windows::core::Error) -> OutputError {
    OutputError::Backend {
        backend: "wasapi",
        message: error.to_string(),
    }
}

/// Describes a layout to Windows, always in the extensible form: it is the only one
/// that tells how many bits of a container are real.
pub fn wave_format(wire: Wire, rate: u32, channels: u16) -> WAVEFORMATEXTENSIBLE {
    let block = channels * wire.bytes as u16;
    // The bits of a float are all real.
    let valid = if wire.float { 32 } else { wire.bits as u16 };
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_EXTENSIBLE,
            nChannels: channels,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * u32::from(block),
            nBlockAlign: block,
            wBitsPerSample: wire.bytes as u16 * 8,
            cbSize: 22,
        },
        Samples: WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: valid,
        },
        dwChannelMask: channel_mask(channels as u8),
        SubFormat: if wire.float {
            SUBTYPE_IEEE_FLOAT
        } else {
            SUBTYPE_PCM
        },
    }
}

/// The plain form of a layout, for the old drivers that know no other.
fn plain(mut format: WAVEFORMATEXTENSIBLE) -> WAVEFORMATEXTENSIBLE {
    format.Format.wFormatTag = WAVE_FORMAT_PCM_16;
    format.Format.cbSize = 0;
    format
}

/// The layouts to try for a sample, the closest to it first.
fn layouts(kind: SampleKind) -> &'static [Wire] {
    const ALL: [Wire; 4] = [Wire::S16, Wire::S24_HIGH, Wire::S24_PACKED, Wire::S32];
    match kind {
        SampleKind::U8 | SampleKind::S16 => &ALL,
        SampleKind::S24 => &ALL[1..],
        SampleKind::S32 => &ALL[3..],
        SampleKind::F32 | SampleKind::F64 => {
            &[Wire::F32, Wire::S32, Wire::S24_HIGH, Wire::S24_PACKED]
        }
    }
}

/// Standard speaker masks for 1 and 2 channels, `0` otherwise (WASAPI figures the
/// default ordering out itself for multichannel).
fn channel_mask(channels: u8) -> u32 {
    match channels {
        1 => 0x4, // SPEAKER_FRONT_CENTER
        2 => 0x3, // SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT
        n => {
            let mut mask = 0u32;
            for i in 0..n.min(32) {
                mask |= 1 << i;
            }
            mask
        }
    }
}

fn activate(device: &IMMDevice) -> Result<IAudioClient, OutputError> {
    // SAFETY: the device is alive and COM runs on this thread.
    unsafe { device.Activate(CLSCTX_ALL, None) }.map_err(failed)
}

/// What Windows said to a request for the device.
fn refusal(code: HRESULT, format: DeviceFormat) -> OutputError {
    match code {
        AUDCLNT_E_DEVICE_IN_USE => OutputError::DeviceBusy,
        AUDCLNT_E_UNSUPPORTED_FORMAT => OutputError::FormatRejected(format),
        AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED => OutputError::ExclusiveForbidden,
        _ => failed(code.into()),
    }
}

/// A layout the device takes, with its description.
fn settle(
    client: &IAudioClient,
    format: DeviceFormat,
) -> Result<(Wire, WAVEFORMATEXTENSIBLE), OutputError> {
    let own = u16::from(format.channels);
    // Few devices take a single channel: it goes to two.
    let counts = if own == 1 { &[1, 2][..] } else { &[own][..] };
    let mut answer = OutputError::FormatRejected(format);
    for channels in counts {
        for wire in layouts(format.sample_kind) {
            let whole = wave_format(*wire, format.sample_rate, *channels);
            let old = *wire == Wire::S16 || *wire == Wire::S24_PACKED;
            for wave in [Some(whole), old.then(|| plain(whole))]
                .into_iter()
                .flatten()
            {
                // SAFETY: the description outlives the call, and in exclusive mode
                // there is no closest match to give back.
                let code = unsafe {
                    client.IsFormatSupported(AUDCLNT_SHAREMODE_EXCLUSIVE, &wave.Format, None)
                };
                // `S_FALSE` would mean "something near it".
                if code == windows::Win32::Foundation::S_OK {
                    return Ok((*wire, wave));
                }
                if code == AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED || code == AUDCLNT_E_DEVICE_IN_USE {
                    answer = refusal(code, format);
                }
            }
        }
    }
    Err(answer)
}

/// Takes the device. Its client is ready to start, event-driven when it says so.
fn take(
    device: &IMMDevice,
    format: DeviceFormat,
) -> Result<(IAudioClient, Wire, WAVEFORMATEXTENSIBLE, bool), OutputError> {
    let mut client = activate(device)?;
    let (wire, wave) = settle(&client, format)?;
    let (mut usual, mut least) = (0i64, 0i64);
    // SAFETY: both outlive the call.
    unsafe { client.GetDevicePeriod(Some(&mut usual), Some(&mut least)) }.map_err(failed)?;
    let mut last = AUDCLNT_E_UNSUPPORTED_FORMAT;
    let mut periods = vec![usual, least];
    let mut aligned = false;
    while let Some(period) = (!periods.is_empty()).then(|| periods.remove(0)) {
        // SAFETY: the description outlives the call. With events, the period and the
        // length of the buffer have to be the same.
        let done = unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_EXCLUSIVE,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                period,
                period,
                &wave.Format,
                None,
            )
        };
        let Err(error) = done else {
            return Ok((client, wire, wave, true));
        };
        last = error.code();
        if last == AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED && !aligned {
            // The client now tells the length the device can do.
            // SAFETY: a plain query.
            if let Ok(frames) = unsafe { client.GetBufferSize() } {
                aligned = true;
                let rate = f64::from(format.sample_rate.max(1));
                periods.insert(0, (10_000_000.0 / rate * f64::from(frames) + 0.5) as i64);
            }
        } else if last == AUDCLNT_E_DEVICE_IN_USE || last == AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED {
            return Err(refusal(last, format));
        }
        // One that failed can't be used again.
        client = activate(device)?;
    }
    // Some USB DACs have no events: their buffer is looked at every now and then.
    let length = usual.max(least).max(10_000) * 8;
    // SAFETY: as above.
    let done = unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_EXCLUSIVE,
            0,
            length,
            usual,
            &wave.Format,
            None,
        )
    };
    match done {
        Ok(()) => Ok((client, wire, wave, false)),
        Err(error) => {
            tracing::warn!(%error, before = %last.message(), "exclusive mode refused");
            Err(refusal(error.code(), format))
        }
    }
}

/// What the thread tells once the device is ours.
struct Opened {
    wire: Wire,
    channels: u8,
    buffer_frames: u32,
    status: Arc<Status>,
}

/// Opens the default or named render endpoint exclusively.
pub fn open(
    request: &OpenRequest,
    packer: Box<dyn Packer>,
) -> Result<Box<dyn AudioSink>, OutputError> {
    let (tell, told) = std::sync::mpsc::channel();
    let asked = request.clone();
    let handle = std::thread::Builder::new()
        .name("wasapi-render".into())
        .spawn(move || {
            if let Err(error) = run(&asked, packer, &tell) {
                // Heard only if the device was never opened.
                let _ = tell.send(Err(error));
            }
        })
        .map_err(|e| OutputError::Backend {
            backend: "wasapi",
            message: e.to_string(),
        })?;
    let opened = told.recv().map_err(|_| OutputError::StreamEnded)??;
    Ok(Box::new(WasapiSink {
        format: DeviceFormat::new(
            opened.wire.kind(),
            request.format.sample_rate,
            opened.channels,
        ),
        exact: opened.wire.holds(request.samples),
        buffer_frames: opened.buffer_frames,
        status: opened.status,
        handle: Some(handle),
    }))
}

/// An event that is closed at the end.
struct Event(HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: created by `run` and closed only here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The life of a stream, from taking the device to giving it back.
fn run(
    request: &OpenRequest,
    packer: Box<dyn Packer>,
    tell: &Sender<Result<Opened, OutputError>>,
) -> Result<(), OutputError> {
    // Declared before the device so all interfaces are released first.
    let _com = ComApartment::enter(COINIT_MULTITHREADED)?;
    let device = activate_device(request.device.as_deref())?;
    // SAFETY: no name and no attributes.
    let event = Event(unsafe { CreateEventW(None, false, false, None) }.map_err(failed)?);
    let (client, wire, wave, by_event) = take(&device, request.format)?;
    if by_event {
        // SAFETY: the event outlives the client, declared after it.
        unsafe { client.SetEventHandle(event.0) }.map_err(failed)?;
    }
    // SAFETY: plain queries on an initialised client.
    let render: IAudioRenderClient = unsafe { client.GetService() }.map_err(failed)?;
    let buffer = unsafe { client.GetBufferSize() }.map_err(failed)?;

    let channels = wave.Format.nChannels;
    let source = DeviceFormat {
        sample_kind: request.samples,
        ..request.format
    };
    let mut feed = Feed::new(
        packer,
        source,
        wire,
        usize::from(channels),
        request.volume.clone(),
        buffer as usize,
    );
    let status = feed.status.clone();
    let frame = usize::from(channels) * wire.bytes;
    let mut fill = |frames: u32| -> windows::core::Result<()> {
        // SAFETY: Windows lends a buffer of exactly these frames until it is given back.
        unsafe {
            let data = render.GetBuffer(frames)?;
            feed.pour(std::slice::from_raw_parts_mut(
                data,
                frames as usize * frame,
            ));
            render.ReleaseBuffer(frames, 0)
        }
    };
    // The first buffer has to be there before the start. It is silence.
    fill(buffer).map_err(failed)?;
    // SAFETY: everything the stream needs is in place.
    unsafe { client.Start() }.map_err(failed)?;
    let _ = tell.send(Ok(Opened {
        wire,
        channels: channels as u8,
        buffer_frames: buffer,
        status: status.clone(),
    }));

    let mut task = 0;
    // SAFETY: the name is a constant; the handle is given back below.
    let urgent = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task) };
    if urgent.is_err() {
        super::priority::first();
    }
    let period =
        Duration::from_secs_f64(f64::from(buffer) / f64::from(request.format.sample_rate.max(1)));
    let mut late = 0;
    let end = loop {
        if status.stop.load(Ordering::Acquire) {
            break Ok(());
        }
        let step = if by_event {
            // SAFETY: the event is alive.
            if unsafe { WaitForSingleObject(event.0, 200) }.0 == 0 {
                late = 0;
                // Each event frees one whole buffer.
                fill(buffer)
            } else {
                late += 1;
                // A device that was unplugged says so when asked, not with an event.
                // SAFETY: a plain query.
                let there = unsafe { client.GetCurrentPadding() }.map(|_| ());
                if late > 10 {
                    status.fail("the device stopped asking for sound");
                    break Ok(());
                }
                there
            }
        } else {
            std::thread::sleep(period / 4);
            // SAFETY: a plain query.
            unsafe { client.GetCurrentPadding() }.and_then(|full| {
                let free = buffer.saturating_sub(full);
                if free > 0 {
                    fill(free)
                } else {
                    Ok(())
                }
            })
        };
        if let Err(error) = step {
            tracing::error!(%error, "wasapi stream ended");
            status.fail(&error);
            break Ok(());
        }
    };
    if status.short.load(Ordering::Relaxed) && status.error().is_none() {
        // The end of a song may still be in the two buffers.
        std::thread::sleep(period * 2);
    }
    // SAFETY: the stream is running; the handle comes from the call above.
    unsafe {
        let _ = client.Stop();
        if let Ok(urgent) = urgent {
            let _ = AvRevertMmThreadCharacteristics(urgent);
        }
    }
    end
}

/// Pulls the requested endpoint.
fn activate_device(wanted: Option<&str>) -> Result<IMMDevice, OutputError> {
    let enumerator: IMMDeviceEnumerator = unsafe {
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
    }
    .map_err(|e| OutputError::Backend {
        backend: "wasapi",
        message: format!("{e}"),
    })?;
    match wanted {
        None => unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
            .map_err(|_| OutputError::NoDevice),
        Some(id) => {
            let collection = unsafe {
                enumerator
                    .EnumAudioEndpoints(eRender, windows::Win32::Media::Audio::DEVICE_STATE_ACTIVE)
            }
            .map_err(|e| OutputError::Backend {
                backend: "wasapi",
                message: format!("{e}"),
            })?;
            let count = unsafe { collection.GetCount() }.map_err(|e| OutputError::Backend {
                backend: "wasapi",
                message: format!("{e}"),
            })?;
            for i in 0..count {
                let dev = unsafe { collection.Item(i) }.map_err(|e| OutputError::Backend {
                    backend: "wasapi",
                    message: format!("{e}"),
                })?;
                if let Ok(got) = endpoint_id(&dev) {
                    if got == id {
                        return Ok(dev);
                    }
                }
            }
            Err(OutputError::DeviceNotFound(id.to_string()))
        }
    }
}

/// Keeps COM running for as long as the program, whichever threads come and go.
pub(crate) fn keep_com_running() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SAFETY: it takes no pointers; the cookie is never given back on purpose.
        if let Err(error) = unsafe { CoIncrementMTAUsage() } {
            tracing::warn!(%error, "COM can't be kept running");
        }
    });
}

/// Keep this guard for the lifetime of the window thread's COM work.
pub fn init_com_sta() -> Result<ComApartment, OutputError> {
    ComApartment::enter(COINIT_APARTMENTTHREADED)
}

/// Stable string id of an endpoint (`{0.0.1.00000000}.{guid}`), suitable for config.
pub fn endpoint_id(device: &IMMDevice) -> Result<String, OutputError> {
    let id = unsafe { device.GetId() }.map_err(|e| OutputError::Backend {
        backend: "wasapi",
        message: format!("{e}"),
    })?;
    let text = unsafe { id.to_string() }.unwrap_or_default();
    // SAFETY: `IMMDevice::GetId` allocates the string with `CoTaskMemAlloc`.
    unsafe { CoTaskMemFree(Some(id.0.cast())) };
    Ok(text)
}

/// The id of the default endpoint, from any thread.
pub(crate) fn default_id() -> Option<String> {
    keep_com_running();
    // SAFETY: COM runs for the whole program.
    let device = unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?
    };
    endpoint_id(&device).ok()
}

/// Human name of an endpoint, from its property store.
fn friendly_name(device: &IMMDevice) -> Option<String> {
    let store: IPropertyStore = unsafe { device.OpenPropertyStore(STGM_READ) }.ok()?;
    let value = unsafe { store.GetValue(&PKEY_Device_FriendlyName) }.ok()?;
    let raw = value.as_raw();
    if unsafe { raw.Anonymous.Anonymous.vt } != VT_LPWSTR.0 {
        return None;
    }
    let wide = unsafe { raw.Anonymous.Anonymous.Anonymous.pwszVal };
    if wide.is_null() {
        return None;
    }
    // The imp layer hands back a raw UTF-16 pointer; copy until the terminator.
    let mut len = 0usize;
    unsafe {
        while len < 512 && *wide.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(wide, len);
        let text = String::from_utf16(slice).ok()?;
        (!text.is_empty()).then_some(text)
    }
}

pub struct WasapiSink {
    format: DeviceFormat,
    exact: bool,
    buffer_frames: u32,
    status: Arc<Status>,
    handle: Option<JoinHandle<()>>,
}

impl AudioSink for WasapiSink {
    fn format(&self) -> DeviceFormat {
        self.format
    }

    fn caps(&self) -> SinkCaps {
        SinkCaps {
            format_matches_source: self.exact,
            path_untouched: true,
            exclusive: true,
            open_mode: OpenMode::Exclusive,
        }
    }

    fn latency_ms(&self) -> f32 {
        if self.format.sample_rate == 0 {
            return f32::NAN;
        }
        self.buffer_frames as f32 / self.format.sample_rate as f32 * 1000.0
    }

    fn is_running(&self) -> bool {
        self.status.running.load(Ordering::Relaxed)
    }

    fn start(&mut self) -> Result<(), OutputError> {
        self.status.running.store(true, Ordering::Release);
        Ok(())
    }

    fn stop(&mut self) -> Result<(), OutputError> {
        self.status.running.store(false, Ordering::Release);
        Ok(())
    }

    fn frames_written(&self) -> u64 {
        self.status.written.load(Ordering::Relaxed)
    }

    fn underruns(&self) -> u64 {
        self.status.underruns.load(Ordering::Relaxed)
    }

    fn describe(&self) -> String {
        format!(
            "wasapi/exclusive {} Hz/{} ch/{:?}",
            self.format.sample_rate, self.format.channels, self.format.sample_kind
        )
    }

    fn last_error(&self) -> Option<String> {
        self.status.error()
    }
}

impl Drop for WasapiSink {
    fn drop(&mut self) {
        self.status.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Lists render endpoints.
pub fn enumerate() -> Result<Vec<DeviceInfo>, OutputError> {
    // Enumeration can run on any thread (UI, control loop), so COM must be up here too.
    let _com = ComApartment::enter(COINIT_MULTITHREADED)?;
    let enumerator: IMMDeviceEnumerator = unsafe {
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
    }
    .map_err(|e| OutputError::Backend {
        backend: "wasapi",
        message: format!("{e}"),
    })?;
    let collection = unsafe {
        enumerator.EnumAudioEndpoints(eRender, windows::Win32::Media::Audio::DEVICE_STATE_ACTIVE)
    }
    .map_err(|e| OutputError::Backend {
        backend: "wasapi",
        message: format!("{e}"),
    })?;
    let default_id = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
        .ok()
        .and_then(|d| endpoint_id(&d).ok());
    let count = unsafe { collection.GetCount() }.map_err(|e| OutputError::Backend {
        backend: "wasapi",
        message: format!("{e}"),
    })?;

    let mut out = Vec::new();
    for i in 0..count {
        let Ok(dev) = (unsafe { collection.Item(i) }) else {
            continue;
        };
        let Ok(key) = endpoint_id(&dev) else { continue };
        out.push(DeviceInfo {
            is_default: default_id.as_deref() == Some(key.as_str()),
            name: friendly_name(&dev).unwrap_or_else(|| key.clone()),
            formats: supported_formats(&dev).unwrap_or_default(),
            max_channels: 8,
            exclusive_capable: true,
            open_modes: vec![OpenMode::Exclusive, OpenMode::Shared],
            key,
        });
    }
    Ok(out)
}

/// Maps a PCM bit width to the matching [`SampleKind`].
fn pcm_sample_kind(bits: u16) -> Option<SampleKind> {
    match bits {
        8 => Some(SampleKind::U8),
        16 => Some(SampleKind::S16),
        24 => Some(SampleKind::S24),
        32 => Some(SampleKind::S32),
        _ => None,
    }
}

/// Decodes a `WAVEFORMATEX` (including `WAVEFORMATEXTENSIBLE`) into a [`DeviceFormat`].
///
/// # Safety
/// `mix` must point to a valid, initialised `WAVEFORMATEX`. When `wFormatTag` is
/// `WAVE_FORMAT_EXTENSIBLE` and `cbSize >= 22`, it must point to a full
/// `WAVEFORMATEXTENSIBLE`.
unsafe fn parse_mix_format(mix: *const WAVEFORMATEX) -> DeviceFormat {
    let m = std::ptr::read_unaligned(mix);
    let rate = m.nSamplesPerSec;
    let channels = m.nChannels as u8;
    let bits = m.wBitsPerSample;
    let kind = match m.wFormatTag {
        WAVE_FORMAT_IEEE_FLOAT => {
            if bits == 64 {
                SampleKind::F64
            } else {
                SampleKind::F32
            }
        }
        WAVE_FORMAT_PCM_16 => pcm_sample_kind(bits).unwrap_or(SampleKind::S16),
        WAVE_FORMAT_EXTENSIBLE if m.cbSize >= 22 => {
            let ext = std::ptr::read_unaligned(mix.cast::<WAVEFORMATEXTENSIBLE>());
            let valid = ext.Samples.wValidBitsPerSample;
            let subtype = ext.SubFormat;
            if subtype == SUBTYPE_IEEE_FLOAT {
                if bits == 64 {
                    SampleKind::F64
                } else {
                    SampleKind::F32
                }
            } else if subtype == SUBTYPE_PCM {
                let effective = if valid > 0 && valid <= bits {
                    valid
                } else {
                    bits
                };
                pcm_sample_kind(effective)
                    .or_else(|| pcm_sample_kind(bits))
                    .unwrap_or(SampleKind::S16)
            } else {
                SampleKind::F32
            }
        }
        _ => SampleKind::F32,
    };
    DeviceFormat::new(kind, rate, channels)
}

/// Reports the endpoint's mix format as its single known capability.
///
/// Enumerating the full per-mode format matrix requires `IsFormatSupported` probes
/// for every candidate, which opens the device; the manager does that separately.
fn supported_formats(device: &IMMDevice) -> Result<Vec<DeviceFormat>, OutputError> {
    let client: IAudioClient =
        unsafe { device.Activate(CLSCTX_ALL, None) }.map_err(|e| OutputError::Backend {
            backend: "wasapi",
            message: format!("{e}"),
        })?;
    let mix = unsafe { client.GetMixFormat() }.map_err(|e| OutputError::Backend {
        backend: "wasapi",
        message: format!("{e}"),
    })?;
    if mix.is_null() {
        return Ok(Vec::new());
    }
    // SAFETY: `GetMixFormat` returned a non-null COM-allocated format structure,
    // which is freed immediately after decoding.
    let format = unsafe { parse_mix_format(mix) };
    unsafe { CoTaskMemFree(Some(mix.cast())) };
    Ok(vec![format])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_and_incompatible_com_calls_leave_the_callers_apartment_intact() {
        // Fresh threads only. No devices or streams are opened here.
        for (first, other) in [
            (COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED),
            (COINIT_MULTITHREADED, COINIT_APARTMENTTHREADED),
        ] {
            std::thread::spawn(move || {
                let owner = ComApartment::enter(first).unwrap();
                assert!(owner.initialized);
                for _ in 0..4 {
                    let nested = ComApartment::enter(first).unwrap();
                    assert!(nested.initialized);
                    drop(nested);
                    let borrowed = ComApartment::enter(other).unwrap();
                    assert!(!borrowed.initialized);
                }
                // Releasing all our successful calls lets the thread change mode.
                drop(owner);
                let switched = ComApartment::enter(other).unwrap();
                assert!(switched.initialized);
            })
            .join()
            .unwrap();
        }
    }

    #[test]
    fn twenty_four_bits_are_at_the_top_of_thirty_two() {
        let wave = wave_format(Wire::S24_HIGH, 48_000, 2);
        // `WAVEFORMATEX` is packed, so each field has to be copied out before comparing.
        let format = wave.Format;
        assert_eq!({ format.wFormatTag }, WAVE_FORMAT_EXTENSIBLE);
        assert_eq!({ format.nChannels }, 2);
        assert_eq!({ format.nSamplesPerSec }, 48_000);
        assert_eq!({ format.wBitsPerSample }, 32);
        assert_eq!({ format.nBlockAlign }, 8);
        assert_eq!({ format.nAvgBytesPerSec }, 48_000 * 8);
        assert_eq!({ format.cbSize }, 22);
        // SAFETY: every field of the union is a `u16`.
        assert_eq!(unsafe { wave.Samples.wValidBitsPerSample }, 24);
        assert_eq!({ wave.dwChannelMask }, 3);
        assert_eq!({ wave.SubFormat }, SUBTYPE_PCM);
        assert_eq!(std::mem::size_of::<WAVEFORMATEXTENSIBLE>(), 40);
    }

    #[test]
    fn a_layout_has_room_for_every_bit() {
        for kind in [
            SampleKind::U8,
            SampleKind::S16,
            SampleKind::S24,
            SampleKind::S32,
        ] {
            assert!(layouts(kind).iter().all(|wire| wire.holds(kind)));
        }
    }

    #[test]
    fn floats_use_the_ieee_subtype() {
        let wave = wave_format(Wire::F32, 96_000, 2);
        assert_eq!({ wave.SubFormat }, SUBTYPE_IEEE_FLOAT);
        // SAFETY: every field of the union is a `u16`.
        assert_eq!(unsafe { wave.Samples.wValidBitsPerSample }, 32);
    }

    #[test]
    fn channel_masks_cover_the_layout() {
        assert_eq!(channel_mask(1), 0x4);
        assert_eq!(channel_mask(2), 0x3);
        assert_eq!(channel_mask(6), 0x3F);
    }

    #[test]
    fn mix_format_decodes_extensible_and_plain_formats() {
        let f32_ext = wave_format(Wire::F32, 44_100, 2);
        assert_eq!(
            unsafe { parse_mix_format(&f32_ext.Format) },
            DeviceFormat::new(SampleKind::F32, 44_100, 2)
        );

        let s24_in_32 = wave_format(Wire::S24_HIGH, 96_000, 6);
        assert_eq!(
            unsafe { parse_mix_format(&s24_in_32.Format) },
            DeviceFormat::new(SampleKind::S24, 96_000, 6)
        );

        let s32_ext = wave_format(Wire::S32, 192_000, 2);
        assert_eq!(
            unsafe { parse_mix_format(&s32_ext.Format) },
            DeviceFormat::new(SampleKind::S32, 192_000, 2)
        );

        let mut f64_ext = wave_format(Wire::F32, 48_000, 2);
        f64_ext.Format.wBitsPerSample = 64;
        f64_ext.Samples.wValidBitsPerSample = 64;
        assert_eq!(
            unsafe { parse_mix_format(&f64_ext.Format) },
            DeviceFormat::new(SampleKind::F64, 48_000, 2)
        );

        let mut unknown = wave_format(Wire::F32, 88_200, 4);
        unknown.SubFormat = GUID::zeroed();
        assert_eq!(
            unsafe { parse_mix_format(&unknown.Format) },
            DeviceFormat::new(SampleKind::F32, 88_200, 4)
        );

        let plain_pcm = plain(wave_format(Wire::S16, 44_100, 2));
        assert_eq!(
            unsafe { parse_mix_format(&plain_pcm.Format) },
            DeviceFormat::new(SampleKind::S16, 44_100, 2)
        );

        let mut plain_float = plain(wave_format(Wire::F32, 48_000, 2));
        plain_float.Format.wFormatTag = WAVE_FORMAT_IEEE_FLOAT;
        assert_eq!(
            unsafe { parse_mix_format(&plain_float.Format) },
            DeviceFormat::new(SampleKind::F32, 48_000, 2)
        );

        // 20 valid bits inside a 24-bit container falls back to the container width.
        let mut s20_in_24 = wave_format(Wire::S24_PACKED, 48_000, 2);
        s20_in_24.Samples.wValidBitsPerSample = 20;
        assert_eq!(
            unsafe { parse_mix_format(&s20_in_24.Format) },
            DeviceFormat::new(SampleKind::S24, 48_000, 2)
        );

        // A truncated extensible header keeps the declared rate and channels.
        let mut short_ext = wave_format(Wire::S16, 44_100, 2);
        short_ext.Format.wFormatTag = WAVE_FORMAT_EXTENSIBLE;
        short_ext.Format.cbSize = 0;
        assert_eq!(
            unsafe { parse_mix_format(&short_ext.Format) },
            DeviceFormat::new(SampleKind::F32, 44_100, 2)
        );
    }

    #[test]
    #[ignore = "requires an audio device"]
    fn enumerate_reports_real_endpoint_mix_formats() {
        let devices = enumerate().expect("wasapi enumerate");
        assert!(!devices.is_empty(), "expected at least one render endpoint");
        for dev in &devices {
            println!(
                "{} {} | default={} | formats={:?}",
                dev.name, dev.key, dev.is_default, dev.formats
            );
            assert!(!dev.key.is_empty());
            assert!(!dev.formats.is_empty());
            assert!(dev.formats[0].sample_rate > 0);
            assert!(dev.formats[0].channels > 0);
        }
    }
}
