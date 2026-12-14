use crate::{
    debug_log,
    hal::UartMaker,
    shared_state::SHARED_STATE,
    video::{VideoDriver, VideoDriverError},
};

mod char_map;
mod smart_audio_vtx_driver;
pub use char_map::OSDSymbol;

trait AnalogVtxDriver {
    async fn first_time_init(&mut self) -> Result<AnalogVtxData, VideoDriverError>;
    async fn apply_settings(
        &mut self,
        channel: VtxChannel,
        target_power: u8,
    ) -> super::VideoDriverResult;
}

use common::shared_objects::{
    AnalogVtxCommunicationStatus, AnalogVtxData, StoredConfig, VtxChannel,
};
use embassy_futures::select::Either;
use embassy_time::Timer;
use smart_audio_vtx_driver::SmartAudioVtxDriver as VtxDriverImpl;

pub struct AnalogVideoDriver {
    vtx_driver: VtxDriverImpl,
    vtx_communication_ok: bool,
    target_channel: VtxChannel,
    first_arm_done: bool,
    low_power: u8,
    high_power: u8,
}

impl VideoDriver for AnalogVideoDriver {
    fn new(uart_maker: impl UartMaker, config: &StoredConfig) -> Self {
        Self {
            vtx_driver: VtxDriverImpl::new(uart_maker),
            target_channel: config.analog_channel,
            high_power: config.analog_vtx_armed_power_dbm,
            low_power: config.analog_vtx_start_power_dbm,
            first_arm_done: false,
            vtx_communication_ok: false,
        }
    }
    async fn first_time_init(&mut self) -> super::VideoDriverResult {
        // Give VTX and OSD chip time to start
        Timer::after_secs(2).await;

        self.init_vtx().await;

        // TODO: init Max7456

        Ok(())
    }

    async fn begin_cycle(
        &mut self,
        _command_state: &crate::shared_state::CommandState,
        armed: bool,
        config: &StoredConfig,
    ) -> super::VideoDriverResult {
        self.first_arm_done |= armed;
        self.low_power = config.analog_vtx_start_power_dbm;
        self.high_power = config.analog_vtx_armed_power_dbm;
        self.target_channel = config.analog_channel;

        let target_power = if self.first_arm_done {
            self.high_power
        } else {
            self.low_power
        };

        if self.vtx_communication_ok {
            self.vtx_driver
                .apply_settings(self.target_channel, target_power)
                .await?;
        }

        Ok(())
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

impl AnalogVideoDriver {
    async fn init_vtx(&mut self) {
        // Wait max 5 seconds for VTX init
        let timeout = Timer::after_secs(5);
        let vtx_init = self.vtx_driver.first_time_init();
        let timeout_select = embassy_futures::select::select(vtx_init, timeout);

        let analog_vtx_data = match timeout_select.await {
            Either::First(Ok(data)) => {
                self.vtx_communication_ok = true;
                data
            }
            Either::First(Err(err)) => {
                debug_log!("Vtx communication init error {:?}", err);
                AnalogVtxCommunicationStatus::CommunicationError.into()
            }
            Either::Second(_) => AnalogVtxCommunicationStatus::CommunicationTimeout.into(),
        };

        SHARED_STATE.set_analog_vtx_data(analog_vtx_data).await;
    }
}
