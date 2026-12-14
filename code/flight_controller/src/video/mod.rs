use common::shared_objects::StoredConfig;
use embassy_executor::SendSpawner;

#[cfg(feature = "msp-video")]
mod msp_video_driver;
#[cfg(feature = "msp-video")]
use msp_video_driver::{MspVideoDriver as VideoDriverImpl, OSDSymbol};

#[cfg(feature = "analog-video")]
mod analog_video_driver;
#[cfg(feature = "analog-video")]
use analog_video_driver::{AnalogVideoDriver as VideoDriverImpl, OSDSymbol};

use num_traits::float::FloatCore;

#[allow(dead_code)]
#[derive(Debug)]
enum VideoDriverError {
    UartError(embassy_stm32::usart::Error),
    MalformedResponseError(&'static str),
}

impl From<embassy_stm32::usart::Error> for VideoDriverError {
    fn from(value: embassy_stm32::usart::Error) -> Self {
        Self::UartError(value)
    }
}

type VideoDriverResult = Result<(), VideoDriverError>;

trait VideoDriver {
    fn new(uart: impl UartMaker, config: &StoredConfig) -> Self;
    async fn first_time_init(&mut self) -> VideoDriverResult;
    async fn begin_cycle(
        &mut self,
        command_state: &CommandState,
        armed: bool,
        stored_config: &StoredConfig,
    ) -> VideoDriverResult;
    async fn begin_display_write(&mut self) -> VideoDriverResult;
    fn top_left_character_coordinates() -> (u8, u8);
    fn bottom_right_character_coordinates() -> (u8, u8);
    async fn write_string_to_coordinates<const STRING_LEN: usize>(
        &mut self,
        row: u8,
        col: u8,
        string: [u8; STRING_LEN],
    ) -> VideoDriverResult;
    async fn end_display_write(&mut self) -> VideoDriverResult;
}

use embassy_time::{Duration, Instant, Timer};

use crate::{
    debug_log,
    gps::{GPSState, SpherePosition},
    hal::{OptionalOutput, UartMaker},
    navigation_utils::HeadingOffset,
    shared_state::{CommandState, SHARED_STATE},
};

pub trait IntegerStringPrinting {
    fn print_integer_value(&mut self, value: impl Into<u16>);
    fn print_integer_value_keep_leading_zeros(&mut self, value: impl Into<u16>);
}

impl IntegerStringPrinting for [u8] {
    fn print_integer_value(&mut self, value: impl Into<u16>) {
        let mut value: u16 = value.into();
        let mut rightmost_digit = true;

        for character in self.iter_mut().rev() {
            if !rightmost_digit && value == 0 {
                *character = OSDSymbol::Blank.into();
            } else {
                *character = b'0' + (value % 10) as u8;
                value /= 10;
                rightmost_digit = false;
            }
        }
    }

    fn print_integer_value_keep_leading_zeros(&mut self, value: impl Into<u16>) {
        let mut value: u16 = value.into();

        for character in self.iter_mut().rev() {
            *character = b'0' + (value % 10) as u8;

            value /= 10;
        }
    }
}

struct ColumnPositionTracker {
    current_row: u8,
    column: u8,
}

impl ColumnPositionTracker {
    fn new(column: u8, initial_row: u8) -> Self {
        Self {
            current_row: initial_row,
            column,
        }
    }

    fn get_next_row(&mut self) -> u8 {
        let row = self.current_row;
        self.current_row += 1;
        row
    }
}

async fn add_string_to_column<const STRING_LEN: usize>(
    driver: &mut VideoDriverImpl,
    position_tracker: &mut ColumnPositionTracker,
    data: [u8; STRING_LEN],
) -> VideoDriverResult {
    let col = position_tracker.column;
    let row = position_tracker.get_next_row();

    driver.write_string_to_coordinates(row, col, data).await?;

    Ok(())
}

fn float_to_byte_string(
    value: f32,
    symbol_character: OSDSymbol,
    unit_character: OSDSymbol,
) -> [u8; 7] {
    let mut returned_string: [u8; 7] = [
        symbol_character.into(),
        b'_',
        b'_',
        b'.',
        b'_',
        b'_',
        unit_character.into(),
    ];

    let value = (value * 100f32).round() as i32;
    let value = value.clamp(0, 9999) as u16;

    returned_string[4..6].print_integer_value_keep_leading_zeros(value);
    returned_string[3] = b'.';
    returned_string[1..3].print_integer_value(value / 100);

    returned_string
}

fn uint8_to_byte_string(
    value: u8,
    symbol_character: OSDSymbol,
    unit_character: OSDSymbol,
) -> [u8; 5] {
    let mut returned_string: [u8; 5] = [
        symbol_character.into(),
        b'_',
        b'_',
        b'_',
        unit_character.into(),
    ];

    returned_string[1..4].print_integer_value(value);

    returned_string
}

fn uint16_to_byte_string(value: u16, symbol_character: OSDSymbol) -> [u8; 5] {
    let mut returned_string: [u8; 5] = [symbol_character.into(), b'_', b'_', b'_', b'_'];

    returned_string[1..5].print_integer_value(value);

    returned_string
}

fn heading_offset_to_string(offset: HeadingOffset, symbol_character: OSDSymbol) -> [u8; 6] {
    let (offset, left_symbol, right_symbol) = match offset {
        HeadingOffset::CounterClockwise(offset) => (offset, OSDSymbol::ArrowLeft, OSDSymbol::Blank),
        HeadingOffset::Clockwise(offset) => (offset, OSDSymbol::Blank, OSDSymbol::ArrowRight),
    };

    let mut returned_string: [u8; 6] = [
        symbol_character.into(),
        left_symbol.into(),
        b'_',
        b'_',
        b'_',
        right_symbol.into(),
    ];

    returned_string[2..5].print_integer_value(offset);

    returned_string
}

fn duration_to_string(duration: &Duration) -> [u8; 5] {
    let mut duration_string: [u8; 5] = [b'0', b'0', b':', b'0', b'0'];

    let minutes = duration.as_secs() / 60;
    let seconds = duration.as_secs() % 60;

    duration_string[3..5].print_integer_value_keep_leading_zeros(seconds as u16);
    duration_string[0..2].print_integer_value_keep_leading_zeros(minutes as u16);

    duration_string
}

async fn draw_status_osd(
    controller: &mut VideoDriverImpl,
    command_state: &CommandState,
    gps_state: &GPSState,
    home_position: &Option<SpherePosition>,
    flight_duration: Option<Duration>,
) -> VideoDriverResult {
    let battery_information = SHARED_STATE.get_battery_information();
    let link_stats = SHARED_STATE.get_link_state();
    let rssi = link_stats.best_rssi();
    let link_quality = link_stats.link_quality;
    let throttle_percentage = command_state.commands.throttle_percent();
    let arming_message = command_state.arming_tracker.arming_message();

    let (top_left_x, top_left_y) = VideoDriverImpl::top_left_character_coordinates();
    let (bottom_right_x, _) = VideoDriverImpl::bottom_right_character_coordinates();

    let mut left_column = ColumnPositionTracker::new(top_left_x, top_left_y);
    let mut right_column = ColumnPositionTracker::new(bottom_right_x - 6, top_left_y);

    let bat_string = float_to_byte_string(
        battery_information.get_total_voltage(),
        OSDSymbol::Battery,
        OSDSymbol::Vols,
    );
    let cell_string = float_to_byte_string(
        battery_information.get_cell_voltage(),
        OSDSymbol::Battery,
        OSDSymbol::Vols,
    );
    let link_quality_string =
        uint8_to_byte_string(link_quality, OSDSymbol::LinkQuality, OSDSymbol::Percent);
    let rssi_string = uint8_to_byte_string(rssi, OSDSymbol::Rssi, OSDSymbol::Dbm);
    let throttle_string = uint8_to_byte_string(
        throttle_percentage,
        OSDSymbol::ThrottlePercentage,
        OSDSymbol::Percent,
    );

    controller.begin_display_write().await?;
    add_string_to_column(controller, &mut left_column, bat_string).await?;
    add_string_to_column(controller, &mut left_column, cell_string).await?;
    add_string_to_column(controller, &mut left_column, throttle_string).await?;

    add_string_to_column(controller, &mut right_column, link_quality_string).await?;
    add_string_to_column(controller, &mut right_column, rssi_string).await?;

    if let Some(packet) = &gps_state.gps_packet {
        let sat_string = uint8_to_byte_string(
            packet.satelites_visible,
            OSDSymbol::SateliteLeft,
            OSDSymbol::Blank,
        );

        add_string_to_column(controller, &mut right_column, sat_string).await?;

        if packet.gps_data_displayable() {
            let speed_string = uint16_to_byte_string(
                packet.ground_speed.as_kmh_multiple(1) as u16,
                OSDSymbol::SpeedKmh,
            );
            let altitude_string = uint16_to_byte_string(
                packet.height_mean_sea_level.as_meters() as u16,
                OSDSymbol::AltitudeMeters,
            );

            let heading_string =
                uint16_to_byte_string(packet.motion_heading.as_degrees_0_360(), OSDSymbol::Heading);

            add_string_to_column(controller, &mut left_column, speed_string).await?;
            add_string_to_column(controller, &mut left_column, altitude_string).await?;
            add_string_to_column(controller, &mut right_column, heading_string).await?;

            if let Some(home) = home_position {
                let home_heading = packet.position.heading_to(home);
                let home_distance_meters =
                    packet.position.distance_to_in_meters(home).clamp(0, 9999) as u16;

                let home_heading_offset = packet.motion_heading.offset_to(&home_heading);
                let home_heading_offset_string =
                    heading_offset_to_string(home_heading_offset, OSDSymbol::Home);
                add_string_to_column(controller, &mut right_column, home_heading_offset_string)
                    .await?;

                let home_distance_string =
                    uint16_to_byte_string(home_distance_meters, OSDSymbol::DistanceMeters);
                add_string_to_column(controller, &mut right_column, home_distance_string).await?;
            }
        }
    }

    add_string_to_column(controller, &mut right_column, *arming_message).await?;

    if let Some(flight_duration) = flight_duration {
        let duration_string = duration_to_string(&flight_duration);
        add_string_to_column(controller, &mut right_column, duration_string).await?;
    }

    controller.end_display_write().await
}

fn is_vtx_power_off_requested(command_state: &CommandState) -> bool {
    // Left stick: down-left
    // Right stick: down-right
    const THRESHOLD_LOW: u16 = 1250;
    const THRESHOLD_HIGH: u16 = 1750;

    (!command_state.arming_tracker.is_armed())
        && (command_state.commands.yaw_servo() < THRESHOLD_LOW)
        && (command_state.commands.throttle_servo() < THRESHOLD_LOW)
        && (command_state.commands.pitch_servo() < THRESHOLD_LOW)
        && (command_state.commands.roll_servo() > THRESHOLD_HIGH)
}

fn is_vtx_power_on_requested(command_state: &CommandState) -> bool {
    // Left stick: up-left
    // Right stick: up-right
    const THRESHOLD_LOW: u16 = 1250;
    const THRESHOLD_HIGH: u16 = 1750;

    (!command_state.arming_tracker.is_armed())
        && (command_state.commands.yaw_servo() < THRESHOLD_LOW)
        && (command_state.commands.throttle_servo() > THRESHOLD_HIGH)
        && (command_state.commands.pitch_servo() > THRESHOLD_HIGH)
        && (command_state.commands.roll_servo() > THRESHOLD_HIGH)
}

#[embassy_executor::task]
async fn osd_refresh_task(mut controller: VideoDriverImpl, mut vtx_power_toggle: OptionalOutput) {
    debug_log!("OSD task start");
    let mut home: Option<SpherePosition> = None;
    let mut flight_start: Option<Instant> = None;
    let mut flight_end = Instant::now();
    let mut was_armed = false;
    let _ = controller.first_time_init().await;

    loop {
        Timer::after_millis(200).await;

        let command_state = SHARED_STATE.command_snapshot();
        let armed = command_state.arming_tracker.is_armed();
        let config = SHARED_STATE.read_config().await;

        if armed {
            flight_end = Instant::now();
            if !was_armed {
                flight_start = Some(flight_end);
            }
        }

        was_armed = armed;

        let flight_duration = flight_start
            .as_ref()
            .map(|flight_start| flight_end - *flight_start);

        let gps_state = SHARED_STATE.get_gps_state();

        if let Some(packet) = &gps_state.gps_packet {
            if packet.gps_data_displayable() && (!armed || home.is_none()) {
                home = Some(packet.position.clone());
            }
        }

        if armed {
            vtx_power_toggle.set_high();
        } else if is_vtx_power_off_requested(&command_state) {
            vtx_power_toggle.set_low();
        } else if is_vtx_power_on_requested(&command_state) {
            vtx_power_toggle.set_high();
        }

        if let Err(error) = controller.begin_cycle(&command_state, armed, &config).await {
            debug_log!("Video begin cycle error {:?}", error);
        } else if let Err(error) = draw_status_osd(
            &mut controller,
            &command_state,
            &gps_state,
            &home,
            flight_duration,
        )
        .await
        {
            debug_log!("Video draw osd cycle error {:?}", error);
        }
    }
}

pub fn init_video(
    msp_uart: impl UartMaker,
    vtx_power_toggle: OptionalOutput,
    config: &StoredConfig,
    spawner: &SendSpawner,
) {
    #[cfg(feature = "msp-video")]
    {
        let controller = VideoDriverImpl::new(msp_uart, config);

        spawner.must_spawn(osd_refresh_task(controller, vtx_power_toggle));
    }

    #[cfg(feature = "analog-video")]
    {
        let controller = VideoDriverImpl::new(msp_uart, config);

        spawner.must_spawn(osd_refresh_task(controller, vtx_power_toggle));
    }
}
