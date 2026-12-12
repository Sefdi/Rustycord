use windows::Win32::Graphics::Dxgi::{
    DXGI_OUTDUPL_POINTER_SHAPE_INFO, DXGI_OUTDUPL_POINTER_SHAPE_TYPE,
    DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR, DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR,
    DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME,
};

const PIXEL_BYTES: usize = 4;

enum Format {
    Color,
    Monochrome,
    MaskedColor,
}

pub(super) struct CursorShape {
    format: Format,
    width: u32,
    height: u32,
    pitch: usize,
    bytes: Vec<u8>,
}

impl CursorShape {
    pub(super) fn new(info: DXGI_OUTDUPL_POINTER_SHAPE_INFO, bytes: Vec<u8>) -> Option<Self> {
        if info.Width == 0 || info.Height == 0 {
            return None;
        }
        let width = info.Width as usize;
        let (format, height, row_bytes) = match DXGI_OUTDUPL_POINTER_SHAPE_TYPE(info.Type as i32) {
            DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR => {
                (Format::Color, info.Height, width.checked_mul(PIXEL_BYTES)?)
            }
            DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME if info.Height.is_multiple_of(2) => {
                (Format::Monochrome, info.Height / 2, width.div_ceil(8))
            }
            DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR => (
                Format::MaskedColor,
                info.Height,
                width.checked_mul(PIXEL_BYTES)?,
            ),
            _ => return None,
        };
        let pitch = info.Pitch as usize;
        if pitch < row_bytes || bytes.len() < pitch.checked_mul(info.Height as usize)? {
            return None;
        }
        Some(Self {
            format,
            width: info.Width,
            height,
            pitch,
            bytes,
        })
    }

    pub(super) fn draw(&self, pixels: &mut [u8], width: u32, height: u32, x: i32, y: i32) {
        let x = i64::from(x);
        let y = i64::from(y);
        let left = x.max(0);
        let top = y.max(0);
        let right = (x + i64::from(self.width)).min(i64::from(width));
        let bottom = (y + i64::from(self.height)).min(i64::from(height));
        if left >= right || top >= bottom {
            return;
        }
        let Some(stride) = (width as usize).checked_mul(PIXEL_BYTES) else {
            return;
        };
        let Some(frame_bytes) = stride.checked_mul(height as usize) else {
            return;
        };
        if pixels.len() < frame_bytes {
            return;
        }

        let cursor_left = (left - x) as usize;
        let visible_bytes = (right - left) as usize * PIXEL_BYTES;
        for row in top..bottom {
            let start = row as usize * stride + left as usize * PIXEL_BYTES;
            let pixels = &mut pixels[start..start + visible_bytes];
            let cursor_row = (row - y) as usize * self.pitch;
            match self.format {
                Format::Color => self.draw_color_row(pixels, cursor_row, cursor_left, blend_color),
                Format::MaskedColor => {
                    self.draw_color_row(pixels, cursor_row, cursor_left, blend_masked_color)
                }
                Format::Monochrome => self.draw_monochrome_row(pixels, cursor_row, cursor_left),
            }
        }
    }

    fn draw_color_row(
        &self,
        pixels: &mut [u8],
        cursor_row: usize,
        cursor_left: usize,
        blend: impl Fn(&mut [u8], &[u8]),
    ) {
        let start = cursor_row + cursor_left * PIXEL_BYTES;
        let source = &self.bytes[start..start + pixels.len()];
        for (pixel, cursor) in pixels
            .chunks_exact_mut(PIXEL_BYTES)
            .zip(source.chunks_exact(PIXEL_BYTES))
        {
            blend(pixel, cursor);
        }
    }

    fn draw_monochrome_row(&self, pixels: &mut [u8], cursor_row: usize, cursor_left: usize) {
        let xor_row = cursor_row + self.height as usize * self.pitch;
        for (column, pixel) in pixels.chunks_exact_mut(PIXEL_BYTES).enumerate() {
            let cursor_column = cursor_left + column;
            let byte = cursor_column / 8;
            let bit = 0x80 >> (cursor_column % 8);
            let and = if self.bytes[cursor_row + byte] & bit != 0 {
                255
            } else {
                0
            };
            let xor = if self.bytes[xor_row + byte] & bit != 0 {
                255
            } else {
                0
            };
            for channel in &mut pixel[..3] {
                *channel = (*channel & and) ^ xor;
            }
        }
    }
}

fn blend_color(pixel: &mut [u8], cursor: &[u8]) {
    let alpha = u16::from(cursor[3]);
    let background = 255 - alpha;
    for (channel, &color) in pixel[..3].iter_mut().zip(&cursor[..3]) {
        *channel =
            ((u16::from(color) * alpha + u16::from(*channel) * background + 127) / 255) as u8;
    }
}

fn blend_masked_color(pixel: &mut [u8], cursor: &[u8]) {
    match cursor[3] {
        0 => pixel[..3].copy_from_slice(&cursor[..3]),
        255 => {
            for (channel, &color) in pixel[..3].iter_mut().zip(&cursor[..3]) {
                *channel ^= color;
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(
        format: DXGI_OUTDUPL_POINTER_SHAPE_TYPE,
        width: u32,
        height: u32,
        pitch: u32,
    ) -> DXGI_OUTDUPL_POINTER_SHAPE_INFO {
        DXGI_OUTDUPL_POINTER_SHAPE_INFO {
            Type: format.0 as u32,
            Width: width,
            Height: height,
            Pitch: pitch,
            ..Default::default()
        }
    }

    #[test]
    fn color_blends_straight_alpha_and_respects_row_padding() {
        let shape = CursorShape::new(
            info(DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR, 2, 2, 12),
            vec![
                255, 0, 0, 0, 240, 80, 0, 128, 255, 0, 0, 255, 11, 22, 33, 255, 0, 0, 0, 0, 255, 0,
                0, 255,
            ],
        )
        .unwrap();
        let mut frame = [40, 80, 120, 77].repeat(4);
        shape.draw(&mut frame, 2, 2, 0, 0);
        assert_eq!(
            frame,
            [
                40, 80, 120, 77, 140, 80, 60, 77, 11, 22, 33, 77, 40, 80, 120, 77
            ]
        );
    }

    #[test]
    fn clipping_uses_the_visible_part_of_the_shape_and_ignores_the_hotspot() {
        let mut shape_info = info(DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR, 2, 2, 8);
        shape_info.HotSpot.x = 1;
        shape_info.HotSpot.y = 1;
        let shape = CursorShape::new(
            shape_info,
            vec![11, 0, 0, 255, 22, 0, 0, 255, 33, 0, 0, 255, 44, 0, 0, 255],
        )
        .unwrap();
        let mut frame = [0; 20];
        shape.draw(&mut frame, 2, 2, -1, -1);
        shape.draw(&mut frame, 2, 2, 1, 1);
        shape.draw(&mut frame, 2, 2, i32::MIN, i32::MAX);
        assert_eq!(
            frame,
            [44, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 11, 0, 0, 0, 0, 0, 0, 0]
        );
    }

    #[test]
    fn monochrome_uses_both_masks_after_horizontal_clipping() {
        let shape = CursorShape::new(
            info(DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME, 5, 2, 2),
            vec![0b0100_1000, 0xff, 0b0001_1000, 0xff],
        )
        .unwrap();
        let mut frame = [1, 2, 3, 77].repeat(4);
        shape.draw(&mut frame, 4, 1, -1, 0);
        assert_eq!(
            frame,
            [
                1, 2, 3, 77, 0, 0, 0, 77, 255, 255, 255, 77, 254, 253, 252, 77
            ]
        );
    }

    #[test]
    fn masked_color_replaces_or_xors_rgb() {
        let shape = CursorShape::new(
            info(DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR, 2, 1, 8),
            vec![5, 6, 7, 0, 1, 2, 4, 255],
        )
        .unwrap();
        let mut frame = [100, 200, 250, 33, 3, 5, 8, 77];
        shape.draw(&mut frame, 2, 1, 0, 0);
        assert_eq!(frame, [5, 6, 7, 33, 2, 7, 12, 77]);
    }

    #[test]
    fn invalid_shape_layouts_and_short_frames_are_ignored() {
        for shape_info in [
            info(DXGI_OUTDUPL_POINTER_SHAPE_TYPE(0), 1, 1, 4),
            info(DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR, 0, 1, 4),
            info(DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR, 1, 1, 3),
            info(DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR, 1, 2, 4),
            info(DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME, 3, 3, 1),
        ] {
            assert!(CursorShape::new(shape_info, vec![0; 4]).is_none());
        }
        let shape = CursorShape::new(
            info(DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR, 1, 1, 4),
            vec![1, 2, 3, 255],
        )
        .unwrap();
        let mut frame = [0; 3];
        shape.draw(&mut frame, 1, 1, 0, 0);
        assert_eq!(frame, [0; 3]);
    }
}
