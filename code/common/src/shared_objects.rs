use core::str;
use zerocopy::{Immutable, IntoBytes, KnownLayout, TryFromBytes, Unaligned, little_endian};

use crate::{
    configurator_protocol::protocol::Paddable, crc8::crc8_calculate,
    shared_objects::AnalogVtxCommunicationStatus::CommunicationNotAttempted,
};

#[derive(Debug)]
pub enum StoredConfigValidationError {
    ChecksumFailed,
    ValidationError(&'static str),
}

#[allow(dead_code)]
#[derive(
    IntoBytes, Immutable, TryFromBytes, KnownLayout, Unaligned, Clone, Copy, Debug, PartialEq, Eq,
)]
#[repr(u8)]
pub enum MotorDirection {
    Forward,
    Backward,
}

impl core::fmt::Display for MotorDirection {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let string_value = match self {
            MotorDirection::Forward => "Forward",
            MotorDirection::Backward => "Backward",
        };

        write!(f, "{string_value}")
    }
}

#[derive(IntoBytes, Immutable, TryFromBytes, KnownLayout, Unaligned, Clone, Debug, PartialEq)]
#[repr(C)]
pub struct StoredConfig {
    pub checksum: u8,
    pub motor_positions: MotorPositions,
    pub motor_directions: [MotorDirection; 4],
    pub yaw_offset: little_endian::F32,
    pub pitch_offset: little_endian::F32,
    pub roll_offset: little_endian::F32,
    pub analog_channel: VtxChannel,
    pub analog_vtx_armed_power_dbm: u8,
    pub analog_vtx_start_power_dbm: u8,
    pub _unused: [u8; 40],
}

#[derive(IntoBytes, Immutable, TryFromBytes, KnownLayout, Unaligned, Clone, Debug, PartialEq)]
#[repr(C)]
pub struct MotorPositions {
    pub positions: [u8; 4],
}

impl Default for MotorPositions {
    fn default() -> Self {
        Self {
            positions: [0, 1, 2, 3],
        }
    }
}

impl core::ops::IndexMut<MotorPosition> for MotorPositions {
    fn index_mut(&mut self, position: MotorPosition) -> &mut Self::Output {
        &mut self.positions[position as usize]
    }
}

impl core::ops::Index<MotorPosition> for MotorPositions {
    type Output = u8;

    fn index(&self, position: MotorPosition) -> &Self::Output {
        &self.positions[position as usize]
    }
}

impl MotorPositions {
    pub fn get_position_of(&self, motor: u8) -> Option<MotorPosition> {
        MotorPosition::all_values()
            .into_iter()
            .find(|position| self[*position] == motor)
    }
}

impl Default for StoredConfig {
    fn default() -> Self {
        Self {
            checksum: Default::default(),
            motor_positions: Default::default(),
            motor_directions: [MotorDirection::Forward; 4],
            yaw_offset: 0f32.into(),
            pitch_offset: 0f32.into(),
            roll_offset: 0f32.into(),
            analog_channel: VtxChannel::A1,
            analog_vtx_armed_power_dbm: 14, // 25mw typically supported by everything
            analog_vtx_start_power_dbm: 14,
            _unused: [0u8; 40],
        }
    }
}

impl StoredConfig {
    pub fn validate_values(&self) -> Result<(), StoredConfigValidationError> {
        for index1 in MotorPosition::all_values() {
            for index2 in MotorPosition::all_values() {
                if index1 != index2 && self.motor_positions[index1] == self.motor_positions[index2]
                {
                    return Err(StoredConfigValidationError::ValidationError(
                        "Found two equal motor positions",
                    ));
                }
            }
        }

        Ok(())
    }

    pub fn validate(&self) -> Result<(), StoredConfigValidationError> {
        if !self.valid_checksum() {
            return Err(StoredConfigValidationError::ChecksumFailed);
        }

        self.validate_values()?;

        Ok(())
    }

    pub fn update_checksum(&mut self) {
        let bytes = self.as_bytes();
        let checksum = crc8_calculate(&bytes[1..]);

        self.checksum = checksum;
    }

    pub fn valid_checksum(&self) -> bool {
        let bytes = self.as_bytes();
        let checksum = crc8_calculate(&bytes[1..]);

        self.checksum == checksum
    }

    pub fn get_direction_of(&self, motor: u8) -> MotorDirection {
        self.motor_directions[motor as usize]
    }

    pub fn set_direction_of(&mut self, motor: u8, direction: MotorDirection) {
        self.motor_directions[motor as usize] = direction;
    }
}

#[allow(dead_code)]
#[derive(IntoBytes, Immutable, TryFromBytes, KnownLayout, Unaligned, Clone, Copy, Debug)]
#[repr(u8)]
pub enum InitStatus {
    ImuInitFail,
    ConfigReadFail,
    FlightControlInProgress,
}

#[allow(dead_code)]
#[derive(
    IntoBytes, Immutable, TryFromBytes, KnownLayout, Unaligned, Clone, Copy, Debug, PartialEq,
)]
#[repr(u8)]
pub enum MotorPosition {
    FrontLeft = 0,
    FrontRight = 1,
    RearLeft = 2,
    RearRight = 3,
}

impl MotorPosition {
    pub fn all_values() -> [Self; 4] {
        [
            MotorPosition::FrontLeft,
            MotorPosition::FrontRight,
            MotorPosition::RearLeft,
            MotorPosition::RearRight,
        ]
    }

    fn as_str(&self) -> &'static str {
        match self {
            MotorPosition::FrontLeft => "Front left",
            MotorPosition::FrontRight => "Front right",
            MotorPosition::RearLeft => "Rear left",
            MotorPosition::RearRight => "Rear right",
        }
    }
}

impl core::fmt::Display for MotorPosition {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let string_value = self.as_str();

        write!(f, "{string_value}")
    }
}

pub const LOG_LINE_SIZE: usize = 64;

#[allow(dead_code)]
#[derive(
    IntoBytes, Immutable, TryFromBytes, KnownLayout, Unaligned, Clone, Copy, Debug, PartialEq,
)]
#[repr(C)]
pub struct DebugLog {
    pub line: [u8; LOG_LINE_SIZE],
}

impl Default for DebugLog {
    fn default() -> Self {
        Self {
            line: [0u8; LOG_LINE_SIZE],
        }
    }
}

impl DebugLog {
    pub const fn new() -> Self {
        Self {
            line: [0u8; LOG_LINE_SIZE],
        }
    }

    pub fn is_empty(&self) -> bool {
        self.line[0] == 0
    }

    pub fn as_str(&self) -> &str {
        let terminator_index = self.line.iter().position(|x| *x == 0);
        if let Some(terminator_index) = terminator_index {
            str::from_utf8(&self.line[..terminator_index]).unwrap_or("#INVALID UTF8 STRING#")
        } else {
            "#INVALID TERMINATOR#"
        }
    }
}

use core::fmt;

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    IntoBytes,
    Immutable,
    TryFromBytes,
    Unaligned,
    KnownLayout,
)]
#[repr(u8)]
pub enum VtxChannel {
    // Band A
    A1,
    A2,
    A3,
    A4,
    A5,
    A6,
    A7,
    A8,

    // Band B
    B1,
    B2,
    B3,
    B4,
    B5,
    B6,
    B7,
    B8,

    // Band E
    E1,
    E2,
    E3,
    E4,
    E5,
    E6,
    E7,
    E8,

    // Band F
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,

    // Raceband
    R1,
    R2,
    R3,
    R4,
    R5,
    R6,
    R7,
    R8,

    // Lowrace
    L1,
    L2,
    L3,
    L4,
    L5,
    L6,
    L7,
    L8,
}

impl VtxChannel {
    /// Returns all possible channel values.
    pub const fn all() -> &'static [Self] {
        &[
            Self::A1,
            Self::A2,
            Self::A3,
            Self::A4,
            Self::A5,
            Self::A6,
            Self::A7,
            Self::A8,
            Self::B1,
            Self::B2,
            Self::B3,
            Self::B4,
            Self::B5,
            Self::B6,
            Self::B7,
            Self::B8,
            Self::E1,
            Self::E2,
            Self::E3,
            Self::E4,
            Self::E5,
            Self::E6,
            Self::E7,
            Self::E8,
            Self::F1,
            Self::F2,
            Self::F3,
            Self::F4,
            Self::F5,
            Self::F6,
            Self::F7,
            Self::F8,
            Self::R1,
            Self::R2,
            Self::R3,
            Self::R4,
            Self::R5,
            Self::R6,
            Self::R7,
            Self::R8,
            Self::L1,
            Self::L2,
            Self::L3,
            Self::L4,
            Self::L5,
            Self::L6,
            Self::L7,
            Self::L8,
        ]
    }

    /// Returns the short channel identifier (e.g., "A1", "R8").
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::A1 => "A1",
            Self::A2 => "A2",
            Self::A3 => "A3",
            Self::A4 => "A4",
            Self::A5 => "A5",
            Self::A6 => "A6",
            Self::A7 => "A7",
            Self::A8 => "A8",

            Self::B1 => "B1",
            Self::B2 => "B2",
            Self::B3 => "B3",
            Self::B4 => "B4",
            Self::B5 => "B5",
            Self::B6 => "B6",
            Self::B7 => "B7",
            Self::B8 => "B8",

            Self::E1 => "E1",
            Self::E2 => "E2",
            Self::E3 => "E3",
            Self::E4 => "E4",
            Self::E5 => "E5",
            Self::E6 => "E6",
            Self::E7 => "E7",
            Self::E8 => "E8",

            Self::F1 => "F1",
            Self::F2 => "F2",
            Self::F3 => "F3",
            Self::F4 => "F4",
            Self::F5 => "F5",
            Self::F6 => "F6",
            Self::F7 => "F7",
            Self::F8 => "F8",

            Self::R1 => "R1",
            Self::R2 => "R2",
            Self::R3 => "R3",
            Self::R4 => "R4",
            Self::R5 => "R5",
            Self::R6 => "R6",
            Self::R7 => "R7",
            Self::R8 => "R8",

            Self::L1 => "L1",
            Self::L2 => "L2",
            Self::L3 => "L3",
            Self::L4 => "L4",
            Self::L5 => "L5",
            Self::L6 => "L6",
            Self::L7 => "L7",
            Self::L8 => "L8",
        }
    }

    /// Returns the frequency in MHz for the given band and channel.
    pub const fn frequency_mhz(&self) -> u16 {
        match self {
            // Band A
            Self::A1 => 5865,
            Self::A2 => 5845,
            Self::A3 => 5825,
            Self::A4 => 5805,
            Self::A5 => 5785,
            Self::A6 => 5765,
            Self::A7 => 5745,
            Self::A8 => 5725,

            // Band B
            Self::B1 => 5733,
            Self::B2 => 5752,
            Self::B3 => 5771,
            Self::B4 => 5790,
            Self::B5 => 5809,
            Self::B6 => 5828,
            Self::B7 => 5847,
            Self::B8 => 5866,

            // Band E
            Self::E1 => 5705,
            Self::E2 => 5685,
            Self::E3 => 5665,
            Self::E4 => 5645,
            Self::E5 => 5885,
            Self::E6 => 5905,
            Self::E7 => 5925,
            Self::E8 => 5945,

            // Band F
            Self::F1 => 5740,
            Self::F2 => 5760,
            Self::F3 => 5780,
            Self::F4 => 5800,
            Self::F5 => 5820,
            Self::F6 => 5840,
            Self::F7 => 5860,
            Self::F8 => 5880,

            // Raceband
            Self::R1 => 5658,
            Self::R2 => 5695,
            Self::R3 => 5732,
            Self::R4 => 5769,
            Self::R5 => 5806,
            Self::R6 => 5843,
            Self::R7 => 5880,
            Self::R8 => 5917,

            // Lowrace
            Self::L1 => 5362,
            Self::L2 => 5399,
            Self::L3 => 5436,
            Self::L4 => 5473,
            Self::L5 => 5510,
            Self::L6 => 5547,
            Self::L7 => 5584,
            Self::L8 => 5621,
        }
    }
}

impl fmt::Display for VtxChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({} MHz)", self.as_str(), self.frequency_mhz())
    }
}

#[derive(
    IntoBytes, Immutable, TryFromBytes, KnownLayout, Unaligned, Clone, Debug, PartialEq, Default,
)]
#[repr(u8)]
pub enum AnalogVtxCommunicationStatus {
    #[default]
    CommunicationNotAttempted,
    AnalogVideoNotBuilt,
    CommunicationTimeout,
    CommunicationError,
    Ok,
}

impl AnalogVtxCommunicationStatus {
    pub fn might_change(&self) -> bool {
        matches!(*self, CommunicationNotAttempted)
    }
}

#[derive(
    IntoBytes, Immutable, TryFromBytes, KnownLayout, Unaligned, Clone, Debug, PartialEq, Default,
)]
#[repr(C)]
pub struct AnalogVtxData {
    pub communication_status: AnalogVtxCommunicationStatus,
    pub available_power_level_count: u8,
    pub available_power_levels: [u8; 16],
}

impl AnalogVtxData {
    pub const fn new() -> Self {
        AnalogVtxData {
            communication_status: AnalogVtxCommunicationStatus::CommunicationNotAttempted,
            available_power_level_count: 0,
            available_power_levels: [0u8; 16],
        }
    }
}

impl From<AnalogVtxCommunicationStatus> for AnalogVtxData {
    fn from(value: AnalogVtxCommunicationStatus) -> Self {
        Self {
            communication_status: value,
            available_power_level_count: 0,
            ..Default::default()
        }
    }
}

impl Paddable for AnalogVtxData {}

impl fmt::Display for AnalogVtxData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        #[allow(unused_imports)]
        use num_traits::Float;

        match self.communication_status {
            AnalogVtxCommunicationStatus::Ok => {
                write!(f, "Supported VTX power levels: ").unwrap();
                let mut levels_to_display = self.available_power_level_count as usize;
                // Some VTXs have first level set as zero, and that one's not counted in the total
                if levels_to_display > 0 && self.available_power_levels[0] == 0 {
                    levels_to_display += 1;
                }

                let levels_to_display = levels_to_display.min(self.available_power_levels.len());

                for (i, dbm) in self
                    .available_power_levels
                    .iter()
                    .take(levels_to_display)
                    .enumerate()
                {
                    if i > 0 {
                        write!(f, ", ")?;
                    }

                    let mw = 10f32.powf((*dbm as f32) / 10f32).floor() as u32;

                    write!(f, "{dbm} dBm ({mw} mW)")?;
                }
                Ok(())
            }
            AnalogVtxCommunicationStatus::CommunicationNotAttempted => {
                write!(f, "Communication not attempted")
            }
            AnalogVtxCommunicationStatus::AnalogVideoNotBuilt => {
                write!(f, "Analog video not built")
            }
            AnalogVtxCommunicationStatus::CommunicationTimeout => {
                write!(f, "Communication timeout")
            }
            AnalogVtxCommunicationStatus::CommunicationError => {
                write!(f, "Communication error")
            }
        }
    }
}
