//! Pure domain logic: no I/O, no processes, fully unit-tested.

pub mod adb_parser;
pub mod adb_wifi;
pub mod backoff;
pub mod connection_fsm;
pub mod diagnostics;
pub mod errors;
pub mod hotkey;
pub mod redact;
pub mod scrcpy_args;
pub mod scrcpy_output;
pub mod session_guard;
pub mod settings;
pub mod validate;
