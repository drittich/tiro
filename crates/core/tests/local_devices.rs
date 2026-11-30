use tiro_core::local::devices::{choose_device, ComputeDevice, DeviceKind, GpuDevice};

const GB: u64 = 1 << 30;

fn gpu(ordinal: i32, name: &str, kind: DeviceKind, free_gb: f64) -> GpuDevice {
    GpuDevice { ordinal, name: name.into(), kind, free: (free_gb * GB as f64) as u64, total: 16 * GB }
}

#[test]
fn a_discrete_gpu_is_preferred_over_an_integrated_one_with_more_free_memory() {
    let igpu = gpu(0, "Intel Iris Xe", DeviceKind::Integrated, 12.0);
    let rtx = gpu(1, "NVIDIA GeForce RTX 3060", DeviceKind::Discrete, 8.0);

    assert_eq!(choose_device(&[igpu, rtx.clone()], 2 * GB), ComputeDevice::Gpu(rtx));
}

#[test]
fn of_two_discrete_gpus_the_one_with_more_free_memory_is_chosen() {
    let small = gpu(0, "AMD Radeon RX 6600", DeviceKind::Discrete, 3.0);
    let big = gpu(1, "NVIDIA GeForce RTX 3060", DeviceKind::Discrete, 9.0);

    assert_eq!(choose_device(&[small, big.clone()], 2 * GB), ComputeDevice::Gpu(big));
}

#[test]
fn a_gpu_without_room_for_the_model_is_passed_over_for_one_with_room() {
    // A game holding most of the discrete GPU's memory.
    let busy = gpu(0, "NVIDIA GeForce RTX 3060", DeviceKind::Discrete, 0.2);
    let igpu = gpu(1, "AMD Radeon Graphics", DeviceKind::Integrated, 4.0);

    assert_eq!(choose_device(&[busy, igpu.clone()], 2 * GB), ComputeDevice::Gpu(igpu));
}

#[test]
fn with_no_gpu_that_fits_the_model_it_runs_on_the_cpu() {
    let busy = gpu(0, "NVIDIA GeForce RTX 3060", DeviceKind::Discrete, 0.2);

    assert_eq!(choose_device(&[busy], 2 * GB), ComputeDevice::Cpu);
    assert_eq!(choose_device(&[], 2 * GB), ComputeDevice::Cpu);
}
