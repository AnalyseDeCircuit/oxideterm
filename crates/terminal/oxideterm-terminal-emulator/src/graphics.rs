use crate::{TerminalImageSnapshot, TerminalPalette};
pub use oxideterm_terminal_engine::graphics::{
    TerminalGraphicsState, apply_graphics_terminal_event, graphics_cursor_from_term,
    terminal_image_data_bytes,
};

pub(crate) fn resolve_sixel_backgrounds(
    images: &mut [TerminalImageSnapshot],
    palette: &TerminalPalette,
    colors: &oxideterm_terminal_engine::screen::color::Colors,
) {
    use oxideterm_terminal_engine::attributes::{Color, Rgb};
    for image in images {
        if let Some(sixel) = &mut image.sixel
            && let Some(background) = sixel.background
        {
            let rgb = crate::palette::color_to_rgb(background, palette, colors);
            sixel.background = Some(Color::Spec(Rgb {
                r: rgb.r,
                g: rgb.g,
                b: rgb.b,
            }));
        }
    }
}

#[cfg(test)]
mod tests;
