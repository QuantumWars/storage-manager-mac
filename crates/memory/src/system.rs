//! Memory of the whole Mac, split as Activity Monitor splits it.

use std::ffi::CStr;
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pressure {
    Normal,
    Warning,
    Critical,
}

impl Pressure {
    pub fn label(self) -> &'static str {
        match self {
            Pressure::Normal => "Normal",
            Pressure::Warning => "High",
            Pressure::Critical => "Critical",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct System {
    pub total: u64,
    /// Memory that apps asked for and that macOS can't just drop.
    pub app: u64,
    pub wired: u64,
    /// What the compressed pages take up.
    pub compressed: u64,
    /// Files kept in memory. macOS drops them when an app needs the room.
    pub cached: u64,
    pub free: u64,
    pub swap_used: u64,
    pub pressure: Pressure,
    /// How much macOS considers available, in percent.
    pub available_percent: u32,
}

impl System {
    pub fn used(&self) -> u64 {
        self.app + self.wired + self.compressed
    }
}

fn sysctl<T: Copy>(name: &CStr) -> io::Result<T> {
    let mut value = std::mem::MaybeUninit::<T>::zeroed();
    let mut len = size_of::<T>();
    // SAFETY: `value` has room for `len` bytes, and the name is NUL-terminated.
    let done = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            value.as_mut_ptr().cast(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if done != 0 {
        return Err(io::Error::last_os_error());
    }
    if len != size_of::<T>() {
        return Err(io::Error::other("sysctl gave a value of another size"));
    }
    // SAFETY: the kernel wrote all bytes, and callers use only plain numbers
    // and structs of them.
    Ok(unsafe { value.assume_init() })
}

fn vm() -> io::Result<libc::vm_statistics64> {
    unsafe extern "C" {
        fn mach_host_self() -> libc::mach_port_t;
    }
    let mut vm = std::mem::MaybeUninit::<libc::vm_statistics64>::zeroed();
    let mut count = (size_of::<libc::vm_statistics64>() / size_of::<i32>()) as u32;
    // SAFETY: `count` is the size of `vm` in 32-bit words, as the call wants.
    let done = unsafe {
        libc::host_statistics64(
            mach_host_self(),
            libc::HOST_VM_INFO64,
            vm.as_mut_ptr().cast(),
            &raw mut count,
        )
    };
    if done != 0 {
        return Err(io::Error::other(format!("host_statistics64 returned {done}")));
    }
    // SAFETY: it holds only integers, so zeroes and what the kernel wrote are valid.
    Ok(unsafe { vm.assume_init() })
}

pub fn system() -> io::Result<System> {
    let vm = vm()?;
    let page: u64 = sysctl::<u64>(c"hw.pagesize")?;
    let swap: libc::xsw_usage = sysctl(c"vm.swapusage")?;
    let pages = |n: u32| u64::from(n) * page;
    let purgeable = pages(vm.purgeable_count);
    Ok(System {
        total: sysctl(c"hw.memsize")?,
        app: pages(vm.internal_page_count).saturating_sub(purgeable),
        wired: pages(vm.wire_count),
        compressed: pages(vm.compressor_page_count),
        cached: pages(vm.external_page_count) + purgeable,
        free: pages(vm.free_count.saturating_sub(vm.speculative_count)),
        swap_used: swap.xsu_used,
        pressure: match sysctl::<i32>(c"kern.memorystatus_vm_pressure_level")? {
            4.. => Pressure::Critical,
            2..=3 => Pressure::Warning,
            _ => Pressure::Normal,
        },
        available_percent: sysctl::<i32>(c"kern.memorystatus_level")?.clamp(0, 100) as u32,
    })
}
