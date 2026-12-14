use std::{
    str::FromStr,
    sync::{Arc, Mutex, mpsc::Sender},
    time::Duration,
};

use common::shared_objects::{MotorDirection, MotorPosition, StoredConfig, VtxChannel};
use eframe::CreationContext;
use egui::TextStyle;
use log::info;

use crate::{
    drone_connection::{
        DroneCommunicationError, DroneConnection, LogFetchResult, MockDroneConnection,
        SerialMspConnection,
        serial_connection::{SerialError, SerialPort},
    },
    gui::{
        AvailablePort, CachedConfig, ConfigView, ConnectionOwnership, ConnectionState,
        ExecuteOnGuiCallback, Gui,
        Message::{self},
        SerialPortPicker, SharedState,
    },
    time_wrapper::now,
};

impl Gui {
    pub fn new(cc: &CreationContext<'_>) -> Self {
        Self::style(&cc.egui_ctx);
        let (sender, receiver) = std::sync::mpsc::channel();
        Gui {
            connection: Arc::new(Mutex::new(ConnectionState::Disconnected)),
            config_view: ConfigView::default(),
            port_picker: SerialPortPicker::default(),
            state: SharedState::default(),
            sender,
            receiver,
            last_tick: now(),
            message_box_message: None,
            loading_screen: false,
            left_bar_expanded: true,
            bottom_bar_expanded: true,
            log_panel_expanded: false,
        }
    }

    fn style(ctx: &egui::Context) {
        Self::use_fontawesome(ctx);
        ctx.all_styles_mut(|style| {
            style.text_styles.get_mut(&TextStyle::Body).unwrap().size = 18f32;
            style.text_styles.get_mut(&TextStyle::Button).unwrap().size = 18f32;
            style.spacing.item_spacing.x = 10f32;
            style.spacing.item_spacing.y = 10f32;
        });
    }

    fn show_message(&mut self, message: &str) {
        self.message_box_message = Some(message.into());
    }

    pub(super) fn update(&mut self, message: Message, ctx: &egui::Context) {
        self.handle_message_and_errors(message, ctx);
    }

    fn handle_message_and_errors(&mut self, message: Message, ctx: &egui::Context) {
        let result = self.handle_message(message, ctx);

        if let Err(error) = result {
            self.disconnect(Some(&format!(
                "Communication failure. Disconnecting from drone {:?}",
                error
            )));
        }
    }

    fn handle_message(
        &mut self,
        message: Message,
        ctx: &egui::Context,
    ) -> Result<(), DroneCommunicationError> {
        match message {
            Message::RefreshPorts => {
                self.refresh_ports();
            }
            Message::DismissMessageBox => {
                self.message_box_message = None;
            }
            Message::ConnectToPort => {
                self.connect();
                self.refresh_status()?;
            }
            Message::Tick => self.tick(ctx)?,
            Message::EnterConfigurator => self.enter_configurator()?,
            Message::ResetFc => self.reset_fc()?,
            Message::ReadConfig => self.read_config()?,
            Message::MotorPositionChosen(motor, position) => {
                self.motor_position_chosen(motor, position)
            }
            Message::MotorDirectionChosen(motor, direction) => {
                self.motor_direction_chosen(motor, direction)?
            }
            Message::YawOffsetchanged(offset_string) => {
                self.config_view.update_yaw(offset_string);
                self.try_apply_string_settings();
            }
            Message::PitchOffsetChanged(offset_string) => {
                self.config_view.update_pitch(offset_string);
                self.try_apply_string_settings();
            }
            Message::RollOffsetChanged(offset_string) => {
                self.config_view.update_roll(offset_string);
                self.try_apply_string_settings();
            }
            Message::SaveConfig => self.save_config()?,
            Message::ExecuteOnGui(mesage) => {
                self.loading_screen = false;
                let callback = mesage.callback;
                callback(self)?;
            }
            Message::VtxChannelChanged(channel) => {
                self.vtx_channel_chosen(channel);
            }
            Message::VtxStartPowerChanged(start_power) => {
                self.config_view.update_vtx_start_power(start_power);
                self.try_apply_string_settings();
            }
            Message::VtxMaxPowerChanged(max_power) => {
                self.config_view.update_vtx_armed_power(max_power);
                self.try_apply_string_settings();
            }
        }

        Ok(())
    }

    fn execute_on_gui(sender: &Sender<Message>, callback: ExecuteOnGuiCallback) {
        sender
            .send(Message::ExecuteOnGui(super::ExecuteOnGuiCallbackWrapper {
                callback,
            }))
            .unwrap();
    }

    fn refresh_ports(&mut self) {
        let picker = &mut self.port_picker;

        picker.available_ports.clear();

        let sender = self.sender.clone();
        self.loading_screen = true;

        spawn_async(async move {
            let enumeration_result = SerialPort::enumerate().await;
            Self::execute_on_gui(
                &sender,
                Box::new(|gui| {
                    let available_ports = match enumeration_result {
                        Ok(available_ports) => available_ports,
                        Err(error) => {
                            if matches!(error, SerialError::WebSerialNotSupported) {
                                gui.show_message(
                                    "WebSerial is not supported in this browser. You may still use the Mock port to test the app.",
                                );
                            } else {
                                gui.show_message(&format!(
                                    "Failed to enumerate USB ports {:?}; You may still use the Mock port to test the app.",
                                    error
                                ));
                            }
                            Vec::new()
                        }
                    };

                    gui.loading_screen = false;
                    gui.port_picker.available_ports =
                        available_ports.into_iter().map(Into::into).collect();
                    gui.port_picker
                        .available_ports
                        .push(super::AvailablePort::Mock);
                    if !gui.port_picker.available_ports.is_empty() {
                        gui.port_picker.selected = Some(gui.port_picker.available_ports[0].clone());
                    } else {
                        gui.port_picker.selected = None;
                    };
                    Ok(())
                }),
            );
        });
    }

    fn disconnect(&mut self, error_message: Option<&str>) {
        *self.connection.lock().unwrap() = ConnectionState::Disconnected;
        self.state = SharedState::default();
        if let Some(error_message) = error_message {
            self.show_message(error_message);
        }
    }

    fn tick(&mut self, ctx: &egui::Context) -> Result<(), DroneCommunicationError> {
        self.last_tick = now();
        if !self.loading_screen {
            self.refresh_status()?;
        }
        ctx.request_repaint_after(Duration::from_secs(1));

        Ok(())
    }

    fn connect(&mut self) {
        if let Some(port) = self.port_picker.selected.clone() {
            self.disconnect(None);
            let sender = self.sender.clone();
            spawn_async(async move {
                let mut drone_connection = port.connect().await;
                let test_success = if let Ok(connection) = drone_connection.as_mut() {
                    connection.test_connection().await
                } else {
                    false
                };

                Self::execute_on_gui(
                    &sender,
                    Box::new(move |gui| {
                        match drone_connection {
                            Ok(drone_connection) => {
                                if test_success {
                                    info!(
                                        "Connection successful, drone responding to MSP messages"
                                    );
                                    gui.connection.lock().unwrap().release(drone_connection);
                                } else {
                                    gui.show_message("USB serial port opened successfully but communication with FC could not be done");
                                }
                            }
                            Err(err) => {
                                gui.show_message(&format!(
                                    "Failed to communicate with drone {:?}",
                                    err
                                ));
                            }
                        };
                        Ok(())
                    }),
                );
            });
        }
    }

    fn take_connection(&mut self, f: impl FnOnce(ConnectionOwnership, Sender<Message>)) {
        let mut conenction = self.connection.lock().unwrap();
        let owned_connection = conenction.take();

        if let Some(owned_connection) = owned_connection {
            let ownership = ConnectionOwnership::new(self.connection.clone(), owned_connection);
            f(ownership, self.sender.clone());
        }
    }

    fn refresh_status(&mut self) -> Result<(), DroneCommunicationError> {
        let vtx_needs_refresh = self
            .state
            .analog_vtx_state
            .communication_status
            .might_change();
        self.take_connection(|mut connection, sender| {
            spawn_async(async move {
                let battery_status = connection.query_battery().await;
                let status = connection.query_status().await;
                let logs_result = connection.query_log().await;
                let vtx_data = if vtx_needs_refresh {
                    Some(connection.query_analog_vtx().await)
                } else {
                    None
                };

                Self::execute_on_gui(
                    &sender,
                    Box::new(move |gui| {
                        gui.state.battery_status = battery_status?;
                        let status = status?;
                        gui.state.connected = true;

                        if status.valid {
                            gui.state.last_fc_status_update = now();
                            gui.state.last_fc_status = status;
                            status
                        } else {
                            gui.state.last_fc_status
                        };

                        let logs = logs_result?;
                        match logs {
                            LogFetchResult::Logs(logs) => {
                                for log in logs {
                                    gui.state.log_history += log.as_str();
                                }
                            }
                            LogFetchResult::LoggingDisabled => {
                                gui.state.log_history =
                                    "Flight controller built with logging disabled".into();
                            }
                        };

                        if let Some(vtx_data) = vtx_data {
                            let vtx_data = vtx_data?;
                            gui.state.analog_vtx_state = vtx_data;
                        }
                        Ok(())
                    }),
                );
            });
        });

        Ok(())
    }

    fn enter_configurator(&mut self) -> Result<(), DroneCommunicationError> {
        self.take_connection(|mut connection, sender| {
            spawn_async(async move {
                let enter_configurator_result = connection.enter_configurator().await;
                Self::execute_on_gui(
                    &sender,
                    Box::new(move |gui| {
                        enter_configurator_result?;
                        gui.read_config()
                    }),
                );
            });
        });

        Ok(())
    }

    fn reset_fc(&mut self) -> Result<(), DroneCommunicationError> {
        self.take_connection(|mut connection, sender| {
            spawn_async(async move {
                let result = connection.reset_fc().await;
                if result.is_ok() {
                    connection.disconnect();
                }

                Self::execute_on_gui(
                    &sender,
                    Box::new(|gui| {
                        result?;
                        gui.disconnect(None);
                        Ok(())
                    }),
                );
            });
        });

        Ok(())
    }

    fn read_config(&mut self) -> Result<(), DroneCommunicationError> {
        self.take_connection(|mut connection, sender| {
            spawn_async(async move {
                let config = connection.read_config().await;
                let motor_count = connection.query_motor_count().await;

                Self::execute_on_gui(
                    &sender,
                    Box::new(move |gui| {
                        let config = config?;
                        gui.config_view.new_config(&config);
                        gui.state.config = config.into();
                        gui.state.motor_count = motor_count?;

                        Ok(())
                    }),
                );
            });
        });

        Ok(())
    }

    fn motor_position_chosen(&mut self, motor: u8, new_position: MotorPosition) {
        self.state.config.mutate_if_loaded(|config, _| {
            let old_motor_at_position = config.motor_positions[new_position];

            if old_motor_at_position == motor {
                return;
            }

            let current_position_of_this_motor =
                config.motor_positions.get_position_of(motor).unwrap();

            config.motor_positions[current_position_of_this_motor] = old_motor_at_position;
            config.motor_positions[new_position] = motor;
        });
    }

    fn motor_direction_chosen(
        &mut self,
        motor: u8,
        direction: MotorDirection,
    ) -> Result<(), DroneCommunicationError> {
        self.take_connection(|mut connection, sender| {
            spawn_async(async move {
                let drive_result = connection.drive_motor(motor, direction).await;

                Self::execute_on_gui(
                    &sender,
                    Box::new(move |gui| {
                        drive_result?;
                        gui.state.config.mutate_if_loaded(|config, _| {
                            config.set_direction_of(motor, direction);
                        });
                        Ok(())
                    }),
                );
            });
        });
        Ok(())
    }

    fn vtx_channel_chosen(&mut self, channel: VtxChannel) {
        self.state.config.mutate_if_loaded(|config, _| {
            config.analog_channel = channel;
        });
    }

    fn try_apply_string_settings(&mut self) {
        self.state
            .config
            .mutate_if_loaded(|config, validation_error| {
                let result = self.config_view.try_apply(config);
                if let Err(error) = result {
                    *validation_error = Some(error);
                } else {
                    *validation_error = None;
                }
            });
    }

    fn save_config(&mut self) -> Result<(), DroneCommunicationError> {
        if let Some(config) = self.state.config.inner.as_ref() {
            let mut config_to_store = config.current_config.clone();

            let result = self.config_view.try_apply(&mut config_to_store);

            if result.is_ok() {
                self.take_connection(|mut connection, sender| {
                    spawn_async(async move {
                        let result = connection.save_config(config_to_store).await;
                        Self::execute_on_gui(
                            &sender,
                            Box::new(move |gui| {
                                result?;
                                gui.read_config()
                            }),
                        );
                    });
                });
            } else if let Err(error) = result {
                self.show_message(error);
            }
        }

        Ok(())
    }
}

impl ConfigView {
    fn new_config(&mut self, config: &StoredConfig) {
        *self = Self {
            yaw_offset_string: format!("{}", config.yaw_offset),
            pitch_offset_string: format!("{}", config.pitch_offset),
            roll_offset_string: format!("{}", config.roll_offset),
            vtx_start_power: format!("{}", config.analog_vtx_start_power_dbm),
            vtx_armed_power: format!("{}", config.analog_vtx_armed_power_dbm),
        }
    }

    fn update_yaw(&mut self, yaw: String) {
        self.yaw_offset_string = yaw;
    }

    fn update_pitch(&mut self, yaw: String) {
        self.pitch_offset_string = yaw;
    }

    fn update_roll(&mut self, yaw: String) {
        self.roll_offset_string = yaw;
    }

    fn update_vtx_start_power(&mut self, start_power: String) {
        self.vtx_start_power = start_power;
    }

    fn update_vtx_armed_power(&mut self, armed_power: String) {
        self.vtx_armed_power = armed_power;
    }

    fn try_parse<P: FromStr>(input: &str, error_message: &'static str) -> Result<P, &'static str> {
        match input.parse::<P>() {
            Ok(result) => Ok(result),
            Err(_) => Err(error_message),
        }
    }

    fn try_apply(&self, config: &mut StoredConfig) -> Result<(), &'static str> {
        config.yaw_offset =
            Self::try_parse::<f32>(&self.yaw_offset_string, "Yaw offset is not a valid float")?
                .into();
        config.pitch_offset = Self::try_parse::<f32>(
            &self.pitch_offset_string,
            "Pitch offset is not a valid float",
        )?
        .into();
        config.roll_offset =
            Self::try_parse::<f32>(&self.roll_offset_string, "Roll offset is not a valid float")?
                .into();

        config.analog_vtx_start_power_dbm = Self::try_parse::<u8>(
            &self.vtx_start_power,
            "Vtx start power is not a valid number",
        )?;
        config.analog_vtx_armed_power_dbm = Self::try_parse::<u8>(
            &self.vtx_armed_power,
            "Vtx start power is not a valid number",
        )?;

        Ok(())
    }
}

impl AvailablePort {
    async fn connect(&self) -> Result<Box<dyn DroneConnection>, DroneCommunicationError> {
        match self {
            AvailablePort::Serial(port) => {
                Ok(Box::new(SerialMspConnection::new(port.connect().await?)))
            }
            AvailablePort::Mock => Ok(Box::new(MockDroneConnection::new())),
        }
    }
}

impl CachedConfig {
    pub(super) fn mutate_if_loaded<T: FnOnce(&mut StoredConfig, &mut Option<&'static str>)>(
        &mut self,
        mutator: T,
    ) {
        if let Some(inner) = self.inner.as_mut() {
            mutator(&mut inner.current_config, &mut inner.validation_error);

            inner.current_config.validate_values().unwrap();

            inner.current_config.update_checksum();

            inner.dirty = (inner.current_config != inner.read_config)
                || (!inner.read_config.valid_checksum());
        }
    }

    pub(super) fn read_if_loaded<R, T: FnOnce(&StoredConfig, bool, &Option<&'static str>) -> R>(
        &self,
        reader: T,
    ) -> Option<R> {
        if let Some(inner) = self.inner.as_ref() {
            return Some(reader(
                &inner.current_config,
                inner.dirty,
                &inner.validation_error,
            ));
        }

        None
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn spawn_async<F>(future: F) -> tokio::task::JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    tokio::spawn(future)
}

#[cfg(target_arch = "wasm32")]
pub fn spawn_async<F>(future: F)
where
    F: Future<Output = ()> + 'static,
{
    wasm_bindgen_futures::spawn_local(future)
}
