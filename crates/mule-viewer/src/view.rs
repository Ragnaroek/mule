/// common functions and types for the various binary view implementations
use egui::{
    Align2, Color32, Frame, Margin, Pos2, Rect, Response, RichText, Sense, Stroke, Ui, Vec2,
};

pub trait BinaryViewWidget {
    fn show(&mut self, ui: &mut egui::Ui);
}

// TileWidget

const SELECTED_BORDER_COLOUR: Color32 = Color32::from_rgb(230, 126, 34);

pub struct TileWidget {
    id: String,
    title: String,
    selected: bool,
    selectable: bool,
}

impl TileWidget {
    pub fn new(id: String, title: String) -> TileWidget {
        return TileWidget {
            id,
            title,
            selected: false,
            selectable: true,
        };
    }

    /// disable click selection of the whole tile.
    /// Necessary if the inner components of the tile want
    /// to receive clicks and selection is handled there.
    pub fn not_selectable(&mut self) {
        self.selectable = false;
    }

    pub fn set_selected(&mut self, selected: bool) {
        self.selected = selected;
    }

    pub fn is_selected(&self) -> bool {
        self.selected
    }

    pub fn show(&self, ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui)) -> Response {
        let (fill, border) = if self.selected {
            (
                SELECTED_BORDER_COLOUR.gamma_multiply(0.06),
                SELECTED_BORDER_COLOUR,
            )
        } else {
            (
                Color32::TRANSPARENT,
                ui.visuals().widgets.noninteractive.bg_stroke.color,
            )
        };

        let inner_response = Frame::new()
            .fill(fill)
            .stroke(Stroke::new(1.0, border))
            .inner_margin(Margin::same(6))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(&self.title)
                        .monospace()
                        .strong()
                        .color(Color32::from_rgb(230, 126, 34)), //.color(egui::Color32::LIGHT_YELLOW),
                );
                ui.separator();
                body(ui);
            });

        if self.selectable {
            ui.interact(
                inner_response.response.rect, // The area of the frame
                ui.id().with(&self.id),       // A unique ID for this interaction
                egui::Sense::click(),         // We want to sense clicks
            )
        } else {
            inner_response.response
        }
    }
}

// Size Bar Renderings (for Tile detail sections)

pub const BAR_FILE_COLOR: Color32 = Color32::from_rgb(0xe8, 0x89, 0x2b);
pub const BAR_MEM_COLOR: Color32 = Color32::from_rgb(0x4a, 0xa3, 0xdf);
pub const BAR_OFFCUT_COLOR: Color32 = Color32::from_rgb(0x6e, 0x6e, 0x6e);
pub const BAR_VALUE_WIDTH: f32 = 72.0; // fixed value column, fits "not loaded"
pub const BAR_FONT_SIZE: f32 = 11.0;
pub const BAR_TRACK_HEIGHT: f32 = 8.0;

pub const BAR_TRACK_COLOR: Color32 = Color32::from_rgb(0x2c, 0x2c, 0x2c);
pub const BAR_HATCH_COLOR: Color32 = Color32::from_rgb(0x3a, 0x3a, 0x3a);
pub const BAR_DIM_TEXT: Color32 = Color32::from_rgb(0x9a, 0x9a, 0x9a);

/// One bar row: "file [====    ] 676 B"
/// may_used_span = Some((start, len)) relative to the track; None = "not loaded" (hatched)
/// may_alloc_span = Some((start, len)) relative to the track; space that been allocated, but not necessarily used
pub fn size_bar(
    ui: &mut Ui,
    label: &str,
    used_spans: &[(u64, u64)],
    may_alloc_span: Option<(u64, u64)>,
    total: u64,
    color: Color32,
    track_size: Vec2,
) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(label)
                .font(egui::FontId::monospace(BAR_FONT_SIZE))
                .color(BAR_DIM_TEXT),
        );

        let (rect, _response) = ui.allocate_exact_size(track_size, Sense::hover());
        let painter = ui.painter_at(rect); // clipped to the track
        painter.rect_filled(rect, 2.0, BAR_TRACK_COLOR);

        if let Some((start, len)) = may_alloc_span {
            paint_span(&painter, rect, total, start, len, BAR_OFFCUT_COLOR);
        }

        let mut total_len = 0;
        if used_spans.is_empty() {
            paint_hatch(&painter, rect);
        } else {
            for used_span in used_spans {
                if total > 0 && used_span.1 > 0 {
                    paint_span(&painter, rect, total, used_span.0, used_span.1, color);
                    total_len += used_span.1;
                } // else: size 0: empty track
            }
        }

        let text = if used_spans.is_empty() {
            "not loaded".to_owned()
        } else {
            format!("{} B", total_len)
        };

        let text_color = if used_spans.is_empty() {
            BAR_DIM_TEXT
        } else {
            ui.visuals().text_color()
        };

        let (value_rect, _) = ui.allocate_exact_size(
            Vec2::new(BAR_VALUE_WIDTH, ui.spacing().interact_size.y),
            Sense::hover(),
        );
        ui.painter().text(
            value_rect.right_center(),
            Align2::RIGHT_CENTER,
            text,
            egui::FontId::monospace(BAR_FONT_SIZE),
            text_color,
        );

        /*
        match may_used_span {
            Some((start, len)) if total > 0 && len > 0 => {
                paint_span(&painter, rect, total, start, len, color)
            }
            Some(_) => {} // size 0: empty track
            None => paint_hatch(&painter, rect),
        }

        let text = match may_used_span {
            Some((_, len)) => format!("{len} B"),
            None => "not loaded".to_owned(),
        };
        let text_color = if may_used_span.is_some() {
            ui.visuals().text_color()
        } else {
            BAR_DIM_TEXT
        };

        let (value_rect, _) = ui.allocate_exact_size(
            Vec2::new(BAR_VALUE_WIDTH, ui.spacing().interact_size.y),
            Sense::hover(),
        );
        ui.painter().text(
            value_rect.right_center(),
            Align2::RIGHT_CENTER,
            text,
            egui::FontId::monospace(BAR_FONT_SIZE),
            text_color,
        );

        if let Some((start, len)) = may_used_span {
            response.on_hover_text(format!("0x{start:x} – 0x{:x} ({len} B)", start + len));
        }
        */
    });
}

fn paint_span(
    painter: &egui::Painter,
    rect: Rect,
    total: u64,
    start: u64,
    len: u64,
    color: Color32,
) {
    let x0 = rect.left() + rect.width() * (start as f32 / total as f32);
    let w = (rect.width() * (len as f32 / total as f32)).max(2.0); // tiny spans stay visible
    let fill = Rect::from_min_size(Pos2::new(x0, rect.top()), Vec2::new(w, rect.height()));
    painter.rect_filled(fill, 0.0, color);
}

fn paint_hatch(painter: &egui::Painter, rect: Rect) {
    let stroke = Stroke::new(1.0, BAR_HATCH_COLOR);
    let step = 6.0;
    let h = rect.height();
    let mut x = rect.left() - h;
    while x < rect.right() {
        painter.line_segment(
            [Pos2::new(x, rect.bottom()), Pos2::new(x + h, rect.top())],
            stroke,
        );
        x += step;
    }
}
