use common::{msp_protocol::displayport::HDZeroResolution, shared_objects::StoredConfig};
use embassy_stm32::{
    mode::Async,
    usart::{Parity, StopBits, UartTx},
};

mod char_map;
mod msp_displayport;

pub use char_map::OSDSymbol;

use crate::{
    hal::UartMaker,
    shared_state::CommandState,
    video::{
        msp_video_driver::msp_displayport::{
            clear_display, draw_display, set_resolution, transmit_fc_variant_inav, transmit_status,
            transmit_sticks, write_string_to_screen,
        },
        VideoDriver, VideoDriverResult,
    },
};

pub struct MspVideoDriver {
    tx: UartTx<'static, Async>,
}

impl VideoDriver for MspVideoDriver {
    fn new(uart_maker: impl UartMaker, _config: &StoredConfig) -> Self {
        let (_, tx) = uart_maker.make_uart(115200, Parity::ParityNone, StopBits::STOP1, false);

        Self { tx }
    }

    async fn begin_cycle(
        &mut self,
        command_state: &CommandState,
        armed: bool,
        _stored_config: &StoredConfig,
    ) -> VideoDriverResult {
        set_resolution(&mut self.tx, HDZeroResolution::HD_5018).await?;
        transmit_fc_variant_inav(&mut self.tx).await?; // Pretend to be INAV - I like the character map
        transmit_sticks(&mut self.tx, command_state).await?;
        transmit_status(&mut self.tx, armed).await?;

        Ok(())
    }

    async fn begin_display_write(&mut self) -> VideoDriverResult {
        clear_display(&mut self.tx).await?;
        Ok(())
    }

    fn top_left_character_coordinates() -> (u8, u8) {
        (0, 2)
    }

    fn bottom_right_character_coordinates() -> (u8, u8) {
        (50, 18)
    }

    async fn write_string_to_coordinates<const STRING_LEN: usize>(
        &mut self,
        row: u8,
        col: u8,
        string: [u8; STRING_LEN],
    ) -> VideoDriverResult {
        write_string_to_screen(&mut self.tx, row, col, string).await?;
        Ok(())
    }

    async fn end_display_write(&mut self) -> VideoDriverResult {
        draw_display(&mut self.tx).await?;
        Ok(())
    }

    async fn first_time_init(&mut self) -> VideoDriverResult {
        Ok(())
    }
}
