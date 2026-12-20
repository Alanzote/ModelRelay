//! Built-in Windows monitor. All driver symbols are optional. No subprocess or PATH lookup.
use modelrelay_monitor::{Monitor, Sample};
use std::{ffi::c_void, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{FILETIME, FreeLibrary, HMODULE},
    System::{
        LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetSystemTimes,
    },
};

pub fn open() -> impl Monitor {
    Windows {
        gpu: Gpu::open(),
        previous: None,
    }
}
struct Windows {
    gpu: Option<Gpu>,
    previous: Option<(u64, u64)>,
}
fn cpu(previous: &mut Option<(u64, u64)>, idle: u64, total: u64) -> Option<f64> {
    let (old_idle, old_total) = previous.replace((idle, total))?;
    let elapsed = total.checked_sub(old_total)?;
    let busy = elapsed.checked_sub(idle.checked_sub(old_idle)?)?;
    (elapsed != 0).then(|| 100.0 * busy as f64 / elapsed as f64)
}
impl Monitor for Windows {
    fn sample(&mut self) -> Sample {
        let mut s = Sample::default();
        let mut times = [FILETIME::default(); 3];
        let [idle, kernel, user] = &mut times;
        // SAFETY: Three distinct writable FILETIMEs.
        if unsafe { GetSystemTimes(idle, kernel, user) } != 0 {
            let [idle, kernel, user] =
                times.map(|t| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64);
            s.system_cpu_pct = cpu(&mut self.previous, idle, kernel + user);
        }
        let mut memory = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: Length matches the writable structure.
        if unsafe { GlobalMemoryStatusEx(&mut memory) } != 0 {
            s.ram_total_bytes = Some(memory.ullTotalPhys);
            s.ram_available_bytes = Some(memory.ullAvailPhys);
        }
        if let Some(gpu) = &self.gpu {
            gpu.sensors.read(gpu.device, &mut s);
        }
        s
    }
}

type Device = *mut c_void;
type Lifecycle = unsafe extern "C" fn() -> i32;
type Lookup = unsafe extern "C" fn(u32, *mut Device) -> i32;
type Read<T> = unsafe extern "C" fn(Device, *mut T) -> i32;
type Indexed = unsafe extern "C" fn(Device, u32, *mut u32) -> i32;
#[derive(Default)]
#[repr(C)]
struct Util {
    gpu: u32,
    memory: u32,
}
#[derive(Default)]
#[repr(C)]
struct Memory {
    total: u64,
    free: u64,
    used: u64,
}

#[derive(Default)]
struct Sensors {
    utilization: Option<Read<Util>>,
    memory: Option<Read<Memory>>,
    pcie: Option<Indexed>,
    power: Option<Read<u32>>,
    temperature: Option<Indexed>,
    clock: Option<Indexed>,
}
impl Sensors {
    fn read(&self, device: Device, s: &mut Sample) {
        // SAFETY: Sensor table and device belong to the same initialized
        // library. Only read outputs from successful NVML calls.
        unsafe {
            let mut util = Util::default();
            let mut mem = Memory::default();
            let mut power = 0;
            s.gpu_index = Some(0);
            if self.utilization.is_some_and(|f| f(device, &mut util) == 0) {
                s.gpu_pct = Some(util.gpu);
                s.gpu_memory_busy_pct = Some(util.memory);
            }
            if self.memory.is_some_and(|f| f(device, &mut mem) == 0) {
                s.gpu_memory_total_bytes = Some(mem.total);
                s.gpu_memory_used_bytes = Some(mem.used);
            }
            if self.power.is_some_and(|f| f(device, &mut power) == 0) {
                s.power_mw = Some(power);
            }
            let get = |f: Option<Indexed>, selector| {
                let mut value = 0;
                (f?(device, selector, &mut value) == 0).then_some(value)
            };
            s.pcie_rx_kb_s = get(self.pcie, 1);
            s.pcie_tx_kb_s = get(self.pcie, 0);
            s.temperature_c = get(self.temperature, 0);
            s.sm_clock_mhz = get(self.clock, 1);
            s.memory_clock_mhz = get(self.clock, 2);
        }
    }
}
struct Library(HMODULE);
impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: Own one successful LoadLibraryExW reference.
        unsafe {
            FreeLibrary(self.0);
        }
    }
}
struct Gpu {
    _lib: Library,
    shutdown: Lifecycle,
    device: Device,
    sensors: Sensors,
}
impl Drop for Gpu {
    fn drop(&mut self) {
        // SAFETY: Balance initialization before dropping the library.
        unsafe {
            (self.shutdown)();
        }
    }
}
impl Gpu {
    fn open() -> Option<Self> {
        // SAFETY: NUL-terminated literal, System32-only search. Each symbol
        // below is paired with its NVML C ABI, including legacy memory v1.
        unsafe {
            let handle = LoadLibraryExW(
                windows_sys::w!("nvml.dll"),
                null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if handle.is_null() {
                return None;
            }
            let lib = Library(handle);
            macro_rules! symbol {
                ($name:literal,$ty:ty) => {
                    GetProcAddress(handle, $name.as_ptr().cast()).map(|f| {
                        std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(f)
                    })
                };
            }
            let init = symbol!(c"nvmlInit_v2", Lifecycle)?;
            let shutdown = symbol!(c"nvmlShutdown", Lifecycle)?;
            let lookup = symbol!(c"nvmlDeviceGetHandleByIndex_v2", Lookup)?;
            if init() != 0 {
                return None;
            }
            let mut gpu = Self {
                _lib: lib,
                shutdown,
                device: null_mut(),
                sensors: Sensors {
                    utilization: symbol!(c"nvmlDeviceGetUtilizationRates", Read<Util>),
                    memory: symbol!(c"nvmlDeviceGetMemoryInfo", Read<Memory>),
                    pcie: symbol!(c"nvmlDeviceGetPcieThroughput", Indexed),
                    power: symbol!(c"nvmlDeviceGetPowerUsage", Read<u32>),
                    temperature: symbol!(c"nvmlDeviceGetTemperature", Indexed),
                    clock: symbol!(c"nvmlDeviceGetClockInfo", Indexed),
                },
            };
            if lookup(0, &mut gpu.device) != 0 || gpu.device.is_null() {
                return None;
            }
            Some(gpu)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cpu_needs_two_valid_observations() {
        let mut previous = None;
        assert_eq!(cpu(&mut previous, 5, 10), None);
        assert_eq!(cpu(&mut previous, 6, 14), Some(75.0));
        assert_eq!(cpu(&mut previous, 6, 14), None);
        assert_eq!(cpu(&mut previous, 1, 2), None);
    }
    #[test]
    fn independent_sensor_failures() {
        unsafe extern "C" fn traffic(_: Device, direction: u32, out: *mut u32) -> i32 {
            // SAFETY: Mock receives a writable output from Sensors::read.
            unsafe {
                *out = 123;
            }
            if direction == 1 { 0 } else { 1 }
        }
        let mut s = Sample::default();
        Sensors::default().read(null_mut(), &mut s);
        assert!(!s.available());
        Sensors {
            pcie: Some(traffic),
            ..Default::default()
        }
        .read(null_mut(), &mut s);
        assert_eq!(s.pcie_rx_kb_s, Some(123));
        assert_eq!(s.pcie_tx_kb_s, None);
        assert!(s.available());
    }
}
