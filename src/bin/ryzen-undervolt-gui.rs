#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use eframe::egui;
use ryzen_undervolt::caps::PlatformCaps;
use ryzen_undervolt::config::{self, Config};
use ryzen_undervolt::cpu::{self, Support};
use ryzen_undervolt::smu::{CoreResult, Smu, MODULE_CODENAME_VERMEER};
use ryzen_undervolt::update::{self, LatestRelease, UpdateError};
use ryzen_undervolt::{autostart, bootguard, win};

// Palette
const BG: egui::Color32 = egui::Color32::from_rgb(15, 17, 23);
const CARD: egui::Color32 = egui::Color32::from_rgb(24, 27, 36);
const TILE: egui::Color32 = egui::Color32::from_rgb(33, 37, 49);
const BORDER: egui::Color32 = egui::Color32::from_rgb(45, 50, 65);
const TEXT: egui::Color32 = egui::Color32::from_rgb(233, 236, 242);
const MUTED: egui::Color32 = egui::Color32::from_rgb(148, 156, 174);
const ACCENT: egui::Color32 = egui::Color32::from_rgb(240, 112, 48);
const ACCENT_LIGHT: egui::Color32 = egui::Color32::from_rgb(255, 156, 96);
const GREEN: egui::Color32 = egui::Color32::from_rgb(112, 205, 140);
const GREEN_BG: egui::Color32 = egui::Color32::from_rgb(24, 48, 35);
const RED: egui::Color32 = egui::Color32::from_rgb(240, 112, 112);
const RED_BG: egui::Color32 = egui::Color32::from_rgb(56, 27, 30);
const AMBER: egui::Color32 = egui::Color32::from_rgb(242, 190, 92);
const BLUE: egui::Color32 = egui::Color32::from_rgb(120, 170, 245);
const BLUE_BG: egui::Color32 = egui::Color32::from_rgb(26, 40, 62);

fn setup_style(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        style.visuals = egui::Visuals::dark();
        let v = &mut style.visuals;
        v.panel_fill = BG;
        v.window_fill = BG;
        v.extreme_bg_color = egui::Color32::from_rgb(11, 13, 18);
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = egui::Color32::from_rgb(120, 62, 32);
        v.selection.stroke = egui::Stroke::new(1.0, TEXT);
        v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, BORDER);
        v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, TEXT);

        v.widgets.inactive.bg_fill = TILE;
        v.widgets.inactive.weak_bg_fill = TILE;
        v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, BORDER);
        v.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, TEXT);
        v.widgets.inactive.corner_radius = egui::CornerRadius::same(8);

        v.widgets.hovered.bg_fill = egui::Color32::from_rgb(45, 50, 65);
        v.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(45, 50, 65);
        v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, ACCENT);
        v.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, TEXT);
        v.widgets.hovered.corner_radius = egui::CornerRadius::same(8);

        v.widgets.active.bg_fill = ACCENT;
        v.widgets.active.weak_bg_fill = ACCENT;
        v.widgets.active.bg_stroke = egui::Stroke::new(1.0, ACCENT_LIGHT);
        v.widgets.active.fg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(20, 14, 10));
        v.widgets.active.corner_radius = egui::CornerRadius::same(8);

        v.widgets.open.bg_fill = TILE;
        v.widgets.open.weak_bg_fill = TILE;
        v.widgets.open.corner_radius = egui::CornerRadius::same(8);

        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(14.0, 7.0);
        style.spacing.interact_size.y = 30.0;
        style.spacing.slider_width = 320.0;
        style.text_styles.insert(
            egui::TextStyle::Heading,
            egui::FontId::new(24.0, egui::FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Body,
            egui::FontId::new(14.5, egui::FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Button,
            egui::FontId::new(14.5, egui::FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Small,
            egui::FontId::new(12.0, egui::FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Monospace,
            egui::FontId::new(12.0, egui::FontFamily::Monospace),
        );
    });
}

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
            .with_inner_size([620.0, 780.0])
            .with_min_inner_size([520.0, 620.0])
            .with_title("ryzen-undervolt"),
        ..Default::default()
    };
    eframe::run_native(
        "ryzen-undervolt",
        options,
        Box::new(|cc| {
            setup_style(&cc.egui_ctx);
            Ok(Box::new(App::new(cc.egui_ctx.clone())))
        }),
    )
}

fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(CARD)
        .stroke(egui::Stroke::new(1.0, BORDER))
        .corner_radius(14)
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

fn pill(ui: &mut egui::Ui, text: &str, fg: egui::Color32, bg: egui::Color32) {
    egui::Frame::new()
        .fill(bg)
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).color(fg).size(11.5).strong());
        });
}

fn banner(ui: &mut egui::Ui, text: &str, kind: BannerKind) {
    let (fg, bg) = match kind {
        BannerKind::Success => (GREEN, GREEN_BG),
        BannerKind::Error => (RED, RED_BG),
    };
    egui::Frame::new()
        .fill(bg)
        .stroke(egui::Stroke::new(1.0, fg.gamma_multiply(0.4)))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new(text).color(fg).size(13.5));
        });
}

#[derive(Clone, Copy)]
enum BannerKind {
    Success,
    Error,
}

enum UpdateUi {
    /// Checking, or the check is switched off.
    Idle,
    /// The check finished and the running version is current.
    UpToDate,
    /// A newer release passed validation.
    Available(LatestRelease),
    /// The automatic check failed; automatic failures are silent.
    Failed,
}

struct App {
    ctx: egui::Context,
    cpu: cpu::CpuInfo,
    caps: Option<PlatformCaps>,
    smu: Option<Smu>,
    smu_info: Option<String>,
    open_error: Option<String>,
    offset: i32,
    cores: usize,
    config_path: PathBuf,
    current: Vec<Result<i32, String>>,
    results: Vec<CoreResult>,
    message: Option<(BannerKind, String)>,
    autostart_installed: bool,
    update_check: bool,
    update_rx: Option<Receiver<Result<Option<LatestRelease>, UpdateError>>>,
    update_state: UpdateUi,
}

impl App {
    fn new(ctx: egui::Context) -> Self {
        let cpu = cpu::detect();
        let config_path = config::config_path();
        let caps = cpu.caps;
        let available = cpu.cores.min(ryzen_undervolt::smu::MAX_CORES);

        let mut offset = -30;
        let mut cores = available;
        let mut message = None;

        if let Some(caps) = caps {
            offset = offset.clamp(caps.min, -1);
            if config_path.exists() {
                match config::load(&config_path) {
                    Ok(config) => {
                        offset = config.offset.clamp(caps.min, -1);
                        cores = config.cores.clamp(1, available.max(1));
                    }
                    Err(err) => message = Some((BannerKind::Error, err)),
                }
            }
        }

        if bootguard::is_blocked(&config_path) {
            message = Some((
                BannerKind::Error,
                "Startup apply is paused: Windows did not stay up with the saved offset. Apply a smaller offset to resume."
                    .to_string(),
            ));
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Err(err) = autostart::refresh(&exe.with_file_name("ryzen-undervolt.exe")) {
                message = Some((BannerKind::Error, format!("Cannot update the startup task: {err}")));
            }
        }

        let (smu, smu_info, open_error) = match caps {
            None => (
                None,
                None,
                Some(format!(
                    "Curve Optimizer is not supported on this CPU: {}.\nRequires Zen 3 (Ryzen 5000) or newer, or a supported APU.",
                    cpu.description()
                )),
            ),
            Some(caps) => match Smu::open(caps, cpu.cores) {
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
                    (Some(smu), Some(parts.join("  ·  ")), None)
                }
                Err(err) => (None, None, Some(err.to_string())),
            },
        };

        let update_check = update::load_update_check_setting(&update::settings_path());
        let mut app = App {
            ctx,
            cpu,
            caps,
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
            update_check,
            update_rx: None,
            update_state: UpdateUi::Idle,
        };
        app.refresh_current();
        if app.update_check {
            app.start_update_check();
        }
        app
    }

    /// Starts one update check on a background thread. It never blocks the
    /// GUI; the egui context wakes the UI when the result arrives.
    fn start_update_check(&mut self) {
        let (tx, rx) = mpsc::channel();
        let ctx = self.ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("update-check".to_string())
            .spawn(move || {
                let outcome = update::check_for_update(&update::current_version());
                let _ = tx.send(outcome);
                ctx.request_repaint();
            });
        if spawned.is_ok() {
            self.update_rx = Some(rx);
            self.update_state = UpdateUi::Idle;
        } else {
            self.update_rx = None;
            self.update_state = UpdateUi::Failed;
        }
    }

    fn poll_update_check(&mut self) {
        let Some(rx) = &self.update_rx else {
            return;
        };
        let outcome = match rx.try_recv() {
            Ok(outcome) => Some(outcome),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(UpdateError::InvalidResponse)),
        };
        if let Some(outcome) = outcome {
            self.update_rx = None;
            self.update_state = match outcome {
                Ok(Some(release)) => UpdateUi::Available(release),
                Ok(None) => UpdateUi::UpToDate,
                Err(_) => UpdateUi::Failed,
            };
        }
    }

    fn set_update_check(&mut self, enabled: bool) {
        if self.update_check == enabled {
            return;
        }
        self.update_check = enabled;
        if let Err(err) = update::save_update_check_setting(&update::settings_path(), enabled) {
            self.message = Some((
                BannerKind::Error,
                format!("Cannot save the update-check setting: {err}"),
            ));
        }
        self.update_rx = None;
        self.update_state = UpdateUi::Idle;
        if enabled {
            self.start_update_check();
        }
    }

    fn available_cores(&self) -> usize {
        self.cpu.cores.min(ryzen_undervolt::smu::MAX_CORES)
    }

    fn can_read(&self) -> bool {
        self.caps.map(|caps| caps.get.is_some()).unwrap_or(false)
    }

    fn refresh_current(&mut self) {
        self.current.clear();
        if !self.can_read() {
            return;
        }
        if let Some(smu) = &self.smu {
            for core in 0..smu.target_count() {
                self.current
                    .push(smu.get_core_offset(core).map_err(|err| err.to_string()));
            }
        }
    }

    fn apply(&mut self) {
        let Some(caps) = self.caps else {
            return;
        };
        if !(caps.min..=-1).contains(&self.offset) {
            self.message = Some((
                BannerKind::Error,
                format!("offset must be between {} and -1 mV for {}", caps.min, self.cpu.codename),
            ));
            return;
        }
        let cores = self.cores.clamp(1, self.available_cores().max(1));
        self.cores = cores;

        let Some(smu) = &self.smu else {
            return;
        };
        let results = match smu.apply_offset(self.offset, cores) {
            Ok(results) => results,
            Err(err) => {
                self.message = Some((BannerKind::Error, err.to_string()));
                return;
            }
        };

        let ok_count = results.iter().filter(|r| r.ok).count();
        let all_ok = ok_count == results.len();
        let has_readback = caps.get.is_some();

        if ok_count > 0 {
            let config = Config {
                offset: self.offset,
                cores,
            };
            let saved = config::save(&self.config_path, &config);
            if saved.is_ok() {
                bootguard::clear(&self.config_path);
            }
            match saved {
                Ok(()) if all_ok && has_readback => {
                    self.message = Some((
                        BannerKind::Success,
                        format!(
                            "Applied {} mV to {cores} cores and saved the config.",
                            self.offset
                        ),
                    ));
                }
                Ok(()) if all_ok => {
                    self.message = Some((
                        BannerKind::Success,
                        format!(
                            "Applied {} mV to {cores} cores and saved the config (this CPU does not provide readback).",
                            self.offset
                        ),
                    ));
                }
                Ok(()) => {
                    self.message = Some((
                        BannerKind::Error,
                        format!(
                            "Applied {} mV: {ok_count}/{cores} cores OK (config saved, readback differs on some cores).",
                            self.offset
                        ),
                    ));
                }
                Err(err) => self.message = Some((BannerKind::Error, err)),
            }
        } else {
            self.message = Some((
                BannerKind::Error,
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
                bootguard::clear(&self.config_path);
                let mut text = "All offsets reset to 0.".to_string();
                if self.config_path.exists() {
                    match config::remove(&self.config_path) {
                        Ok(()) => text.push_str(" Saved config removed."),
                        Err(err) => {
                            self.message = Some((
                                BannerKind::Error,
                                format!("Offsets reset, but the saved config could not be removed: {err}"),
                            ));
                            self.results.clear();
                            self.refresh_current();
                            return;
                        }
                    }
                }
                self.results.clear();
                self.message = Some((BannerKind::Success, text));
                self.refresh_current();
            }
            Err(err) => {
                self.message = Some((BannerKind::Error, err.to_string()));
            }
        }
    }

    fn set_autostart(&mut self, enable: bool) {
        if enable {
            let cli = match std::env::current_exe() {
                Ok(exe) => exe.with_file_name("ryzen-undervolt.exe"),
                Err(err) => {
                    self.message = Some((BannerKind::Error, format!("Cannot locate executable: {err}")));
                    return;
                }
            };
            if !cli.exists() {
                self.message = Some((
                    BannerKind::Error,
                    format!(
                        "{} was not found next to the GUI. Keep both executables in the same folder.",
                        cli.display()
                    ),
                ));
            } else {
                match autostart::install(&cli) {
                    Ok(()) => {
                        self.message = Some((
                            BannerKind::Success,
                            "Startup tasks installed: the saved config is applied as SYSTEM at boot and after sleep or hibernation."
                                .to_string(),
                        ));
                    }
                    Err(err) => self.message = Some((BannerKind::Error, err)),
                }
            }
        } else {
            match autostart::remove() {
                Ok(()) => {
                    self.message = Some((BannerKind::Success, "Startup tasks removed.".to_string()));
                }
                Err(err) => self.message = Some((BannerKind::Error, err)),
            }
        }
        self.autostart_installed = autostart::is_installed();
    }

    fn header(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new("ryzen-undervolt")
                        .size(25.0)
                        .strong()
                        .color(TEXT),
                );
                ui.label(
                    egui::RichText::new("Minimal Ryzen Curve Optimizer control")
                        .size(12.5)
                        .color(MUTED),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                pill(ui, concat!("v", env!("CARGO_PKG_VERSION")), MUTED, TILE);
            });
        });
    }

    /// Small notice line: a version label and a button that opens the release
    /// page through explorer.exe (never a browser started with admin rights).
    /// The link is always shown as copyable text as a fallback.
    fn update_notice(&mut self, ui: &mut egui::Ui) {
        if !self.update_check {
            return;
        }
        let (label, url) = match &self.update_state {
            UpdateUi::Available(release) => (release.label(), release.url()),
            _ => return,
        };
        let mut open_failed = false;
        egui::Frame::new()
            .fill(BLUE_BG)
            .stroke(egui::Stroke::new(1.0, BLUE.gamma_multiply(0.4)))
            .corner_radius(10)
            .inner_margin(egui::Margin::symmetric(12, 7))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(format!("Update available: {label}"))
                            .color(TEXT)
                            .size(13.0)
                            .strong(),
                    );
                    if ui.small_button("Open release page").clicked() {
                        open_failed = !update::open_release_page(&url);
                    }
                });
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&url)
                            .color(BLUE)
                            .size(11.0)
                            .monospace(),
                    )
                    .selectable(true)
                    .wrap(),
                );
            });
        if open_failed {
            self.message = Some((
                BannerKind::Error,
                format!("Could not open the release page. Copy this link instead: {url}"),
            ));
        }
    }

    fn footer(&mut self, ui: &mut egui::Ui) {
        ui.add_space(2.0);
        let mut update_enabled = self.update_check;
        if ui
            .checkbox(&mut update_enabled, "Check for newer versions on startup")
            .changed()
        {
            self.set_update_check(update_enabled);
        }
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("CONFIG").color(MUTED).size(11.5).strong());
            ui.label(
                egui::RichText::new(self.config_path.display().to_string())
                    .color(MUTED)
                    .size(11.5)
                    .monospace(),
            );
        });
    }

    fn info_card(&self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("CPU").color(MUTED).size(12.5).strong());
                ui.label(egui::RichText::new(self.cpu.description()).color(TEXT));
            });
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("STATUS").color(MUTED).size(12.5).strong());
                match self.cpu.support {
                    Support::Verified => pill(ui, "VERIFIED ON HARDWARE", GREEN, GREEN_BG),
                    Support::Supported => {
                        pill(ui, "SUPPORTED (COMMUNITY TABLES)", BLUE, BLUE_BG)
                    }
                    Support::Unsupported => pill(ui, "UNSUPPORTED", RED, RED_BG),
                }
            });
            if let Some(info) = &self.smu_info {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("SMU").color(MUTED).size(12.5).strong());
                    ui.label(egui::RichText::new(info).color(TEXT));
                });
            }
            if let Some(caps) = self.caps {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("RANGE").color(MUTED).size(12.5).strong());
                    ui.label(
                        egui::RichText::new(format!(
                            "{} .. {:+} mV  ·  conservative limit {} mV  ·  readback {}",
                            caps.min,
                            caps.max,
                            caps.soft_min,
                            if caps.get.is_some() { "yes" } else { "no" }
                        ))
                        .color(TEXT),
                    );
                });
            }
        });
    }

    fn controls(&mut self, ui: &mut egui::Ui) {
        let Some(caps) = self.caps else {
            return;
        };
        let available = self.available_cores().max(1);

        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Curve Optimizer offset")
                        .strong()
                        .size(15.0)
                        .color(TEXT),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let color = if self.offset < caps.soft_min { AMBER } else { ACCENT_LIGHT };
                    ui.label(
                        egui::RichText::new(format!("{} mV", self.offset))
                            .size(26.0)
                            .strong()
                            .color(color),
                    );
                });
            });

            ui.spacing_mut().slider_width = ui.available_width() - 8.0;
            ui.add(
                egui::Slider::new(&mut self.offset, caps.min..=-1)
                    .show_value(false)
                    .clamping(egui::SliderClamping::Always),
            );

            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "Typical range: -10 to {} mV. Start conservative and test stability.",
                        caps.soft_min
                    ))
                    .size(12.0)
                    .color(MUTED),
                );
            });

            if self.offset < caps.soft_min {
                ui.label(
                    egui::RichText::new(format!(
                        "Below the conservative limit ({} mV) — make sure your CPU is stable at this offset.",
                        caps.soft_min
                    ))
                    .size(12.0)
                    .color(AMBER),
                );
            }

            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Cores").color(MUTED));
                ui.add(egui::DragValue::new(&mut self.cores).range(1..=available));
                ui.label(
                    egui::RichText::new(format!("of {available} physical cores"))
                        .color(MUTED)
                        .size(12.5),
                );
            });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let apply_btn = egui::Button::new(
                    egui::RichText::new("Apply & Save")
                        .strong()
                        .color(egui::Color32::from_rgb(22, 14, 9)),
                )
                .fill(ACCENT)
                .stroke(egui::Stroke::new(1.0, ACCENT_LIGHT))
                .corner_radius(9)
                .min_size(egui::vec2(132.0, 34.0));
                if ui.add(apply_btn).clicked() {
                    self.apply();
                }
                if ui
                    .add(egui::Button::new("Reset to 0").min_size(egui::vec2(98.0, 34.0)))
                    .clicked()
                {
                    self.reset();
                }
                if ui
                    .add(egui::Button::new("Refresh").min_size(egui::vec2(84.0, 34.0)))
                    .clicked()
                {
                    if let Ok(config) = config::load(&self.config_path) {
                        self.offset = config.offset.clamp(caps.min, -1);
                        self.cores = config.cores.clamp(1, available);
                    }
                    self.refresh_current();
                }
            });
        });
    }

    fn autostart_row(&mut self, ui: &mut egui::Ui) {
        let mut enabled = self.autostart_installed;
        ui.horizontal(|ui| {
            if ui
                .checkbox(&mut enabled, "Apply saved config at Windows startup")
                .changed()
            {
                self.set_autostart(enabled);
            }
            pill(ui, "runs as SYSTEM", MUTED, TILE);
        });
        if !self.autostart_installed {
            ui.label(
                egui::RichText::new("Offsets reset on reboot unless the startup task is enabled.")
                    .size(12.0)
                    .color(MUTED),
            );
        }
    }

    fn current_offsets_card(&self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Current offsets")
                        .strong()
                        .size(15.0)
                        .color(TEXT),
                );
                ui.label(egui::RichText::new("live from the SMU").size(12.0).color(MUTED));
            });
            if !self.can_read() {
                ui.label(
                    egui::RichText::new(
                        "This CPU does not expose a reliable Curve Optimizer readback; offsets are applied without verification.",
                    )
                    .size(12.5)
                    .color(MUTED),
                );
                return;
            }
            if self.current.is_empty() {
                ui.label(egui::RichText::new("No data.").color(MUTED));
                return;
            }

            let spacing = 8.0;
            let tile_width = ((ui.available_width() - spacing) / 2.0).floor();
            egui::Grid::new("current_offsets")
                .num_columns(2)
                .spacing([spacing, spacing])
                .show(ui, |ui| {
                    for (index, value) in self.current.iter().enumerate() {
                        egui::Frame::new()
                            .fill(TILE)
                            .corner_radius(9)
                            .inner_margin(egui::Margin::symmetric(11, 8))
                            .show(ui, |ui| {
                                ui.set_width(tile_width - 22.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!("Core {index}"))
                                            .color(MUTED)
                                            .size(12.5),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| match value {
                                            Ok(offset) => {
                                                let color = if *offset < 0 {
                                                    GREEN
                                                } else if *offset > 0 {
                                                    AMBER
                                                } else {
                                                    MUTED
                                                };
                                                ui.label(
                                                    egui::RichText::new(format!("{offset:+} mV"))
                                                        .color(color)
                                                        .strong()
                                                        .size(15.0),
                                                );
                                            }
                                            Err(err) => {
                                                ui.label(
                                                    egui::RichText::new("error")
                                                        .color(RED)
                                                        .strong()
                                                        .size(13.5),
                                                )
                                                .on_hover_text(err);
                                            }
                                        },
                                    );
                                });
                            });
                        if index % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
        });
    }

    fn results_card(&self, ui: &mut egui::Ui) {
        if self.results.is_empty() {
            return;
        }
        card(ui, |ui| {
            ui.label(
                egui::RichText::new("Last apply")
                    .strong()
                    .size(15.0)
                    .color(TEXT),
            );
            for r in &self.results {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("Core {}", r.core))
                            .color(MUTED)
                            .size(12.5),
                    );
                    let detail = match (r.actual, r.ok) {
                        (Some(actual), true) => format!("{} mV  →  {actual} mV", r.requested),
                        (Some(actual), false) => {
                            format!("{} mV  →  {actual} mV (readback differs)", r.requested)
                        }
                        (None, true) => format!("{} mV  →  applied (no readback)", r.requested),
                        (None, false) => format!("{} mV  →  not applied", r.requested),
                    };
                    ui.label(
                        egui::RichText::new(detail)
                            .color(if r.ok { TEXT } else { RED })
                            .size(13.0),
                    );
                    if let Some(err) = &r.error {
                        ui.label(egui::RichText::new("error").color(RED).size(12.0))
                            .on_hover_text(err);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if r.ok {
                            pill(ui, "OK", GREEN, GREEN_BG);
                        } else {
                            pill(ui, "FAIL", RED, RED_BG);
                        }
                    });
                });
            }
        });
    }

    fn content(&mut self, ui: &mut egui::Ui) {
        self.poll_update_check();
        self.header(ui);
        ui.add_space(4.0);
        let show_update = self.update_check && matches!(self.update_state, UpdateUi::Available(_));
        self.update_notice(ui);
        if show_update {
            ui.add_space(4.0);
        }

        if let Some(err) = &self.open_error {
            banner(ui, err, BannerKind::Error);
            ui.add_space(2.0);
            card(ui, |ui| {
                ui.label(
                    egui::RichText::new(
                        "PawnIO is required for SMU access. Install it from https://pawnio.eu, make sure the service is running, and start the app as administrator.",
                    )
                    .color(MUTED)
                    .size(13.0),
                );
            });
            self.info_card(ui);
            self.footer(ui);
            return;
        }

        self.info_card(ui);
        self.controls(ui);
        self.autostart_row(ui);

        if let Some((kind, text)) = &self.message {
            banner(ui, text, *kind);
        }

        self.current_offsets_card(ui);
        self.results_card(ui);
        self.footer(ui);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Frame::new()
            .fill(BG)
            .inner_margin(egui::Margin::symmetric(20, 16))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.content(ui);
                    });
            });
    }
}
