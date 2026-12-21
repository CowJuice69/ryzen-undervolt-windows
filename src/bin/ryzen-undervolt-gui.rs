#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;

use eframe::egui;
use ryzen_undervolt::config::{self, Config};
use ryzen_undervolt::cpu::{self, Support};
use ryzen_undervolt::smu::{CoreResult, Smu, MAX_CORES, MODULE_CODENAME_VERMEER, OFFSET_MIN};
use ryzen_undervolt::{autostart, win};

const OK_COLOR: egui::Color32 = egui::Color32::from_rgb(110, 200, 130);
const ERR_COLOR: egui::Color32 = egui::Color32::from_rgb(235, 110, 110);
const WARN_COLOR: egui::Color32 = egui::Color32::from_rgb(235, 190, 90);

fn main() -> eframe::Result {
    if !win::is_elevated() {
        if win::relaunch_elevated() {
            return Ok(());
        }
        win::message_box(
            "ryzen-undervolt",
            "Administrator privileges are required to access the SMU.\n\nStart the application as administrator.",
        );
        return Ok(());
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([540.0, 620.0])
            .with_min_inner_size([480.0, 520.0])
            .with_title("ryzen-undervolt"),
        ..Default::default()
    };
    eframe::run_native(
        "ryzen-undervolt",
        options,
        Box::new(|_cc| Ok(Box::new(App::new()))),
    )
}

struct App {
    cpu: cpu::CpuInfo,
    smu: Option<Smu>,
    smu_info: Option<String>,
    open_error: Option<String>,
    offset: i32,
    cores: usize,
    config_path: PathBuf,
    current: Vec<Result<i32, String>>,
    results: Vec<CoreResult>,
    message: Option<(bool, String)>,
    autostart_installed: bool,
    force: bool,
}

impl App {
    fn new() -> Self {
        let cpu = cpu::detect();
        let config_path = config::config_path();
        let available = cpu.cores.min(MAX_CORES);
        let mut offset = -30;
        let mut cores = available;
        let mut message = None;

        if config_path.exists() {
            match config::load(&config_path) {
                Ok(config) => {
                    offset = config.offset;
                    cores = config.cores.min(available);
                }
                Err(err) => message = Some((true, err)),
            }
        }

        let (smu, smu_info, open_error) = match Smu::open() {
            Ok(smu) => {
                let mut parts = Vec::new();
                match smu.smu_version() {
                    Ok(version) => parts.push(format!("firmware {version:#010x}")),
                    Err(err) => parts.push(format!("firmware version unavailable ({err})")),
                }
                match smu.module_codename() {
                    Ok(code) => parts.push(format!(
                        "module codename {code}{}",
                        if code == MODULE_CODENAME_VERMEER {
                            " (Vermeer)"
                        } else {
                            ""
                        }
                    )),
                    Err(err) => parts.push(format!("module codename unavailable ({err})")),
                }
                (Some(smu), Some(parts.join(", ")), None)
            }
            Err(err) => (None, None, Some(err.to_string())),
        };

        let mut app = App {
            cpu,
            smu,
            smu_info,
            open_error,
            offset,
            cores,
            config_path,
            current: Vec::new(),
            results: Vec::new(),
            message,
            autostart_installed: autostart::is_installed(),
            force: false,
        };
        app.refresh_current();
        app
    }

    fn available_cores(&self) -> usize {
        self.cpu.cores.min(MAX_CORES)
    }

    fn refresh_current(&mut self) {
        self.current.clear();
        if let Some(smu) = &self.smu {
            for core in 0..self.available_cores() {
                self.current
                    .push(smu.get_core_offset(core).map_err(|err| err.to_string()));
            }
        }
    }

    fn cpu_allowed(&mut self) -> bool {
        if self.cpu.support == Support::Supported || self.force {
            return true;
        }
        let hint = if self.cpu.support == Support::Untested {
            "has not been tested with this tool"
        } else {
            "is not supported by this tool"
        };
        self.message = Some((
            true,
            format!(
                "CPU {} {hint}; Vermeer (Ryzen 5000 desktop) is the only confirmed family. Tick 'Allow untested CPU' to override.",
                self.cpu.description()
            ),
        ));
        false
    }

    fn apply(&mut self) {
        if !self.cpu_allowed() {
            return;
        }
        if !(OFFSET_MIN..=-1).contains(&self.offset) {
            self.message = Some((true, "offset must be between -200 and -1 mV".to_string()));
            return;
        }
        let cores = self.cores.clamp(1, self.available_cores());
        self.cores = cores;

        let Some(smu) = &self.smu else {
            return;
        };
        let results = match smu.apply_offset(self.offset, cores) {
            Ok(results) => results,
            Err(err) => {
                self.message = Some((true, err.to_string()));
                return;
            }
        };

        let ok_count = results.iter().filter(|r| r.ok).count();
        let any_response = results.iter().any(|r| r.actual.is_some());
        let all_ok = ok_count == results.len();

        if any_response {
            let config = Config {
                offset: self.offset,
                cores,
            };
            match config::save(&self.config_path, &config) {
                Ok(()) if all_ok => {
                    self.message = Some((
                        false,
                        format!("Applied {} mV to {cores} cores and saved the config.", self.offset),
                    ));
                }
                Ok(()) => {
                    self.message = Some((
                        true,
                        format!(
                            "Applied {} mV: {ok_count}/{cores} cores OK (config saved, readback differs on some cores).",
                            self.offset
                        ),
                    ));
                }
                Err(err) => self.message = Some((true, err)),
            }
        } else {
            self.message = Some((
                true,
                "No core accepted the offset; config was not saved.".to_string(),
            ));
        }

        self.results = results;
        self.refresh_current();
    }

    fn reset(&mut self) {
        let Some(smu) = &self.smu else {
            return;
        };
        match smu.reset_all_offsets() {
            Ok(()) => {
                let mut text = "All offsets reset to 0.".to_string();
                if self.config_path.exists() {
                    match config::remove(&self.config_path) {
                        Ok(()) => text.push_str(" Saved config removed."),
                        Err(err) => {
                            self.message = Some((
                                true,
                                format!("Offsets reset, but the saved config could not be removed: {err}"),
                            ));
                            self.results.clear();
                            self.refresh_current();
                            return;
                        }
                    }
                }
                self.results.clear();
                self.message = Some((false, text));
                self.refresh_current();
            }
            Err(err) => {
                self.message = Some((true, err.to_string()));
            }
        }
    }

    fn set_autostart(&mut self, enable: bool) {
        if enable {
            let cli = match std::env::current_exe() {
                Ok(exe) => exe.with_file_name("ryzen-undervolt.exe"),
                Err(err) => {
                    self.message = Some((true, format!("Cannot locate executable: {err}")));
                    return;
                }
            };
            if !cli.exists() {
                self.message = Some((
                    true,
                    format!(
                        "{} was not found next to the GUI. Keep both executables in the same folder.",
                        cli.display()
                    ),
                ));
            } else {
                match autostart::install(&cli) {
                    Ok(()) => {
                        self.message = Some((
                            false,
                            "Startup task installed: the saved config is applied as SYSTEM at boot."
                                .to_string(),
                        ));
                    }
                    Err(err) => self.message = Some((true, err)),
                }
            }
        } else {
            match autostart::remove() {
                Ok(()) => {
                    self.message = Some((false, "Startup task removed.".to_string()));
                }
                Err(err) => self.message = Some((true, err)),
            }
        }
        self.autostart_installed = autostart::is_installed();
    }

    fn content(&mut self, ui: &mut egui::Ui) {
        ui.heading("Ryzen Curve Optimizer undervolt");
        ui.add_space(2.0);
        ui.label(format!("CPU: {}", self.cpu.description()));
        if let Some(info) = &self.smu_info {
            ui.label(format!("SMU: {info}"));
        }

        if let Some(err) = &self.open_error {
            ui.add_space(8.0);
            ui.colored_label(ERR_COLOR, format!("Cannot access the SMU: {err}"));
            ui.label("PawnIO is required (https://pawnio.eu). Install it and restart the app as administrator.");
            return;
        }

        ui.separator();
        let available = self.available_cores();

        ui.horizontal(|ui| {
            ui.label("Curve Optimizer offset:");
            ui.add(
                egui::Slider::new(&mut self.offset, OFFSET_MIN..=-1)
                    .suffix(" mV")
                    .clamping(egui::SliderClamping::Always),
            );
        });
        ui.label("Typical range: -10 to -50 mV. Start conservative and test stability.");

        ui.horizontal(|ui| {
            ui.label("Cores:");
            ui.add(egui::DragValue::new(&mut self.cores).range(1..=available));
            ui.label(format!("of {available} physical cores detected"));
        });

        if self.cpu.support != Support::Supported {
            ui.colored_label(
                WARN_COLOR,
                format!(
                    "CPU support: {} - only Vermeer is confirmed.",
                    self.cpu.support.as_str()
                ),
            );
            ui.checkbox(&mut self.force, "Allow untested/unsupported CPU (--force)");
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Apply & Save").clicked() {
                self.apply();
            }
            if ui.button("Reset to 0").clicked() {
                self.reset();
            }
            if ui.button("Refresh").clicked() {
                if let Ok(config) = config::load(&self.config_path) {
                    self.offset = config.offset;
                    self.cores = config.cores.min(available);
                }
                self.refresh_current();
            }
        });

        ui.add_space(4.0);
        let mut autostart_enabled = self.autostart_installed;
        if ui
            .checkbox(
                &mut autostart_enabled,
                "Apply saved config at Windows startup (runs as SYSTEM)",
            )
            .changed()
        {
            self.set_autostart(autostart_enabled);
        }

        ui.add_space(4.0);
        if let Some((is_error, text)) = &self.message {
            let color = if *is_error { ERR_COLOR } else { OK_COLOR };
            ui.colored_label(color, text);
        }

        ui.separator();
        ui.strong("Current offsets (from SMU)");
        egui::ScrollArea::vertical()
            .id_salt("current_offsets")
            .max_height(140.0)
            .show(ui, |ui| {
                if self.current.is_empty() {
                    ui.label("No data.");
                }
                for (core, value) in self.current.iter().enumerate() {
                    match value {
                        Ok(value) => {
                            let color = if *value < 0 {
                                OK_COLOR
                            } else if *value > 0 {
                                WARN_COLOR
                            } else {
                                ui.visuals().text_color()
                            };
                            ui.colored_label(color, format!("Core {core}: {value} mV"));
                        }
                        Err(err) => {
                            ui.colored_label(ERR_COLOR, format!("Core {core}: error: {err}"));
                        }
                    }
                }
            });

        if !self.results.is_empty() {
            ui.separator();
            ui.strong("Last apply");
            for r in &self.results {
                let actual = r
                    .actual
                    .map(|v| format!("{v} mV"))
                    .unwrap_or_else(|| "N/A".to_string());
                let mut text = format!(
                    "Core {}: requested {} mV -> {actual}",
                    r.core, r.requested
                );
                if let Some(err) = &r.error {
                    text.push_str(&format!(" ({err})"));
                } else if !r.ok && r.actual.is_some() {
                    text.push_str(" (readback differs)");
                }
                let color = if r.ok { OK_COLOR } else { ERR_COLOR };
                ui.colored_label(color, text);
            }
        }

        ui.separator();
        ui.label(format!("Config: {}", self.config_path.display()));
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            self.content(ui);
        });
    }
}
