//! The page: a welcome screen, drag and drop (and an Open button), then the answer.

use crate::triage::{Look, MAX_BYTES, look};
use craft_anything_evidence::Confidence;
use egui::{Align, Color32, FontData, FontDefinitions, FontFamily, FontId, Label, Layout, RichText, TextStyle, vec2};
#[allow(clippy::disallowed_types)] // The browser has one thread: nothing can wait here.
use std::sync::{Arc, Mutex, PoisonError};

// A few tokens copied from the desktop app's Studio theme (crates/ui-egui/src/theme.rs).
const CANVAS: Color32 = Color32::from_rgb(0x0e, 0x0e, 0x0f);
const CARD: Color32 = Color32::from_rgb(0x1a, 0x1a, 0x1c);
const CARD_BORDER: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x2e);
const TEXT: Color32 = Color32::from_rgb(0xec, 0xec, 0xf0);
const TEXT_DIM: Color32 = Color32::from_rgb(0xa9, 0xa9, 0xb2);
/// The app colour (getartcraft.com's deep accent), as in the desktop app.
const BRAND: Color32 = Color32::from_rgb(0x16, 0x59, 0xc4);
/// The app colour as text on the dark background (getartcraft.com's light accent).
const BRAND_INK: Color32 = Color32::from_rgb(0x74, 0xaa, 0xff);
const SEEN_IT: Color32 = Color32::from_rgb(0x3f, 0xb2, 0x7f);
const WORKED_OUT: Color32 = Color32::from_rgb(0x5b, 0x8d, 0xef);
const BEST_GUESS: Color32 = Color32::from_rgb(0xe0, 0xa2, 0x3a);

const DROP_BORDER: Color32 = Color32::from_rgb(0x68, 0x74, 0x88);
const DROP_ACTIVE: Color32 = Color32::from_rgb(0x17, 0x26, 0x3c);
const MAX_COLUMN_WIDTH: f32 = 760.0;
const NARROW_COLUMN: f32 = 520.0;
const FACT_LABEL_WIDTH: f32 = 152.0;
const BODY_SIZE: f32 = 16.0;
const SUPPORT_SIZE: f32 = 14.0;
const OPEN_HEIGHT: f32 = 44.0;
const OPEN_RADIUS: u8 = 8;

fn heading_family() -> FontFamily {
    FontFamily::Name("heading".into())
}

/// A file handed over from outside a frame (the browser's file picker).
/// A file (name and contents), or a plain message saying why it couldn't be read.
#[allow(clippy::disallowed_types)]
pub type Inbox = Arc<Mutex<Option<Result<(String, Vec<u8>), String>>>>;

pub struct Viewer {
    look: Option<Look>,
    error: Option<String>,
    inbox: Inbox,
    /// Opens the browser's file picker; its result arrives in `inbox`.
    open: Box<dyn Fn()>,
    /// Reads a dropped file (asynchronously in the browser); its contents arrive in `inbox`.
    read_drop: Box<dyn Fn(egui::DroppedFileHandle)>,
}

impl Viewer {
    pub fn new(inbox: Inbox, open: Box<dyn Fn()>, read_drop: Box<dyn Fn(egui::DroppedFileHandle)>) -> Self {
        Viewer { look: None, error: None, inbox, open, read_drop }
    }

    pub fn setup(ctx: &egui::Context) {
        let mut fonts = FontDefinitions::default();
        fonts.font_data.insert("DM Sans".into(), Arc::new(FontData::from_static(include_bytes!("../../../assets/fonts/DMSans-Regular.ttf"))));
        fonts.font_data.insert("DM Sans Bold".into(), Arc::new(FontData::from_static(include_bytes!("../../../assets/fonts/DMSans-Bold.ttf"))));
        let regular = fonts.families.entry(FontFamily::Proportional).or_default();
        regular.insert(0, "DM Sans".into());
        let mut headings = regular.clone();
        headings.insert(0, "DM Sans Bold".into());
        fonts.families.insert(heading_family(), headings);
        ctx.set_fonts(fonts);

        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = CANVAS;
        visuals.window_fill = CARD;
        visuals.override_text_color = Some(TEXT);
        visuals.selection.bg_fill = BRAND;
        visuals.hyperlink_color = BRAND_INK;
        // The desktop app's Studio theme is dark; don't follow the system's light preference.
        ctx.set_theme(egui::ThemePreference::Dark);
        ctx.set_visuals_of(egui::Theme::Dark, visuals);
        ctx.style_mut_of(egui::Theme::Dark, |style| {
            style.text_styles.insert(TextStyle::Heading, FontId::new(32.0, heading_family()));
            style.text_styles.insert(TextStyle::Body, FontId::proportional(BODY_SIZE));
            style.text_styles.insert(TextStyle::Button, FontId::new(BODY_SIZE, heading_family()));
            style.text_styles.insert(TextStyle::Small, FontId::proportional(SUPPORT_SIZE));
            style.text_styles.insert(TextStyle::Monospace, FontId::monospace(SUPPORT_SIZE));
        });
    }

    fn take(&mut self, name: String, bytes: &[u8]) {
        if bytes.len() > MAX_BYTES {
            self.error = Some(format!("{name} is larger than {} MB, which is more than the web viewer reads.", MAX_BYTES / (1024 * 1024)));
            return;
        }
        self.error = None;
        self.look = Some(look(&name, bytes));
    }

    /// Draw the viewer and return a status to announce when a file finishes opening.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> Option<&str> {
        let ctx = ui.ctx().clone();
        let dropped = ctx.input_mut(|i| std::mem::take(&mut i.raw.dropped_files));
        if let Some(f) = dropped.into_iter().next() {
            (self.read_drop)(f);
        }
        let picked = self.inbox.lock().unwrap_or_else(PoisonError::into_inner).take();
        let changed = picked.is_some();
        match picked {
            Some(Ok((name, bytes))) => self.take(name, &bytes),
            Some(Err(e)) => self.error = Some(e),
            None => {}
        }
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());

        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let viewport = ui.available_width();
                let padding = if viewport < NARROW_COLUMN { 16.0 } else { 24.0 };
                let width = (viewport - 2.0 * padding).clamp(0.0, MAX_COLUMN_WIDTH);
                ui.vertical_centered(|ui| {
                    ui.add_space(if width < NARROW_COLUMN { 32.0 } else { 64.0 });
                    ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
                        ui.set_width(width);
                        ui.vertical_centered(|ui| {
                            centered(ui, RichText::new("Craft Anything").small().color(TEXT_DIM));
                            ui.add_space(4.0);
                            let size = if width < NARROW_COLUMN { 28.0 } else { 32.0 };
                            centered(ui, RichText::new("Inspect a file").heading().size(size));
                            centered(ui, RichText::new("Identify its format and see what it runs on.").color(TEXT_DIM));
                        });
                        ui.add_space(24.0);
                        self.file_box(ui, hovering, self.look.is_some());
                        if let Some(error) = &self.error {
                            ui.add_space(16.0);
                            card(ui, |ui| {
                                ui.label(RichText::new("Couldn’t open the file").font(FontId::new(BODY_SIZE, heading_family())).color(BEST_GUESS));
                                ui.add(Label::new(error).wrap());
                            });
                        }
                        if let Some(result) = &self.look {
                            ui.add_space(16.0);
                            show_look(ui, result);
                        }
                        ui.add_space(20.0);
                        ui.vertical_centered(|ui| {
                            ui.hyperlink_to("Get the desktop app", "https://github.com/storytold/craft-anything/releases/latest");
                        });
                    });
                    ui.add_space(32.0);
                });
            });
        });

        if changed { self.error.as_deref().or_else(|| self.look.as_ref().map(|look| look.summary.as_str())) } else { None }
    }

    fn file_box(&self, ui: &mut egui::Ui, hovering: bool, compact: bool) {
        let fill = if hovering { DROP_ACTIVE } else { CARD };
        let border = if hovering { BRAND_INK } else { DROP_BORDER };
        let padding = if compact {
            12.0
        } else if ui.available_width() < NARROW_COLUMN {
            20.0
        } else {
            28.0
        };
        egui::Frame::new().fill(fill).stroke(egui::Stroke::new(1.0, border)).corner_radius(12.0).inner_margin(padding).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                let prompt = if hovering {
                    "Release to inspect the file"
                } else if compact {
                    "Drop another file here"
                } else {
                    "Drop a file here"
                };
                centered(ui, RichText::new(prompt).font(FontId::new(if compact { BODY_SIZE } else { 20.0 }, heading_family())));
                ui.add_space(if compact { 4.0 } else { 10.0 });
                let open = ui.add(
                    egui::Button::new(RichText::new("Open a file…").color(Color32::WHITE))
                        .fill(BRAND)
                        .min_size(vec2(ui.available_width().min(160.0), OPEN_HEIGHT))
                        .corner_radius(OPEN_RADIUS),
                );
                if open.has_focus() {
                    ui.painter().rect_stroke(open.rect.expand(2.0), OPEN_RADIUS + 2, egui::Stroke::new(2.0, BRAND_INK), egui::StrokeKind::Outside);
                }
                if open.clicked() {
                    (self.open)();
                }
                if !compact {
                    ui.add_space(10.0);
                    centered(ui, RichText::new("Your file stays in this browser.").small().color(TEXT_DIM));
                }
            });
        });
    }
}

fn centered(ui: &mut egui::Ui, text: RichText) {
    ui.add(Label::new(text).wrap().halign(Align::Center));
}

fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let padding = if ui.available_width() < NARROW_COLUMN { 16.0 } else { 24.0 };
    egui::Frame::new().fill(CARD).stroke(egui::Stroke::new(1.0, CARD_BORDER)).corner_radius(12.0).inner_margin(padding).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

fn show_look(ui: &mut egui::Ui, l: &Look) {
    card(ui, |ui| {
        ui.add(Label::new(RichText::new(&l.file_name).heading().size(22.0)).wrap());
        ui.add_space(4.0);
        ui.add(Label::new(&l.summary).wrap());
        let (color, label) = match l.confidence {
            Confidence::Observed => (SEEN_IT, "Seen it"),
            Confidence::Derived => (WORKED_OUT, "Worked it out"),
            Confidence::Inferred => (BEST_GUESS, "Best guess"),
        };
        ui.label(RichText::new(label).color(color).small());
        ui.add_space(16.0);
        let stacked = ui.available_width() < NARROW_COLUMN;
        for (key, value) in &l.facts {
            let label = RichText::new(key).color(TEXT_DIM).small();
            let value = if matches!(key.as_str(), "SHA-256" | "Entry point") { RichText::new(value).monospace() } else { RichText::new(value) };
            if stacked {
                ui.add(Label::new(label).wrap());
                ui.add(Label::new(value).wrap());
            } else {
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(vec2(FACT_LABEL_WIDTH, 0.0), Layout::top_down(Align::Min), |ui| {
                        ui.set_width(FACT_LABEL_WIDTH);
                        ui.add(Label::new(label).wrap());
                    });
                    ui.add(Label::new(value).wrap());
                });
            }
            ui.add_space(6.0);
        }
        if !l.limitations.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new("What this can't tell you").font(FontId::new(BODY_SIZE, heading_family())));
            for limitation in &l.limitations {
                ui.add(Label::new(RichText::new(limitation).small().color(TEXT_DIM)).wrap());
            }
        }
        if !l.details.is_empty() {
            ui.add_space(12.0);
            egui::CollapsingHeader::new("All details (JSON)").show(ui, |ui| {
                ui.add(Label::new(RichText::new(&l.details).monospace()).wrap());
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Pos2, Rect, Shape, Vec2};

    fn text_bounds(output: &egui::FullOutput, wanted: &str) -> Rect {
        fn find(shape: &Shape, wanted: &str) -> Option<Rect> {
            match shape {
                Shape::Text(t) if t.galley.text() == wanted => Some(t.visual_bounding_rect()),
                Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, wanted)),
                _ => None,
            }
        }
        output.shapes.iter().find_map(|clipped| find(&clipped.shape, wanted)).unwrap_or_else(|| panic!("missing text {wanted:?}"))
    }

    fn render(viewer: &mut Viewer, width: f32) -> egui::FullOutput {
        let ctx = egui::Context::default();
        Viewer::setup(&ctx);
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 850.0))), ..Default::default() };
        let render = |input, viewer: &mut Viewer| {
            ctx.run_ui(input, |ui| {
                viewer.ui(ui);
            })
        };
        render(input.clone(), viewer).textures_delta.clear();
        let mut output = render(input, viewer);
        output.textures_delta.clear();
        output
    }

    #[test]
    fn the_open_button_sits_below_the_drop_prompt_in_the_center() {
        let mut viewer = Viewer::new(Inbox::default(), Box::new(|| {}), Box::new(|_| {}));
        let width = 1440.0;
        let output = render(&mut viewer, width);
        let button = text_bounds(&output, "Open a file…");
        assert!((button.center().x - width / 2.0).abs() < 5.0, "the open button was at {button:?}");
        let prompt = text_bounds(&output, "Drop a file here");
        assert!(button.top() > prompt.bottom(), "{button:?} should follow {prompt:?}");
    }

    #[test]
    fn wide_results_align_values_after_different_label_widths() {
        let mut viewer = Viewer::new(Inbox::default(), Box::new(|| {}), Box::new(|_| {}));
        viewer.look = Some(Look {
            file_name: "sample.bin".into(),
            summary: "A sample file.".into(),
            confidence: Confidence::Observed,
            facts: vec![("Size".into(), "first value".into()), ("Entropy (first 4 MB)".into(), "second value".into())],
            limitations: Vec::new(),
            details: String::new(),
        });
        let output = render(&mut viewer, 1440.0);
        let first = text_bounds(&output, "first value");
        let second = text_bounds(&output, "second value");
        assert!((first.left() - second.left()).abs() < 2.0, "{first:?} and {second:?} should align");
    }

    #[test]
    fn narrow_results_stack_fact_labels_and_wrap_long_values() {
        let mut viewer = Viewer::new(Inbox::default(), Box::new(|| {}), Box::new(|_| {}));
        let hash = "a".repeat(64);
        viewer.look = Some(Look {
            file_name: format!("{}.bin", "sample".repeat(13)),
            summary: "A sample file.".into(),
            confidence: Confidence::Observed,
            facts: vec![("SHA-256".into(), hash.clone())],
            limitations: Vec::new(),
            details: String::new(),
        });
        let width = 320.0;
        let output = render(&mut viewer, width);
        let label = text_bounds(&output, "SHA-256");
        let value = text_bounds(&output, &hash);
        assert!(value.top() > label.bottom(), "{value:?} should be below {label:?}");
        assert!(value.left() > 0.0 && value.right() < width, "{value:?} should fit the viewport");
    }
}
