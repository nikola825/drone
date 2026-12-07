use crate::{hal::UartMaker, video::VideoDriver};

mod char_map;
mod smart_audio_vtx_driver;
pub use char_map::OSDSymbol;

trait AnalogVtxDriver {
    async fn first_time_init(&mut self) -> super::VideoDriverResult;
    async fn apply_settings(
        &mut self,
        channel: VtxChannel,
        target_power: u8,
    ) -> super::VideoDriverResult;
}

use common::shared_objects::{StoredConfig, VtxChannel};
use smart_audio_vtx_driver::SmartAudioVtxDriver as VtxDriverImpl;

pub struct AnalogVideoDriver {
    vtx_driver: VtxDriverImpl,
    target_channel: VtxChannel,
    target_power: u8,
    high_power: u8,
}

impl VideoDriver for AnalogVideoDriver {
    fn new(uart_maker: impl UartMaker, config: &StoredConfig) -> Self {
        Self {
            vtx_driver: VtxDriverImpl::new(uart_maker),
            target_channel: config.analog_channel,
            high_power: config.analog_vtx_power_dbm,
            target_power: config.analog_vtx_low_power_dbm,
        }
    }
    async fn first_time_init(&mut self) -> super::VideoDriverResult {
        self.vtx_driver.first_time_init().await
    }

    async fn begin_cycle(
        &mut self,
        _command_state: &crate::shared_state::CommandState,
        armed: bool,
    ) -> super::VideoDriverResult {
        if armed {
            self.target_power = self.high_power;
        }
        self.vtx_driver
            .apply_settings(self.target_channel, self.target_power)
            .await
    }

    async fn begin_display_write(&mut self) -> super::VideoDriverResult {
        Ok(())
    }

    fn top_left_character_coordinates() -> (u8, u8) {
        (0, 0)
    }

    fn bottom_right_character_coordinates() -> (u8, u8) {
        (10, 10)
    }

    async fn write_string_to_coordinates<const STRING_LEN: usize>(
        &mut self,
        _row: u8,
        _col: u8,
        _string: [u8; STRING_LEN],
    ) -> super::VideoDriverResult {
        Ok(())
    }

    async fn end_display_write(&mut self) -> super::VideoDriverResult {
        Ok(())
    }
}
