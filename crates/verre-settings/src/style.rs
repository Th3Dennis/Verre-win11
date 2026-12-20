use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Layout, Margin, Response, RichText, Sense, Stroke,
    Ui, Vec2, Visuals,
};

pub struct Theme {
    pub dark: bool,
    pub accent: Color32,
    pub window: Color32,
    pub sidebar: Color32,
    pub card: Color32,
    pub hairline: Color32,
    pub text: Color32,
    pub weak: Color32,
}

impl Theme {
    pub fn new(dark: bool, accent: [u8; 3]) -> Self {
        let accent = Color32::from_rgb(accent[0], accent[1], accent[2]);
        if dark {
            Self {
                dark,
                accent,
                window: Color32::from_rgb(0x1e, 0x1e, 0x20),
                sidebar: Color32::from_rgb(0x2a, 0x2a, 0x2d),
                card: Color32::from_rgb(0x2c, 0x2c, 0x2f),
                hairline: Color32::from_white_alpha(18),
                text: Color32::from_white_alpha(235),
                weak: Color32::from_white_alpha(140),
            }
        } else {
            Self {
                dark,
                accent,
                window: Color32::from_rgb(0xf5, 0xf5, 0xf7),
                sidebar: Color32::from_rgb(0xe9, 0xe9, 0xec),
                card: Color32::WHITE,
                hairline: Color32::from_black_alpha(18),
                text: Color32::from_black_alpha(225),
                weak: Color32::from_black_alpha(120),
            }
        }
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let mut visuals = if self.dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        visuals.panel_fill = self.window;
        visuals.window_fill = self.window;
        visuals.extreme_bg_color = if self.dark {
            Color32::from_rgb(0x1a, 0x1a, 0x1c)
        } else {
            Color32::WHITE
        };
        visuals.override_text_color = Some(self.text);
        visuals.selection.bg_fill = self.accent;
        visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        visuals.hyperlink_color = self.accent;
        for widgets in [
            &mut visuals.widgets.noninteractive,
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
        ] {
            widgets.corner_radius = CornerRadius::same(6);
        }
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, self.hairline);
        visuals.widgets.inactive.weak_bg_fill = if self.dark {
            Color32::from_white_alpha(22)
        } else {
            Color32::from_black_alpha(12)
        };
        visuals.widgets.inactive.bg_fill = visuals.widgets.inactive.weak_bg_fill;
        visuals.widgets.hovered.bg_stroke = Stroke::NONE;
        visuals.widgets.inactive.bg_stroke = Stroke::NONE;
        visuals.slider_trailing_fill = true;
        ctx.set_visuals(visuals);
        ctx.global_style_mut(|style| {
            style.spacing.item_spacing = Vec2::new(8.0, 6.0);
            style.spacing.button_padding = Vec2::new(10.0, 4.0);
            style.spacing.interact_size.y = 24.0;
        });
    }

    pub fn title(&self, ui: &mut Ui, text: &str) {
        ui.label(
            RichText::new(text)
                .font(FontId::proportional(20.0))
                .strong(),
        );
        ui.add_space(10.0);
    }

    pub fn group_label(&self, ui: &mut Ui, text: &str) {
        ui.add_space(10.0);
        ui.label(RichText::new(text).strong());
        ui.add_space(2.0);
    }

    pub fn note(&self, ui: &mut Ui, text: &str) {
        ui.label(RichText::new(text).color(self.weak).size(12.0));
    }

    // Rounded group of rows, like a macOS settings card
    pub fn card<R>(&self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
        egui::Frame::new()
            .fill(self.card)
            .corner_radius(CornerRadius::same(10))
            .stroke(Stroke::new(1.0, self.hairline))
            .inner_margin(Margin::symmetric(14, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                add(ui)
            })
            .inner
    }

    pub fn divider(&self, ui: &mut Ui) {
        let rect = ui.available_rect_before_wrap();
        let y = rect.top() + 3.0;
        ui.painter()
            .hline(rect.x_range(), y, Stroke::new(1.0, self.hairline));
        ui.add_space(6.0);
    }

    // Label on the left, control aligned right
    pub fn row<R>(&self, ui: &mut Ui, label: &str, control: impl FnOnce(&mut Ui) -> R) -> R {
        ui.horizontal(|ui| {
            ui.set_min_height(30.0);
            ui.label(label);
            ui.with_layout(Layout::right_to_left(Align::Center), control)
                .inner
        })
        .inner
    }

    // A colour dot like the macOS accent picker; None draws the multicolour Windows choice
    pub fn swatch(&self, ui: &mut Ui, rgb: Option<[u8; 3]>, selected: bool) -> Response {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
        let painter = ui.painter();
        let center = rect.center();
        match rgb {
            Some([r, g, b]) => {
                painter.circle_filled(center, 9.0, Color32::from_rgb(r, g, b));
            }
            None => {
                let colours = verre_core::theme::ACCENTS;
                for (i, (_, [r, g, b])) in colours.iter().enumerate() {
                    let start = i as f32 / colours.len() as f32 * std::f32::consts::TAU;
                    let end = (i + 1) as f32 / colours.len() as f32 * std::f32::consts::TAU;
                    let points: Vec<_> = std::iter::once(center)
                        .chain((0..=6).map(|k| {
                            let a = start + (end - start) * k as f32 / 6.0;
                            center + Vec2::angled(a) * 9.0
                        }))
                        .collect();
                    painter.add(egui::Shape::convex_polygon(
                        points,
                        Color32::from_rgb(*r, *g, *b),
                        Stroke::NONE,
                    ));
                }
            }
        }
        if selected {
            painter.circle_stroke(center, 10.5, Stroke::new(2.0, self.text));
            painter.circle_filled(center, 3.0, Color32::WHITE);
        }
        response
    }

    pub fn toggle_row(&self, ui: &mut Ui, label: &str, on: &mut bool) -> bool {
        self.row(ui, label, |ui| self.toggle(ui, on)).changed()
    }

    pub fn toggle(&self, ui: &mut Ui, on: &mut bool) -> Response {
        let size = Vec2::new(38.0, 22.0);
        let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
        if response.clicked() {
            *on = !*on;
            response.mark_changed();
        }
        if ui.is_rect_visible(rect) {
            let t = ui.ctx().animate_bool_responsive(response.id, *on);
            let off = if self.dark {
                Color32::from_white_alpha(40)
            } else {
                Color32::from_black_alpha(30)
            };
            let fill = lerp_color(off, self.accent, t);
            let fill = if ui.is_enabled() {
                fill
            } else {
                fill.gamma_multiply(0.5)
            };
            let radius = rect.height() / 2.0;
            ui.painter().rect_filled(rect, radius, fill);
            let knob_x = egui::lerp(rect.left() + radius..=rect.right() - radius, t);
            let center = egui::pos2(knob_x, rect.center().y);
            ui.painter().circle_filled(
                center + Vec2::new(0.0, 0.5),
                radius - 1.5,
                Color32::from_black_alpha(40),
            );
            ui.painter()
                .circle_filled(center, radius - 2.0, Color32::WHITE);
        }
        response
    }

    pub fn sidebar_item(&self, ui: &mut Ui, label: &str, color: Color32, selected: bool) -> bool {
        let width = ui.available_width();
        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::click());
        let painter = ui.painter();
        if selected {
            painter.rect_filled(rect, 6.0, self.accent);
        } else if response.hovered() {
            painter.rect_filled(rect, 6.0, self.hairline);
        }
        let icon = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 18.0, rect.center().y),
            Vec2::splat(18.0),
        );
        painter.rect_filled(icon, 5.0, color);
        painter.text(
            icon.center(),
            egui::Align2::CENTER_CENTER,
            label.chars().next().unwrap_or(' '),
            FontId::proportional(11.0),
            Color32::WHITE,
        );
        painter.text(
            egui::pos2(rect.left() + 36.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            FontId::proportional(14.0),
            if selected { Color32::WHITE } else { self.text },
        );
        response.clicked()
    }
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}
