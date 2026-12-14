use common::shared_objects::{AnalogVtxData, VtxChannel};
use embassy_stm32::{
    mode::Async,
    usart::{Parity, StopBits, UartRx, UartTx},
};

use crate::{
    debug_log,
    hal::UartMaker,
    video::{analog_video_driver::AnalogVtxDriver, VideoDriverError, VideoDriverResult},
};

const STATE_MACHINE_REPEATS: u8 = 2;

use core::mem::offset_of;

use embedded_io_async::Write;
use zerocopy::{big_endian, Immutable, IntoBytes, KnownLayout, TryFromBytes, Unaligned};

#[allow(dead_code)]
#[derive(Clone, Copy, IntoBytes, TryFromBytes, Immutable, KnownLayout, Unaligned, Debug)]
#[repr(u8)]
pub enum Command {
    GetSettingsV1 = 0x01,
    GetSettingsV21Response = 0x11,
    SetPower = 0x02,
    SetChannel = 0x03,
    SetFrequency = 0x04,
    SetMode = 0x05,
}

pub trait SmartAudioPayload: Sized + IntoBytes + Immutable + KnownLayout + Unaligned {
    fn get_command(&self) -> Command;
}

#[derive(Clone, Copy, IntoBytes, TryFromBytes, Immutable, KnownLayout, Unaligned, Debug)]
#[repr(C)]
struct SmartAudioHeader {
    start: [u8; 2],
    command: u8,
    length: u8,
}

impl SmartAudioHeader {
    pub fn new<Payload: SmartAudioPayload>(payload: &Payload) -> Self {
        Self {
            start: [0xaa, 0x55],
            command: ((payload.get_command() as u8) << 1) | 1,
            length: size_of::<Payload>() as u8,
        }
    }

    pub fn validate(&self) -> Result<Command, VideoDriverError> {
        if self.start[0] != 0xaa || self.start[1] != 0x55 {
            Err(VideoDriverError::MalformedResponseError(
                "Bad sync bytes from VTX",
            ))
        } else {
            let command_bytes = [self.command];
            let command_result = Command::try_read_from_bytes(&command_bytes);
            match command_result {
                Ok(command) => Ok(command),
                Err(_) => Err(VideoDriverError::MalformedResponseError("Bad command byte")),
            }
        }
    }
}

#[derive(Clone, Copy, IntoBytes, TryFromBytes, Immutable, KnownLayout, Unaligned)]
#[repr(C)]
struct SmartAudioMessage<Payload: SmartAudioPayload> {
    header: SmartAudioHeader,
    payload: Payload,
    crc: u8,
}

impl<Payload: SmartAudioPayload> From<Payload> for SmartAudioMessage<Payload> {
    fn from(payload: Payload) -> Self {
        let mut message = Self {
            header: SmartAudioHeader::new(&payload),
            payload,
            crc: 0,
        };

        let message_bytes = message.as_bytes();
        let crc_part_length = offset_of!(Self, crc);
        let crc_part = &message_bytes[0..crc_part_length];
        let crc = crc8(crc_part);

        message.crc = crc;

        message
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, IntoBytes, TryFromBytes, Immutable, KnownLayout, Unaligned)]
#[repr(C)]
pub struct GetSettingsMessage {}

impl SmartAudioPayload for GetSettingsMessage {
    fn get_command(&self) -> Command {
        Command::GetSettingsV1
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, IntoBytes, TryFromBytes, Immutable, KnownLayout, Unaligned)]
#[repr(u8)]
pub enum PitModeSetting {
    On = 0x01,
    Off = 0x04,
}

impl SmartAudioPayload for PitModeSetting {
    fn get_command(&self) -> Command {
        Command::SetMode
    }
}

#[derive(Clone, Copy, IntoBytes, TryFromBytes, Immutable, KnownLayout, Unaligned)]
#[repr(C)]
pub struct SetChannelMessage {
    pub channel: VtxChannel,
}

impl SmartAudioPayload for SetChannelMessage {
    fn get_command(&self) -> Command {
        Command::SetChannel
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, IntoBytes, TryFromBytes, Immutable, KnownLayout, Unaligned)]
#[repr(C)]
pub struct SetFrequencyMessage {
    pub frequency: big_endian::U16,
}

impl SmartAudioPayload for SetFrequencyMessage {
    fn get_command(&self) -> Command {
        Command::SetFrequency
    }
}

#[derive(Clone, Copy, IntoBytes, TryFromBytes, Immutable, KnownLayout, Unaligned)]
#[repr(C)]
pub struct SetPowerMessage {
    power: u8,
}

impl SmartAudioPayload for SetPowerMessage {
    fn get_command(&self) -> Command {
        Command::SetPower
    }
}

impl SetPowerMessage {
    pub fn new(power: u8) -> Self {
        Self {
            power: (power | 0x80),
        }
    }
}

#[derive(Clone, Copy, IntoBytes, TryFromBytes, Immutable, KnownLayout, Unaligned, Debug)]
#[repr(C)]
pub struct GetConfigResponsePayload {
    selected_channel: VtxChannel,
    current_power_level: u8,
    operation_mode: u8,
    frequency: big_endian::U16,
    current_power_dbm: u8,
    ammount_of_power_levels: u8,
    power_levels: [u8; 16],
}

pub async fn send_message<Message: SmartAudioPayload>(
    uart: &mut UartTx<'static, Async>,
    message: Message,
) -> Result<(), embassy_stm32::usart::Error> {
    let message = SmartAudioMessage::from(message);

    uart.write_all(message.as_bytes()).await
}

const CRC8TAB: [u8; 256] = [
    0x00, 0xD5, 0x7F, 0xAA, 0xFE, 0x2B, 0x81, 0x54, 0x29, 0xFC, 0x56, 0x83, 0xD7, 0x02, 0xA8, 0x7D,
    0x52, 0x87, 0x2D, 0xF8, 0xAC, 0x79, 0xD3, 0x06, 0x7B, 0xAE, 0x04, 0xD1, 0x85, 0x50, 0xFA, 0x2F,
    0xA4, 0x71, 0xDB, 0x0E, 0x5A, 0x8F, 0x25, 0xF0, 0x8D, 0x58, 0xF2, 0x27, 0x73, 0xA6, 0x0C, 0xD9,
    0xF6, 0x23, 0x89, 0x5C, 0x08, 0xDD, 0x77, 0xA2, 0xDF, 0x0A, 0xA0, 0x75, 0x21, 0xF4, 0x5E, 0x8B,
    0x9D, 0x48, 0xE2, 0x37, 0x63, 0xB6, 0x1C, 0xC9, 0xB4, 0x61, 0xCB, 0x1E, 0x4A, 0x9F, 0x35, 0xE0,
    0xCF, 0x1A, 0xB0, 0x65, 0x31, 0xE4, 0x4E, 0x9B, 0xE6, 0x33, 0x99, 0x4C, 0x18, 0xCD, 0x67, 0xB2,
    0x39, 0xEC, 0x46, 0x93, 0xC7, 0x12, 0xB8, 0x6D, 0x10, 0xC5, 0x6F, 0xBA, 0xEE, 0x3B, 0x91, 0x44,
    0x6B, 0xBE, 0x14, 0xC1, 0x95, 0x40, 0xEA, 0x3F, 0x42, 0x97, 0x3D, 0xE8, 0xBC, 0x69, 0xC3, 0x16,
    0xEF, 0x3A, 0x90, 0x45, 0x11, 0xC4, 0x6E, 0xBB, 0xC6, 0x13, 0xB9, 0x6C, 0x38, 0xED, 0x47, 0x92,
    0xBD, 0x68, 0xC2, 0x17, 0x43, 0x96, 0x3C, 0xE9, 0x94, 0x41, 0xEB, 0x3E, 0x6A, 0xBF, 0x15, 0xC0,
    0x4B, 0x9E, 0x34, 0xE1, 0xB5, 0x60, 0xCA, 0x1F, 0x62, 0xB7, 0x1D, 0xC8, 0x9C, 0x49, 0xE3, 0x36,
    0x19, 0xCC, 0x66, 0xB3, 0xE7, 0x32, 0x98, 0x4D, 0x30, 0xE5, 0x4F, 0x9A, 0xCE, 0x1B, 0xB1, 0x64,
    0x72, 0xA7, 0x0D, 0xD8, 0x8C, 0x59, 0xF3, 0x26, 0x5B, 0x8E, 0x24, 0xF1, 0xA5, 0x70, 0xDA, 0x0F,
    0x20, 0xF5, 0x5F, 0x8A, 0xDE, 0x0B, 0xA1, 0x74, 0x09, 0xDC, 0x76, 0xA3, 0xF7, 0x22, 0x88, 0x5D,
    0xD6, 0x03, 0xA9, 0x7C, 0x28, 0xFD, 0x57, 0x82, 0xFF, 0x2A, 0x80, 0x55, 0x01, 0xD4, 0x7E, 0xAB,
    0x84, 0x51, 0xFB, 0x2E, 0x7A, 0xAF, 0x05, 0xD0, 0xAD, 0x78, 0xD2, 0x07, 0x53, 0x86, 0x2C, 0xF9,
];

fn crc8(data: &[u8]) -> u8 {
    let mut crc = 0;
    for x in data {
        let index = crc ^ (*x);
        crc = CRC8TAB[index as usize];
    }
    crc
}

enum VtxSettingStateMachine {
    Channel(u8),
    Power(u8),
    PitMode(u8),
}

impl VtxSettingStateMachine {
    pub async fn apply_and_advance(
        &mut self,
        tx: &mut UartTx<'static, Async>,
        target_channel: VtxChannel,
        target_power: u8,
    ) -> VideoDriverResult {
        debug_log!("Apply {:?} {}", target_channel, target_power);
        let next = match self {
            Self::Channel(repeats) => {
                send_message(
                    tx,
                    SetChannelMessage {
                        channel: target_channel,
                    },
                )
                .await?;
                if *repeats > 0 {
                    Self::Channel(*repeats - 1)
                } else {
                    Self::Power(STATE_MACHINE_REPEATS)
                }
            }
            Self::Power(repeats) => {
                send_message(tx, SetPowerMessage::new(target_power)).await?;
                if *repeats > 0 {
                    Self::Power(*repeats - 1)
                } else {
                    Self::PitMode(STATE_MACHINE_REPEATS)
                }
            }
            Self::PitMode(repeats) => {
                send_message(tx, PitModeSetting::Off).await?;
                if *repeats > 0 {
                    Self::PitMode(*repeats - 1)
                } else {
                    Self::Channel(STATE_MACHINE_REPEATS)
                }
            }
        };
        *self = next;

        Ok(())
    }
}

pub struct SmartAudioVtxDriver {
    tx: UartTx<'static, Async>,
    rx: UartRx<'static, Async>,
    state: VtxSettingStateMachine,
}

impl SmartAudioVtxDriver {
    pub fn new(uart_maker: impl UartMaker) -> Self {
        let (rx, tx) =
            uart_maker.make_half_duplex_on_rx(4800, Parity::ParityNone, StopBits::STOP2, true);

        Self {
            tx,
            rx,
            state: VtxSettingStateMachine::Channel(STATE_MACHINE_REPEATS),
        }
    }

    async fn attempt_vtx_communication(&mut self) -> Result<AnalogVtxData, VideoDriverError> {
        debug_log!("About to get config");
        send_message(&mut self.tx, GetSettingsMessage {}).await?;

        let mut response_header = [0u8; size_of::<SmartAudioHeader>()];
        self.rx.read(&mut response_header).await?;

        let header = SmartAudioHeader::try_read_from_bytes(&response_header);

        let header = match header {
            Ok(header) => header,
            Err(_) => {
                return Err(VideoDriverError::MalformedResponseError(
                    "Could not parse SmartAudio header",
                ));
            }
        };

        let command = header.validate()?;

        if matches!(command, Command::GetSettingsV21Response) {
            let mut payload = [0u8; size_of::<GetConfigResponsePayload>()];
            let bytes_to_read = payload.len().min(header.length as usize);
            self.rx.read(&mut payload[..bytes_to_read]).await?;

            let response = GetConfigResponsePayload::try_read_from_bytes(&payload);

            match response {
                Ok(payload) => Ok(AnalogVtxData {
                    available_power_level_count: payload.ammount_of_power_levels,
                    available_power_levels: payload.power_levels,
                    communication_status: common::shared_objects::AnalogVtxCommunicationStatus::Ok,
                }),
                Err(_) => Err(VideoDriverError::MalformedResponseError(
                    "Failed to parse config response",
                )),
            }
        } else {
            Err(VideoDriverError::MalformedResponseError(
                "Smart audio GetSettings did not return a 2.1 response",
            ))
        }
    }
}

impl AnalogVtxDriver for SmartAudioVtxDriver {
    async fn first_time_init(&mut self) -> Result<AnalogVtxData, VideoDriverError> {
        debug_log!("Smart audio init");
        self.attempt_vtx_communication().await
    }

    async fn apply_settings(
        &mut self,
        channel: VtxChannel,
        target_power: u8,
    ) -> crate::video::VideoDriverResult {
        self.state
            .apply_and_advance(&mut self.tx, channel, target_power)
            .await
    }
}
