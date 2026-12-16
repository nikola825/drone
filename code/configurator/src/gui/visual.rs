use std::{any::type_name, collections::HashMap, fmt::Display, str::FromStr, time::Duration};

use common::shared_objects::{
    AnalogVtxData, MotorDirection, MotorPosition, StoredConfig, VtxChannel,
};
use eframe::App;
use egui::{
    Button, Color32, Id, Modal, RichText, Spinner,
    epaint::text::{FontInsert, InsertFontFamily},
};

use crate::{
    gui::{Drone, Gui, SerialPortPicker},
    time_wrapper::now,
};

impl App for Gui {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if let Some(message) = self.message_box_message.clone() {
            let modal = Modal::new(Id::new("MessageBox")).show(ui.ctx(), |ui| {
                ui.set_width(300f32);
                ui.set_height(100f32);
                ui.vertical(|ui| {
                    ui.horizontal_centered(|ui| {
                        ui.centered_and_justified(|ui| {
                            ui.label(message);
                        });
                    });
                    ui.vertical_centered_justified(|ui| {
                        if ui.button("OK").clicked() {
                            self.message_box_message = None;
                        }
                    })
                });
            });
            if modal.should_close() {
                self.message_box_message = None;
            }
        } else if let Some(taken_time) = self.drone.connection.lock().unwrap().taken_time() {
            let age = web_time::Instant::now() - taken_time;
            if age.as_millis() > 100 {
                Modal::new(Id::new("BusyModal")).show(ui.ctx(), |ui| {
                    ui.set_width(300f32);
                    ui.set_height(100f32);
                    ui.vertical(|ui| {
                        ui.horizontal_centered(|ui| {
                            ui.centered_and_justified(|ui| {
                                ui.label("Busy");
                            });
                        });
                        ui.vertical_centered_justified(|ui| {
                            ui.add(Spinner::new());
                        });
                    });
                });
            }
        }
        egui::Panel::top("top")
            .resizable(false)
            .show(ui, |ui| self.top_bar(ui));

        let mut bottom_expanded = self.bottom_bar_expanded;
        egui::Panel::bottom("bottom")
            .resizable(false)
            .show_collapsible(ui, &mut bottom_expanded, |ui| self.bottom_status_bar(ui));
        self.bottom_bar_expanded = bottom_expanded;

        let mut left_expanded = self.left_bar_expanded;
        egui::Panel::left("left")
            .resizable(true)
            .show_collapsible(ui, &mut left_expanded, |ui| self.side_bar(ui));
        self.left_bar_expanded = left_expanded;

        let mut right_expanded = self.log_panel_expanded;
        egui::Panel::right("right")
            .resizable(true)
            .show_collapsible(ui, &mut right_expanded, |ui| self.logging_panel(ui));
        self.log_panel_expanded = right_expanded;

        egui::CentralPanel::default_margins().show(ui, |ui| self.main_view(ui));
        ui.ctx().request_repaint_after_secs(1f32);
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let elapsed_since_last_tick = now() - self.last_tick;
        if elapsed_since_last_tick > Duration::from_secs(1) {
            self.tick(ctx);
        } else {
            ctx.request_repaint_after(Duration::from_secs(1) - elapsed_since_last_tick);
        }
        while let Ok(message) = self.receiver.try_recv() {
            self.update(message, ctx);
        }
    }
}
impl Gui {
    fn side_bar(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered_justified(|ui| {
            ui.add_space(10f32);
            if ui.button("Start CFG").clicked() {
                self.enter_configurator();
            }
            if ui.button("Reset FC").clicked() {
                self.reset_fc();
            }
        });
    }

    fn bottom_status_bar(&mut self, ui: &mut egui::Ui) {
        if !self.drone_data.connected {
            ui.horizontal_centered(|ui| {
                ui.style_mut().spacing.item_spacing.x = 5f32;
                ui.style_mut().spacing.item_spacing.y = 0f32;
                ui.label("\n");
                ui.separator();
                ui.label(RichText::new("\u{e560}").color(Color32::RED))
                    .on_hover_text("Disconnected");
                ui.separator();
            });
        } else if !self.drone_data.last_fc_status.valid {
            ui.horizontal_centered(|ui| {
                ui.style_mut().spacing.item_spacing.x = 5f32;
                ui.style_mut().spacing.item_spacing.y = 0f32;
                ui.label("\n");
                ui.separator();
                ui.label(RichText::new("\u{e55d}").color(Color32::YELLOW))
                    .on_hover_text("Connected but no drone status");
                ui.separator();
            });
        } else {
            ui.style_mut().spacing.item_spacing.x = 5f32;
            ui.style_mut().spacing.item_spacing.y = 0f32;

            let status_age = now() - self.drone_data.last_fc_status_update;
            let status_age = status_age.as_secs();

            let voltage: f32 = self.drone_data.battery_status.voltage.into();
            let cell_voltage = voltage / (self.drone_data.battery_status.cell_count as f32);

            let (status_emoji, status_color, status_tooltip) =
                match self.drone_data.last_fc_status.fc_phase {
                    common::configurator_protocol::messages::FcPhase::Disarmed => {
                        ("\u{f637}", Color32::RED, "Connected, disarmed")
                    }
                    common::configurator_protocol::messages::FcPhase::Armed => {
                        ("\u{f637}", Color32::GREEN, "Connected, armed")
                    }
                    common::configurator_protocol::messages::FcPhase::Config => {
                        ("\u{f7d9}", Color32::BLUE, "Connected, in config mode")
                    }
                    common::configurator_protocol::messages::FcPhase::IMUInitFail => {
                        ("\u{f06a}", Color32::RED, "Connected, IMU init fail")
                    }
                };

            let status_label =
                RichText::new(format!("{}\n{}s", status_emoji, status_age)).color(status_color);

            ui.horizontal(|ui| {
                ui.style_mut().spacing.item_spacing.x = 5f32;
                ui.style_mut().spacing.item_spacing.y = 0f32;
                ui.label("\n");
                ui.separator();
                ui.add(egui::Label::new(status_label).halign(egui::Align::Center))
                    .on_hover_text(status_tooltip);
                ui.separator();
                ui.add(
                    egui::Label::new(format!(
                        "\u{f242}\n{}S",
                        self.drone_data.battery_status.cell_count
                    ))
                    .halign(egui::Align::Center),
                )
                .on_hover_text("Battery cell count");
                ui.separator();
                ui.add(
                    egui::Label::new(format!("\u{f242}V\n{:.1}", voltage))
                        .halign(egui::Align::Center),
                )
                .on_hover_text("Battery voltage");
                ui.separator();
                ui.add(
                    egui::Label::new(format!("\u{f242}V/C\n{:.2}", cell_voltage))
                        .halign(egui::Align::Center),
                )
                .on_hover_text("Cell voltage");
                ui.separator();
                ui.add(
                    egui::Label::new(format!(
                        "\u{f863}\n{:.1}",
                        self.drone_data.last_fc_status.inner_duration
                    ))
                    .halign(egui::Align::Center),
                )
                .on_hover_text("Dshot frame transmit time (us)");
                ui.separator();
                ui.add(
                    egui::Label::new(format!(
                        "\u{f2f2}\n{:.1}",
                        self.drone_data.last_fc_status.total_duration
                    ))
                    .halign(egui::Align::Center),
                )
                .on_hover_text("Total PID execution time (us)");
                ui.separator();
                ui.add(
                    egui::Label::new(format!(
                        "\u{f363}\u{f063}\n{:.1}-{:.1}",
                        self.drone_data.last_fc_status.min_measured_period,
                        self.drone_data.last_fc_status.max_measured_period,
                    ))
                    .halign(egui::Align::Center),
                )
                .on_hover_text("Loop period(us)");
                ui.separator();
            });
        };
    }

    pub(super) fn use_fontawesome(ctx: &egui::Context) {
        ctx.add_font(FontInsert::new(
            "my_font",
            egui::FontData::from_static(include_bytes!("../../assets/fa.otf")),
            vec![
                InsertFontFamily {
                    family: egui::FontFamily::Proportional,
                    priority: egui::epaint::text::FontPriority::Lowest,
                },
                InsertFontFamily {
                    family: egui::FontFamily::Monospace,
                    priority: egui::epaint::text::FontPriority::Lowest,
                },
            ],
        ));
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_top(|ui| {
            self.serial_port_picker(ui);
            ui.separator();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                if ui.button("\u{f120}").on_hover_text("Open logs").clicked() {
                    self.log_panel_expanded = true;
                }
            })
        });
    }

    fn logging_panel(&mut self, ui: &mut egui::Ui) {
        ui.take_available_space();
        ui.vertical(|ui| {
            ui.take_available_space();
            egui::scroll_area::ScrollArea::vertical()
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.take_available_space();
                    let mut log_text: String = if self.drone_data.connected {
                        if self.drone_data.log_history.is_empty() {
                            "No logs received yet".into()
                        } else {
                            self.drone_data.log_history.clone()
                        }
                    } else {
                        "Logs will appear here once connected".into()
                    };
                    ui.add(
                        egui::TextEdit::multiline(&mut log_text)
                            .interactive(false)
                            .desired_width(f32::INFINITY),
                    );
                });
        });
    }
    fn serial_port_picker(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_top(|ui| {
            if ui.button("Refresh").clicked() {
                self.refresh_ports();
            }

            let selected_text = if let Some(selected) = self.port_picker.selected.as_ref() {
                &selected.to_string()
            } else {
                "Select port"
            };
            egui::ComboBox::from_id_salt("Select port")
                .selected_text(selected_text)
                .show_ui(ui, |ui| {
                    for port in self.port_picker.available_ports.iter().as_ref() {
                        ui.selectable_value(
                            &mut self.port_picker.selected,
                            Some(port.clone()),
                            port.to_string(),
                        );
                    }
                });
            if ui.button("Connect").clicked() {
                self.connect();
                self.refresh_status();
            }
        });
    }

    fn main_view(&mut self, ui: &mut egui::Ui) {
        match self.drone_data.last_fc_status.fc_phase {
            common::configurator_protocol::messages::FcPhase::Config => {
                self.scrollable_config_view(ui)
            }
            _ => {
                ui.horizontal_centered(|ui| {
                    ui.centered_and_justified(|ui| {
                        ui.label("Flight controller not in config mode");
                    })
                });
            }
        }
    }

    fn scrollable_config_view(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered_justified(|ui| {
            egui::ScrollArea::both().show(ui, |ui| {
                self.config_view(ui);
            })
        });
    }

    fn config_view(&mut self, ui: &mut egui::Ui) {
        let validation_errors = self.drone_data.config.mutate_if_loaded(
            |config, validation_errors, text_edit_values| {
                Self::all_config_options(
                    ui,
                    &self.drone_data.analog_vtx_state,
                    self.drone_data.motor_count,
                    config,
                    validation_errors,
                    text_edit_values,
                    &self.drone,
                );
            },
        );

        let allow_config_save = validation_errors.is_empty();
        ui.horizontal(|ui| {
            if ui.button("Read config").clicked() {
                self.read_config();
            }
            if ui
                .add_enabled(allow_config_save, Button::new("Store config"))
                .clicked()
            {
                self.save_config();
            }
        });
        ui.vertical(|ui| {
            if allow_config_save {
                let (color, text) = match self.drone_data.config.get_config_status_description() {
                    super::logic::ConfigStatus::NotLoaded => (Color32::RED, "Config not loaded"),
                    super::logic::ConfigStatus::Fresh => (
                        Color32::RED,
                        "Config on FC is not valid - FC was likely erased recently",
                    ),
                    super::logic::ConfigStatus::Dirty => (Color32::RED, "Config not saved"),
                    super::logic::ConfigStatus::Saved => (Color32::GREEN, "Config saved"),
                };

                ui.label(RichText::new(text).color(color).strong());
            }
            for error in validation_errors {
                ui.label(RichText::new(error).color(Color32::RED).strong());
            }
        });
    }

    fn all_config_options(
        ui: &mut egui::Ui,
        analog_vtx_state: &AnalogVtxData,
        motor_count: u8,
        config: &mut StoredConfig,
        validation_errors: &mut Vec<String>,
        text_edit_values: &mut HashMap<Id, String>,
        drone: &Drone,
    ) {
        for motor_index in 0..motor_count {
            let position = config.motor_positions.get_position_of(motor_index).unwrap();
            let direction = config.get_direction_of(motor_index);
            let mut new_direction = direction;
            let available_width = ui.available_width();
            ui.horizontal(|ui| {
                ui.set_width(available_width);
                Self::setting_combo_box(
                    ui,
                    position,
                    &MotorPosition::all_values(),
                    Some(format!("MotorPosition{}", motor_index)),
                    |new_position| {
                        Self::change_motor_position_in_config(config, motor_index, new_position);
                    },
                );

                ui.radio_value(&mut new_direction, MotorDirection::Forward, "Forward");
                ui.radio_value(&mut new_direction, MotorDirection::Backward, "Backward");

                if new_direction != direction {
                    config.set_direction_of(motor_index, new_direction);
                    drone.drive_motor(motor_index, new_direction);
                }
            });
        }

        egui::Grid::new("YPRConfig").num_columns(2).show(ui, |ui| {
            ui.label("Yaw offset:");
            Self::seting_parsing_text_box::<f32>(
                ui,
                config.yaw_offset.into(),
                None,
                |yaw_offset| {
                    config.yaw_offset = yaw_offset.into();
                },
                text_edit_values,
                "Yaw offset",
                validation_errors,
            );

            ui.end_row();

            ui.label("Pitch offset:");
            Self::seting_parsing_text_box::<f32>(
                ui,
                config.pitch_offset.into(),
                None,
                |pitch_offset| {
                    config.pitch_offset = pitch_offset.into();
                },
                text_edit_values,
                "Pitch offset",
                validation_errors,
            );

            ui.end_row();

            ui.label("Roll offset:");
            Self::seting_parsing_text_box::<f32>(
                ui,
                config.roll_offset.into(),
                None,
                |roll_offset| {
                    config.roll_offset = roll_offset.into();
                },
                text_edit_values,
                "Roll offset",
                validation_errors,
            );

            ui.end_row();

            ui.label("Analog VTX status: ");
            ui.label(format!("{}", analog_vtx_state));

            ui.end_row();

            ui.label("VTX channel");
            Self::setting_combo_box(
                ui,
                config.analog_channel,
                &VtxChannel::all(),
                Some(format!("VtxChannel")),
                |new_channel| {
                    config.analog_channel = new_channel;
                },
            );

            ui.end_row();

            ui.label("Vtx startup power (dBm):");
            Self::seting_parsing_text_box::<u8>(
                ui,
                config.analog_vtx_start_power_dbm.into(),
                None,
                |analog_vtx_start_power_dbm| {
                    config.analog_vtx_start_power_dbm = analog_vtx_start_power_dbm.into();
                },
                text_edit_values,
                "Vtx startup power",
                validation_errors,
            );

            ui.end_row();

            ui.label("Vtx armed power (dBm):");
            Self::seting_parsing_text_box::<u8>(
                ui,
                config.analog_vtx_armed_power_dbm.into(),
                None,
                |analog_vtx_armed_power_dbm| {
                    config.analog_vtx_armed_power_dbm = analog_vtx_armed_power_dbm.into();
                },
                text_edit_values,
                "Vtx armed power",
                validation_errors,
            );

            ui.end_row();
        });
    }

    fn setting_combo_box<T: Display + Clone + Copy + PartialEq<T>>(
        ui: &mut egui::Ui,
        value: T,
        options: &[T],
        id: Option<String>,
        mutator: impl FnOnce(T),
    ) {
        let id = id.map_or_else(|| ui.next_auto_id(), |x| Id::new(x));

        let mut current_value = value.clone();

        egui::ComboBox::from_id_salt(id)
            .selected_text(format!("{}", current_value))
            .width(200f32)
            .show_ui(ui, |ui| {
                for possible_position in options {
                    ui.selectable_value(
                        &mut current_value,
                        *possible_position,
                        possible_position.to_string(),
                    );
                }
            });

        if current_value != value {
            mutator(current_value);
        }
    }

    fn seting_parsing_text_box<T: FromStr + Display + PartialEq>(
        ui: &mut egui::Ui,
        value: T,
        id: Option<String>,
        mutator: impl FnOnce(T),
        text_edit_values: &mut HashMap<Id, String>,
        name: &str,
        validation_errors: &mut Vec<String>,
    ) {
        let id = id.map_or_else(|| ui.next_auto_id(), |x| Id::new(x));

        if !text_edit_values.contains_key(&id) {
            println!("Insert {}", value);
            text_edit_values.insert(id, format!("{}", value));
        }

        let current_value = text_edit_values
            .get_mut(&id)
            .expect("Guaranteed to be inserted a few lines above");

        ui.text_edit_singleline(current_value);

        match current_value.parse::<T>() {
            Ok(new_value) => {
                if new_value != value {
                    mutator(new_value);
                }
            }
            Err(_) => {
                validation_errors.push(format!("{} is not a valid {}", name, type_name::<T>()));
            }
        }
    }
}

impl SerialPortPicker {}
