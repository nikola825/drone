#[cfg(feature = "debug-logging")]
#[macro_export]
macro_rules! debug_log {
    ($($arg:tt)*) => {{
        use $crate::shared_state::SHARED_STATE;
        SHARED_STATE.write_log_fmt(format_args!($($arg)*)).await;
    }};
}

#[cfg(not(feature = "debug-logging"))]
#[macro_export]
macro_rules! debug_log {
    ($($arg:tt)*) => {
        #[allow(clippy::no_effect)]
        ($($arg)*);
    };
}
