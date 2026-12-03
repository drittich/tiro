//! The folders and secret store this shell hands the core, chosen once at startup.

use std::sync::OnceLock;

use tiro_core::platform::Platform;

static PLATFORM: OnceLock<Platform> = OnceLock::new();

/// Sets the platform for the rest of the run; only the first call counts.
pub fn init(platform: Platform) {
    let _ = PLATFORM.set(platform);
}

/// The platform given to [`init`], or Linux's if none was.
pub fn get() -> &'static Platform {
    PLATFORM.get_or_init(Platform::linux)
}
