use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock, mpsc::Sender},
    time::Duration,
};

use common::shared_objects::{MotorDirection, MotorPosition, StoredConfig};
use eframe::CreationContext;
use egui::{Context, Id, TextStyle};
use log::info;

use crate::{
    drone_connection::{
        DroneCommunicationError, DroneConnection, LogFetchResult, MockDroneConnection,
        SerialMspConnection,
        serial_connection::{SerialError, SerialPort},
    },
    gui::{
        AvailablePort, CachedConfig, ConnectionOwnership, ConnectionState, Drone, DroneData,
        ExecuteOnGuiCallback, Gui,
        Message::{self},
        SerialPortPicker,
    },
    time_wrapper::now,
};

static EGUI_CONTEXT: OnceLock<Context> = OnceLock::new();

impl Gui {
    pub fn new(cc: &CreationContext<'_>) -> Self {
        EGUI_CONTEXT.set(cc.egui_ctx.clone()).unwrap();
        Self::style(&cc.egui_ctx);
        let (sender, receiver) = std::sync::mpsc::channel();
        Gui {
            drone: Drone {
                connection: Arc::new(Mutex::new(ConnectionState::Disconnected)),
                sender: sender.clone(),
            },
            port_picker: SerialPortPicker::default(),
            drone_data: DroneData::default(),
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
        _ctx: &egui::Context,
    ) -> Result<(), DroneCommunicationError> {
        match message {
            Message::ExecuteOnGui(mesage) => {
                self.loading_screen = false;
                let callback = mesage.callback;
                callback(self)?;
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
        EGUI_CONTEXT.get().unwrap().request_repaint();
    }

    pub(super) fn refresh_ports(&mut self) {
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
        *self.drone.connection.lock().unwrap() = ConnectionState::Disconnected;
        self.drone_data = DroneData::default();
        if let Some(error_message) = error_message {
            self.show_message(error_message);
        }
    }

    pub(super) fn tick(&mut self, ctx: &egui::Context) {
        info!("Tick");
        self.last_tick = now();
        if !self.loading_screen {
            self.refresh_status();
        }
        ctx.request_repaint_after(Duration::from_secs(1));
    }

    pub(super) fn connect(&mut self) {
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
                                    gui.drone
                                        .connection
                                        .lock()
                                        .unwrap()
                                        .release(drone_connection);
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

    pub(super) fn refresh_status(&mut self) {
        let vtx_needs_refresh = self
            .drone_data
            .analog_vtx_state
            .communication_status
            .might_change();
        self.drone.take_connection(|mut connection, sender| {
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
                        gui.drone_data.battery_status = battery_status?;
                        let status = status?;
                        gui.drone_data.connected = true;

                        if status.valid {
                            gui.drone_data.last_fc_status_update = now();
                            gui.drone_data.last_fc_status = status;
                            status
                        } else {
                            gui.drone_data.last_fc_status
                        };

                        let logs = logs_result?;
                        match logs {
                            LogFetchResult::Logs(logs) => {
                                for log in logs {
                                    gui.drone_data.log_history += log.as_str();
                                }
                            }
                            LogFetchResult::LoggingDisabled => {
                                gui.drone_data.log_history =
                                    "Flight controller built with logging disabled".into();
                            }
                        };

                        if let Some(vtx_data) = vtx_data {
                            let vtx_data = vtx_data?;
                            gui.drone_data.analog_vtx_state = vtx_data;
                        }
                        Ok(())
                    }),
                );
            });
        });
    }

    pub(super) fn enter_configurator(&mut self) {
        self.drone.take_connection(|mut connection, sender| {
            spawn_async(async move {
                let enter_configurator_result = connection.enter_configurator().await;
                Self::execute_on_gui(
                    &sender,
                    Box::new(move |gui| {
                        enter_configurator_result?;
                        gui.read_config();
                        Ok(())
                    }),
                );
            });
        });
    }

    pub(super) fn reset_fc(&mut self) {
        self.drone.take_connection(|mut connection, sender| {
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
    }

    pub(super) fn read_config(&mut self) {
        self.drone.take_connection(|mut connection, sender| {
            spawn_async(async move {
                let config = connection.read_config().await;
                let motor_count = connection.query_motor_count().await;

                Self::execute_on_gui(
                    &sender,
                    Box::new(move |gui| {
                        let config = config?;
                        gui.drone_data.config = config.into();
                        gui.drone_data.motor_count = motor_count?;

                        Ok(())
                    }),
                );
            });
        });
    }

    pub(super) fn change_motor_position_in_config(
        config: &mut StoredConfig,
        motor: u8,
        new_position: MotorPosition,
    ) {
        let old_motor_at_position = config.motor_positions[new_position];

        if old_motor_at_position == motor {
            return;
        }

        let current_position_of_this_motor = config.motor_positions.get_position_of(motor).unwrap();

        config.motor_positions[current_position_of_this_motor] = old_motor_at_position;
        config.motor_positions[new_position] = motor;
    }

    pub(super) fn save_config(&mut self) {
        self.drone_data.config.read_if_loaded(|config| {
            let mut config_to_store = config.clone();
            config_to_store.update_checksum();
            self.drone.take_connection(|mut connection, sender| {
                spawn_async(async move {
                    let result = connection.save_config(config_to_store).await;
                    Self::execute_on_gui(
                        &sender,
                        Box::new(move |gui| {
                            result?;
                            gui.read_config();
                            Ok(())
                        }),
                    );
                });
            });
        });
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

#[derive(Debug)]
pub(super) enum ConfigStatus {
    NotLoaded,
    Fresh,
    Dirty,
    Saved,
}

impl CachedConfig {
    pub(super) fn mutate_if_loaded<
        T: FnOnce(&mut StoredConfig, &mut Vec<String>, &mut HashMap<Id, String>),
    >(
        &mut self,
        mutator: T,
    ) -> Vec<String> {
        let mut validation_errors = Vec::new();
        if let Some(inner) = self.inner.as_mut() {
            mutator(
                &mut inner.current_config,
                &mut validation_errors,
                &mut inner.text_edit_values,
            );

            inner.current_config.validate_values().unwrap();

            inner.current_config.update_checksum();
        }

        validation_errors
    }

    pub(super) fn read_if_loaded<T: FnOnce(&StoredConfig)>(&self, reader: T) {
        if let Some(inner) = self.inner.as_ref() {
            reader(&inner.current_config);
        }
    }

    pub fn get_config_status_description(&self) -> ConfigStatus {
        if let Some(inner) = self.inner.as_ref() {
            if inner.current_config == inner.read_config {
                if inner.read_config.valid_checksum() {
                    ConfigStatus::Saved
                } else {
                    ConfigStatus::Fresh
                }
            } else {
                ConfigStatus::Dirty
            }
        } else {
            ConfigStatus::NotLoaded
        }
    }
}

impl Drone {
    fn take_connection(&self, f: impl FnOnce(ConnectionOwnership, Sender<Message>)) {
        let mut conenction = self.connection.lock().unwrap();
        let owned_connection = conenction.take();

        if let Some(owned_connection) = owned_connection {
            let ownership = ConnectionOwnership::new(self.connection.clone(), owned_connection);
            f(ownership, self.sender.clone());
        }
    }

    pub(super) fn drive_motor(&self, motor: u8, direction: MotorDirection) {
        self.take_connection(|mut connection, sender| {
            spawn_async(async move {
                let drive_result = connection.drive_motor(motor, direction).await;

                Gui::execute_on_gui(&sender, Box::new(move |_| drive_result));
            });
        });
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
