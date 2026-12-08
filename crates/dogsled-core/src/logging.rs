//! Platform sinks for core diagnostics; these never produce shell effects.
use std::sync::Once;

static INIT: Once = Once::new();

pub(crate) fn init() {
    INIT.call_once(|| {
        // A shell can install its own logger first. Do not replace it or panic.
        #[cfg(target_arch = "wasm32")]
        let _ = console_log::init_with_level(log::Level::Warn);

        #[cfg(target_os = "android")]
        android_logger::init_once(
            android_logger::Config::default()
                .with_tag(env!("CARGO_PKG_NAME"))
                .with_max_level(log::LevelFilter::Warn),
        );

        #[cfg(target_os = "ios")]
        if oslog::OsLogger::new(env!("CARGO_PKG_NAME")).init().is_ok() {
            log::set_max_level(log::LevelFilter::Warn);
        }

        #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
        let _ = env_logger::Builder::new()
            .filter_level(log::LevelFilter::Warn)
            .try_init();
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{cell::RefCell, sync::Once};

    thread_local! {
        static RECORDS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }
    struct Capture;
    impl log::Log for Capture {
        fn enabled(&self, _: &log::Metadata<'_>) -> bool {
            true
        }
        fn log(&self, record: &log::Record<'_>) {
            RECORDS.with_borrow_mut(|records| {
                records.push(format!("{} {}", record.target(), record.args()))
            });
        }
        fn flush(&self) {}
    }
    static LOGGER: Capture = Capture;
    static CAPTURE_INIT: Once = Once::new();

    pub(crate) fn capture() {
        CAPTURE_INIT.call_once(|| {
            log::set_logger(&LOGGER).expect("test logger installs before core initialization");
            log::set_max_level(log::LevelFilter::Warn);
        });
        RECORDS.with_borrow_mut(Vec::clear);
    }

    pub(crate) fn records() -> Vec<String> {
        RECORDS.with_borrow_mut(std::mem::take)
    }

    #[test]
    fn repeated_ffi_initialization_preserves_existing_logger() {
        capture();
        let _first = crate::ffi::CoreFfi::new();
        let _second = crate::ffi::CoreFfi::new();
        log::warn!(target: "core::api_request", "still installed");
        assert_eq!(records(), ["core::api_request still installed"]);
    }
}
