use crate::engine_control::{EngineService, EngineStartRequest, EngineStatusResponse};
use serde::Serialize;
use tauri::State;

mod audio_capture;
pub mod audio_engine;
mod audio_format;
mod audio_output;
pub mod audio_runtime;
pub mod audio_thread;
pub mod control_queue;
pub mod dsp;
pub mod engine_control;
pub mod graph;
pub mod graph_activation;
pub mod graph_executor;
pub mod project;
pub mod telemetry;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDevice {
    id: String,
    name: String,
    direction: String,
    state: String,
    available: bool,
}

#[tauri::command]
fn list_audio_devices() -> Result<Vec<AudioDevice>, String> {
    #[cfg(windows)]
    {
        windows_audio::list_audio_devices()
    }

    #[cfg(not(windows))]
    {
        Err("Audio endpoint enumeration is supported on Windows only".into())
    }
}

#[tauri::command]
async fn test_microphone(
    endpoint_id: String,
) -> Result<audio_capture::MicrophoneTestResult, String> {
    #[cfg(windows)]
    {
        tauri::async_runtime::spawn_blocking(move || audio_capture::test_microphone(endpoint_id))
            .await
            .map_err(|error| format!("Microphone capture worker failed: {error}"))?
    }

    #[cfg(not(windows))]
    {
        let _ = endpoint_id;
        Err("Microphone capture is supported on Windows only".into())
    }
}

#[tauri::command]
async fn test_system_loopback(
    endpoint_id: String,
) -> Result<audio_capture::LoopbackTestResult, String> {
    #[cfg(windows)]
    {
        tauri::async_runtime::spawn_blocking(move || audio_capture::test_loopback(endpoint_id))
            .await
            .map_err(|error| format!("System loopback worker failed: {error}"))?
    }

    #[cfg(not(windows))]
    {
        let _ = endpoint_id;
        Err("System loopback testing is supported on Windows only".into())
    }
}

#[tauri::command]
async fn test_audio_output(endpoint_id: String) -> Result<audio_output::OutputTestResult, String> {
    #[cfg(windows)]
    {
        tauri::async_runtime::spawn_blocking(move || audio_output::test_audio_output(endpoint_id))
            .await
            .map_err(|error| format!("Audio output worker failed: {error}"))?
    }

    #[cfg(not(windows))]
    {
        let _ = endpoint_id;
        Err("Audio output testing is supported on Windows only".into())
    }
}

#[tauri::command]
async fn start_audio_engine(
    state: State<'_, EngineService>,
    request: EngineStartRequest,
) -> Result<EngineStatusResponse, String> {
    let service = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || service.start(request))
        .await
        .map_err(|error| format!("Audio engine start task failed: {error}"))?
}

#[tauri::command]
async fn stop_audio_engine(
    state: State<'_, EngineService>,
) -> Result<EngineStatusResponse, String> {
    let service = state.inner().clone();
    let Some(worker) = service.begin_stop()? else {
        return service.status();
    };
    let joined = tauri::async_runtime::spawn_blocking(move || {
        worker
            .join()
            .map(|stopped| {
                let result = stopped.stream_result;
                drop(stopped.engine.stop());
                result
            })
            .map_err(|error| error.to_string())
    })
    .await;
    match joined {
        Ok(result) => service.complete_stop(result.and_then(|result| result))?,
        Err(error) => {
            service.complete_stop(Err(format!("Audio engine stop task failed: {error}")))?
        }
    }
    service.status()
}

#[tauri::command]
fn audio_engine_status(state: State<'_, EngineService>) -> Result<EngineStatusResponse, String> {
    state.status()
}

#[cfg(windows)]
mod windows_audio {
    use super::AudioDevice;
    use windows::{
        Win32::{
            Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
            Media::Audio::{
                DEVICE_STATE, EDataFlow, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
                eCapture, eRender,
            },
            System::Com::{
                CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
                CoUninitialize, STGM_READ,
                StructuredStorage::{PROPVARIANT, PropVariantClear, PropVariantToStringAlloc},
            },
        },
        core::PWSTR,
    };

    struct ComApartment(bool);

    impl ComApartment {
        fn initialize() -> Result<Self, String> {
            // SAFETY: this command initializes COM on its current thread. All COM interfaces remain
            // local to this thread, and successful initialization is balanced in Drop.
            match unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok() {
                Ok(()) => Ok(Self(true)),
                // The thread may already have a different COM apartment. Same-thread calls remain
                // valid there; in that case we must not balance someone else's initialization.
                Err(error) if error.code().0 == 0x80010106u32 as i32 => Ok(Self(false)),
                Err(error) => Err(format!("Could not initialize Windows audio COM: {error}")),
            }
        }
    }

    impl Drop for ComApartment {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: a successful CoInitializeEx is balanced exactly once for this thread.
                unsafe { CoUninitialize() };
            }
        }
    }

    struct TaskMemString(PWSTR);

    impl Drop for TaskMemString {
        fn drop(&mut self) {
            // SAFETY: Windows allocated this pointer for the caller; CoTaskMemFree owns its release.
            unsafe { CoTaskMemFree(Some(self.0.0.cast())) };
        }
    }

    struct OwnedPropVariant(PROPVARIANT);

    impl Drop for OwnedPropVariant {
        fn drop(&mut self) {
            // SAFETY: this PROPVARIANT was initialized by IPropertyStore::GetValue.
            let _ = unsafe { PropVariantClear(&mut self.0) };
        }
    }

    fn endpoint_name(device: &IMMDevice) -> Result<String, String> {
        // SAFETY: device is a live IMMDevice returned by the enumerator; the property key is static.
        unsafe {
            let store = device
                .OpenPropertyStore(STGM_READ)
                .map_err(|error| format!("Could not open audio device properties: {error}"))?;
            let value = OwnedPropVariant(
                store
                    .GetValue(&PKEY_Device_FriendlyName)
                    .map_err(|error| format!("Could not read audio device name: {error}"))?,
            );
            let name = TaskMemString(
                PropVariantToStringAlloc(&value.0)
                    .map_err(|error| format!("Could not convert audio device name: {error}"))?,
            );
            name.0
                .to_string()
                .map_err(|error| format!("Audio device name is not valid text: {error}"))
        }
    }

    fn endpoint_id(device: &IMMDevice) -> Result<String, String> {
        // SAFETY: device is a live IMMDevice; GetId returns a CoTaskMem-allocated string.
        unsafe {
            let id = TaskMemString(
                device
                    .GetId()
                    .map_err(|error| format!("Could not read audio endpoint ID: {error}"))?,
            );
            id.0.to_string()
                .map_err(|error| format!("Audio endpoint ID is not valid text: {error}"))
        }
    }

    fn state_name(state: DEVICE_STATE) -> (&'static str, bool) {
        match state.0 {
            1 => ("active", true),
            2 => ("disabled", false),
            4 => ("notPresent", false),
            8 => ("unplugged", false),
            _ => ("unknown", false),
        }
    }

    fn enumerate_flow(
        enumerator: &IMMDeviceEnumerator,
        flow: EDataFlow,
        direction: &'static str,
    ) -> Result<Vec<AudioDevice>, String> {
        // DEVICE_STATE(0xF) includes active, disabled, not-present and unplugged endpoints.
        // SAFETY: enumerator is valid on this COM-initialized thread.
        let collection = unsafe { enumerator.EnumAudioEndpoints(flow, DEVICE_STATE(0xF)) }
            .map_err(|error| format!("Could not enumerate {direction} audio devices: {error}"))?;
        // SAFETY: collection is returned by EnumAudioEndpoints and remains alive for this loop.
        let count = unsafe { collection.GetCount() }
            .map_err(|error| format!("Could not count {direction} audio devices: {error}"))?;
        let mut devices = Vec::with_capacity(count as usize);

        for index in 0..count {
            // SAFETY: index is bounded by the count returned from this collection.
            let device: IMMDevice = unsafe { collection.Item(index) }.map_err(|error| {
                format!("Could not read {direction} audio device {index}: {error}")
            })?;
            // SAFETY: device is a live IMMDevice returned by this collection.
            let state = unsafe { device.GetState() }
                .map_err(|error| format!("Could not read {direction} device state: {error}"))?;
            let (state, available) = state_name(state);
            let id = endpoint_id(&device)?;
            // Some stale or disconnected endpoints have an ID and state but no readable
            // friendly name. Keep them in the list without hiding the other devices.
            let name = endpoint_name(&device).unwrap_or_else(|error| {
                eprintln!("Could not read {direction} audio device {index} name: {error}");
                format!("Unnamed {direction} device {}", index + 1)
            });
            devices.push(AudioDevice {
                id,
                name,
                direction: direction.into(),
                state: state.into(),
                available,
            });
        }
        Ok(devices)
    }

    pub fn list_audio_devices() -> Result<Vec<AudioDevice>, String> {
        let _apartment = ComApartment::initialize()?;
        // SAFETY: COM is initialized on this thread; the enumerator is used only here.
        let enumerator: IMMDeviceEnumerator = unsafe {
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|error| format!("Could not create Windows audio enumerator: {error}"))?
        };
        let mut devices = enumerate_flow(&enumerator, eCapture, "input")?;
        devices.extend(enumerate_flow(&enumerator, eRender, "output")?);
        Ok(devices)
    }

    #[cfg(test)]
    mod tests {
        #[test]
        #[ignore = "requires Windows audio endpoints"]
        fn enumerates_devices_on_this_machine() {
            let devices = super::list_audio_devices().expect("Windows audio enumeration failed");
            assert!(!devices.is_empty(), "No Windows audio endpoints were found");
            println!(
                "Found {} endpoints ({} without a readable name)",
                devices.len(),
                devices
                    .iter()
                    .filter(|device| device.name.starts_with("Unnamed "))
                    .count()
            );
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(EngineService::default())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            list_audio_devices,
            test_microphone,
            test_system_loopback,
            test_audio_output,
            start_audio_engine,
            stop_audio_engine,
            audio_engine_status
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
