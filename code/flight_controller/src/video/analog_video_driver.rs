use crate::{hal::UartMaker, video::VideoDriver};

mod char_map;
mod smart_audio_vtx_driver;
pub use char_map::OSDSymbol;

trait AnalogVtxDriver {
    async fn first_time_init(&mut self) -> super::VideoDriverResult;
    async fn apply_settings(
        &mut self,
        command_state: &crate::shared_state::CommandState,
        armed: bool,
    ) -> super::VideoDriverResult;
}

use smart_audio_vtx_driver::SmartAudioVtxDriver as VtxDriverImpl;

pub struct AnalogVideoDriver {
    vtx_driver: VtxDriverImpl,
}

impl AnalogVideoDriver {
    pub fn new(uart_maker: impl UartMaker) -> Self {
        Self {
            vtx_driver: VtxDriverImpl::new(uart_maker),
        }
    }
}

impl VideoDriver for AnalogVideoDriver {
    async fn first_time_init(&mut self) -> super::VideoDriverResult {
        self.vtx_driver.first_time_init().await
    }

    async fn begin_cycle(
        &mut self,
        command_state: &crate::shared_state::CommandState,
        armed: bool,
    ) -> super::VideoDriverResult {
        self.vtx_driver.apply_settings(command_state, armed).await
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
