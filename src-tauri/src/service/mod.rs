//! Services orchestrate domain logic and process execution. They depend on the
//! `ProcessRunner` trait only, so they are tested with the fake runner.

pub mod connection;
pub mod devices;
pub mod recent;
pub mod settings;
pub mod wifi;
