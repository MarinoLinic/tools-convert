use super::*;
use egui::{Color32, Frame, RichText};
const ACCENT: Color32 = Color32::from_rgb(235, 190, 114);

pub fn options() -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1010., 650.])
            .with_min_inner_size([770., 480.])
            .with_app_id("file-convert")
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("app-icon.png"))
                    .expect("embedded File Convert icon"),
            ),
        ..Default::default()
    }
}

pub fn configure(ctx: &egui::Context) {
    let mut visual = egui::Visuals::dark();
    visual.panel_fill = Color32::from_rgb(23, 29, 25);
    visual.window_fill = Color32::from_rgb(29, 38, 32);
    visual.interact_cursor = Some(egui::CursorIcon::PointingHand);
    ctx.set_visuals(visual);
    ctx.style_mut_of(ctx.theme(), |style| {
        style.spacing.item_spacing = egui::vec2(8., 8.);
        style.spacing.button_padding = egui::vec2(10., 6.);
        style.interaction.selectable_labels = false;
    });
}

#[derive(Default)]
pub struct Desktop {
    rows: Vec<Row>,
    selected: Option<usize>,
    output: Option<PathBuf>,
    worker: Option<mpsc::Receiver<(usize, String)>>,
    destination_picker: Option<mpsc::Receiver<Option<PathBuf>>>,
    inputs_picker: Option<mpsc::Receiver<Vec<PathBuf>>>,
    target: usize,
    remaining: usize,
}

struct Row {
    path: PathBuf,
    result: String,
}

impl eframe::App for Desktop {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        if let Some(ref picker) = self.inputs_picker
            && let Ok(paths) = picker.try_recv()
        {
            self.inputs_picker = None;
            for path in paths {
                if !self.rows.iter().any(|row| row.path == path) {
                    self.rows.push(Row {
                        path,
                        result: "Ready".into(),
                    });
                }
            }
        }
        if let Some(ref picker) = self.destination_picker
            && let Ok(path) = picker.try_recv()
        {
            self.destination_picker = None;
            if path.is_some() {
                self.output = path;
            }
        }
        if let Some(ref reports) = self.worker {
            for (row, result) in reports.try_iter().take(64) {
                self.rows[row].result = result;
                self.remaining -= 1;
            }
            if self.remaining == 0 {
                self.worker = None;
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(32));
            }
        }
        if self.inputs_picker.is_some() || self.destination_picker.is_some() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(65));
        }

        egui::Panel::top("title")
            .frame(
                Frame::new()
                    .inner_margin(19)
                    .fill(Color32::from_rgb(30, 46, 36)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("File Convert").size(27.).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(format!("{} files", self.rows.len())).color(ACCENT));
                    });
                });
            });

        egui::Panel::right("inspector")
            .exact_size(278.)
            .frame(
                Frame::new()
                    .inner_margin(17)
                    .fill(Color32::from_rgb(29, 38, 32)),
            )
            .show(ui, |ui| {
                ui.heading("Output");
                egui::ComboBox::from_id_salt("target-format")
                    .selected_text(if self.target == 0 {
                        "Keep original format"
                    } else {
                        TARGETS[self.target]
                    })
                    .show_ui(ui, |ui| {
                        for (index, target) in TARGETS.iter().enumerate() {
                            ui.selectable_value(
                                &mut self.target,
                                index,
                                if *target == "same" {
                                    "Keep original format"
                                } else {
                                    target
                                },
                            );
                        }
                    });
                let can_pick = self.worker.is_none() && self.destination_picker.is_none();
                if ui
                    .add_enabled(can_pick, egui::Button::new("Choose folder…"))
                    .clicked()
                {
                    let ctx = ui.ctx().clone();
                    let (tx, rx) = mpsc::channel();
                    self.destination_picker = Some(rx);
                    std::thread::spawn(move || {
                        let _ = tx.send(rfd::FileDialog::new().pick_folder());
                        ctx.request_repaint();
                    });
                }
                if let Some(output) = &self.output {
                    ui.label(output.to_string_lossy());
                }
                let ready = self.worker.is_none() && self.output.is_some() && !self.rows.is_empty();
                if ui
                    .add_enabled(
                        ready,
                        egui::Button::new(
                            RichText::new("Convert files")
                                .color(Color32::from_rgb(30, 34, 28))
                                .strong(),
                        )
                        .fill(ACCENT),
                    )
                    .clicked()
                {
                    let inputs: Vec<_> = self.rows.iter().map(|r| r.path.clone()).collect();
                    let output = self.output.clone().expect("validated destination");
                    let target = TARGETS[self.target];
                    let (tx, rx) = mpsc::channel();
                    self.remaining = inputs.len();
                    self.worker = Some(rx);
                    let ctx = ui.ctx().clone();
                    std::thread::spawn(move || {
                        for (index, input) in inputs.into_iter().enumerate() {
                            let result =
                                plan(&input, target, &output).and_then(|job| execute(&job));
                            let result = result
                                .map(|path| format!("Saved {}", path.display()))
                                .unwrap_or_else(|err| format!("{err:#}"));
                            if tx.send((index, result)).is_err() {
                                break;
                            }
                            ctx.request_repaint();
                        }
                    });
                }
                ui.separator();
                if let Some(row) = self.selected.and_then(|index| self.rows.get(index)) {
                    ui.heading("File details");
                    ui.label(row.path.to_string_lossy());
                    ui.label(&row.result);
                }
            });

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .inner_margin(17)
                    .fill(Color32::from_rgb(23, 29, 25)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("Conversion queue");
                    let idle = self.worker.is_none() && self.inputs_picker.is_none();
                    if ui
                        .add_enabled(idle, egui::Button::new("Add files…"))
                        .clicked()
                    {
                        let ctx = ui.ctx().clone();
                        let (tx, rx) = mpsc::channel();
                        self.inputs_picker = Some(rx);
                        std::thread::spawn(move || {
                            let _ =
                                tx.send(rfd::FileDialog::new().pick_files().unwrap_or_default());
                            ctx.request_repaint();
                        });
                    }
                });
                ui.separator();
                if self.rows.is_empty() {
                    ui.label("Add files to the queue, then choose a format and destination.");
                }
                egui::ScrollArea::vertical().show_rows(ui, 37., self.rows.len(), |ui, range| {
                    for index in range {
                        let row = &self.rows[index];
                        let name = row.path.file_name().unwrap_or_default().to_string_lossy();
                        let (rect, response) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 37.),
                            egui::Sense::click(),
                        );
                        let selected = self.selected == Some(index);
                        let painter = ui.painter();
                        if selected || response.hovered() {
                            painter.rect_filled(
                                rect,
                                6.,
                                if selected {
                                    Color32::from_rgb(48, 66, 52)
                                } else {
                                    Color32::from_rgb(33, 44, 36)
                                },
                            );
                        }
                        if selected {
                            let stripe = egui::Rect::from_center_size(
                                egui::pos2(rect.left() + 2., rect.center().y),
                                egui::vec2(3., 19.),
                            );
                            painter.rect_filled(stripe, 2., ACCENT);
                        }
                        let status = if row.result.starts_with("Saved ") {
                            "Saved"
                        } else if row.result == "Ready" {
                            "Ready"
                        } else {
                            "Review"
                        };
                        let text_bounds = egui::Rect::from_min_max(
                            rect.left_top(),
                            egui::pos2(rect.right() - 90., rect.bottom()),
                        );
                        painter.with_clip_rect(text_bounds).text(
                            rect.left_center() + egui::vec2(13., 0.),
                            egui::Align2::LEFT_CENTER,
                            name,
                            egui::FontId::proportional(14.),
                            Color32::from_rgb(234, 239, 234),
                        );
                        painter.text(
                            rect.right_center() - egui::vec2(12., 0.),
                            egui::Align2::RIGHT_CENTER,
                            status,
                            egui::FontId::proportional(12.),
                            if status == "Ready" {
                                Color32::from_rgb(160, 175, 162)
                            } else {
                                ACCENT
                            },
                        );
                        if response.clicked() {
                            self.selected = Some(index);
                        }
                    }
                });
            });
    }
}

pub fn capture(output: PathBuf) -> Result<()> {
    anyhow::ensure!(!output.exists(), "Choose a new PNG destination");
    let verify = output.clone();
    let mut options = options();
    options.viewport = options.viewport.with_visible(false).with_active(false);
    eframe::run_native(
        "File Convert review",
        options,
        Box::new(move |cc| {
            configure(&cc.egui_ctx);
            let app = Desktop {
                rows: vec![
                    Row {
                        path: "Harbor photograph.png".into(),
                        result: "Ready".into(),
                    },
                    Row {
                        path: "Interview.wav".into(),
                        result: "Ready".into(),
                    },
                    Row {
                        path: "Short film.mov".into(),
                        result: "Ready".into(),
                    },
                ],
                selected: Some(0),
                ..Default::default()
            };
            Ok(Box::new(Review {
                app,
                output: Some(output),
                frames: 0,
            }))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    anyhow::ensure!(
        verify.is_file(),
        "The hidden renderer did not return a screenshot"
    );
    Ok(())
}

struct Review {
    app: Desktop,
    output: Option<PathBuf>,
    frames: u8,
}

impl eframe::App for Review {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
        ctx.request_repaint();
    }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.app.ui(ui, frame);
        self.frames = self.frames.saturating_add(1);
        if self.frames == 4
            && let Some(output) = self.output.take()
        {
            let ctx = ui.ctx().clone();
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Screenshot(
                    egui::ScreenshotCallback::new(move |image| {
                        let pixels: Vec<_> = image
                            .pixels
                            .iter()
                            .flat_map(|color| color.to_array())
                            .collect();
                        let [width, height] = image.size;
                        let _ = image::save_buffer(
                            &output,
                            &pixels,
                            width as u32,
                            height as u32,
                            image::ColorType::Rgba8,
                        );
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }),
                ));
        }
        if self.frames == 120 {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}
