//! The folders and secret store this shell hands the core, chosen once at startup.

use std::sync::OnceLock;

use tiro_core::keyfile::KeyError;
use tiro_core::platform::Platform;

static PLATFORM: OnceLock<Platform> = OnceLock::new();

/// Sets the platform for the rest of the run; only the first call counts.
pub fn init(platform: Platform) {
    let _ = PLATFORM.set(platform);
}

/// The platform given to [`init`]. Panics if `main` has not called it yet.
pub fn get() -> &'static Platform {
    PLATFORM.get().expect("platform::init must run at startup, before anything reads the platform")
}

/// The OpenRouter key, or why there is no usable one.
pub fn read_key() -> Result<String, KeyError> {
    get().secrets.read_key()
}

#[cfg(test)]
mod tests {
    #[test]
    #[should_panic(expected = "platform::init")]
    fn reading_the_platform_before_init_fails_loudly() {
        super::get();
    }
}
