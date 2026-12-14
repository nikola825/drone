#![no_std]

pub mod configurator_protocol;
pub mod crc8;
pub mod debug_logging;
pub mod msp_protocol;
pub mod shared_objects;

pub fn add(left: u64, right: u64) -> u64 {
    left + right
}
