//! Previews of images and vector drawables.

use super::*;

pub(super) fn texture_of(ctx: &egui::Context, name: &str, picture: &preview::Picture) -> egui::TextureHandle {
    let image = egui::ColorImage::from_rgba_unmultiplied([picture.width, picture.height], &picture.rgba);
    ctx.load_texture(name, image, egui::TextureOptions::LINEAR)
}

/// Shows an image with its longer side `longest` points, on a checkerboard that shows transparency.
pub(super) fn show_picture(ui: &mut egui::Ui, texture: &egui::TextureHandle, longest: f32) {
    let own = texture.resolution_vec2();
    let size = own * (longest / own.max_elem().max(1.0));
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let (dark, light) = if theme().dark { (0x3a, 0x48) } else { (0xd8, 0xee) };
    painter.rect_filled(rect, 0.0, Color32::from_gray(dark));
    const CELL: f32 = 8.0;
    let (cols, rows) = ((size.x / CELL).ceil() as usize, (size.y / CELL).ceil() as usize);
    for row in 0..rows.min(400) {
        for col in (row % 2..cols.min(400)).step_by(2) {
            let corner = rect.min + egui::vec2(col as f32 * CELL, row as f32 * CELL);
            painter.rect_filled(
                egui::Rect::from_min_size(corner, egui::Vec2::splat(CELL)),
                0.0,
                Color32::from_gray(light),
            );
        }
    }
    let whole = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    painter.image(texture.id(), rect, whole, Color32::WHITE);
}

pub(super) fn stand_in() -> [u8; 4] {
    let c = theme().text;
    [c.r(), c.g(), c.b(), 255]
}

/// Draws a vector drawable or SVG file, and redraws it when its text changes. Returns whether
/// there's an image.
pub(super) fn draw_file(ctx: &egui::Context, buf: &mut Buffer) -> bool {
    let (vector, svg) = (preview::is_vector(&buf.text), preview::is_svg(&buf.text));
    if buf.syntax != Syntax::Xml || !(vector || svg) {
        buf.drawable = None;
        return false;
    }
    let hash = hash_of(&buf.text);
    if buf.drawable.as_ref().is_none_or(|d| d.0 != hash) {
        let (read, unit) = if vector {
            (preview::vector(&buf.text, &preview::colors_beside(&buf.path), stand_in()), " dp")
        } else {
            (preview::svg(&buf.text, stand_in()), "")
        };
        let drawn = read.map(|vector| {
            let picture = preview::render(&vector, 1024);
            (texture_of(ctx, "drawable", &picture), format!("{} × {}{unit}", vector.width, vector.height))
        });
        // Keep the last image while the text doesn't parse, such as mid-edit.
        let kept = buf.drawable.take().and_then(|d| d.1);
        buf.drawable = Some((hash, drawn.or(kept)));
    }
    matches!(buf.drawable, Some((_, Some(_))))
}

/// The tab's image in `area` with its size above it. A vector fills the room; a bitmap is never
/// scaled up.
pub(super) fn picture_side(ui: &mut egui::Ui, buf: &Buffer, area: egui::Rect, drawing: bool) {
    let Some((_, Some((texture, size)))) = &buf.drawable else { return };
    let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    painter.text(
        area.left_top() + egui::vec2(14.0, 10.0),
        Align2::LEFT_TOP,
        size,
        FontId::proportional(12.0),
        theme().dim,
    );
    let room = egui::Rect::from_min_max(area.min + egui::vec2(20.0, 38.0), area.max - egui::vec2(20.0, 20.0));
    if room.width() < 16.0 || room.height() < 16.0 {
        return;
    }
    let own = texture.resolution_vec2();
    let fits = (room.width() / own.x).min(room.height() / own.y) * own.max_elem();
    let most = if drawing { 720.0 } else { (own.max_elem() / ui.ctx().pixels_per_point()).max(64.0) };
    let longest = fits.min(most);
    let at = egui::Rect::from_center_size(room.center(), own * (longest / own.max_elem().max(1.0)));
    ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
        ui.set_clip_rect(area.intersect(ui.clip_rect()));
        show_picture(ui, texture, longest);
    });
}
