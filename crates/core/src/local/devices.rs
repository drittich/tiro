//! Which compute device local transcription runs on.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Discrete,
    Integrated,
}

/// A GPU whisper.cpp can use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuDevice {
    /// whisper.cpp's `gpu_device`: the device's place among the GPUs ggml lists.
    pub ordinal: i32,
    pub name: String,
    pub kind: DeviceKind,
    /// Bytes.
    pub free: u64,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComputeDevice {
    Gpu(GpuDevice),
    Cpu,
}

/// The GPU to load a model needing `needed` bytes on: of those with that much free, a discrete GPU before an
/// integrated one, then the one with the most free. The CPU when none has room: whisper.cpp aborts the whole
/// process when a GPU allocation fails, so a GPU that might not fit is never tried.
pub fn choose_device(gpus: &[GpuDevice], needed: u64) -> ComputeDevice {
    gpus.iter()
        .filter(|g| g.free >= needed)
        .max_by_key(|g| (g.kind == DeviceKind::Discrete, g.free))
        .cloned()
        .map_or(ComputeDevice::Cpu, ComputeDevice::Gpu)
}

/// The GPUs whisper.cpp can use, in its order, with their free memory now. Empty in a build without a GPU
/// backend. Not on Android, where whisper.cpp isn't built.
#[cfg(not(target_os = "android"))]
pub fn list_gpus() -> Vec<GpuDevice> {
    use whisper_rs::whisper_rs_sys as sys;
    let text = |p: *const std::os::raw::c_char| {
        if p.is_null() { String::new() } else { unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned() }
    };
    let mut gpus = Vec::new();
    // SAFETY: ggml's device registry is built once, statically, and lives for the whole process; props are
    // copied out before the next call.
    unsafe {
        for i in 0..sys::ggml_backend_dev_count() {
            let device = sys::ggml_backend_dev_get(i);
            let mut props: sys::ggml_backend_dev_props = std::mem::zeroed();
            sys::ggml_backend_dev_get_props(device, &mut props);
            let kind = match props.type_ {
                sys::ggml_backend_dev_type_GGML_BACKEND_DEVICE_TYPE_GPU => DeviceKind::Discrete,
                sys::ggml_backend_dev_type_GGML_BACKEND_DEVICE_TYPE_IGPU => DeviceKind::Integrated,
                _ => continue,
            };
            let name = Some(text(props.description)).filter(|d| !d.is_empty()).unwrap_or_else(|| text(props.name));
            gpus.push(GpuDevice {
                ordinal: gpus.len() as i32,
                name,
                kind,
                free: props.memory_free as u64,
                total: props.memory_total as u64,
            });
        }
    }
    gpus
}
