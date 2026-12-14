//! RivaTuner Statistics Server (RTSS) / MSI Afterburner hook opt-out on Windows.
//!
//! Exporting `RTSSHooksCompatibility` initialized to `0` instructs `RTSSHooks64.dll`
//! to skip injecting its FPS/hardware overlay into Bông by default.

#[cfg(target_os = "windows")]
use std::sync::atomic::AtomicU32;

/// Exported PE symbol read by `RTSSHooks64.dll` when deciding whether to hook.
/// `0` opts out of hooking; non-zero allows standard hooking.
#[cfg(target_os = "windows")]
#[unsafe(no_mangle)]
#[used]
pub static RTSSHooksCompatibility: AtomicU32 = AtomicU32::new(0);

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::RTSSHooksCompatibility;
    use std::sync::atomic::Ordering;

    #[test]
    fn rtss_compatibility_defaults_to_opt_out() {
        assert_eq!(RTSSHooksCompatibility.load(Ordering::Acquire), 0);
    }
}
