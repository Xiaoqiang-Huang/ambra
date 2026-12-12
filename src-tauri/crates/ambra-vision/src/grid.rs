use ambra_core::AmbraError;
use chrono::{DateTime, Local};
use image::imageops::{overlay, FilterType};
use image::{DynamicImage, Rgba, RgbaImage};

use crate::diff::ImagePerceptionUtils;

pub const GRID_WIDTH: u32 = 1280;
pub const GRID_HEIGHT: u32 = 720;
pub const CELL_WIDTH: u32 = 640;
pub const CELL_HEIGHT: u32 = 360;
pub const GRID_JPEG_QUALITY: u8 = 68;
pub const MAX_GRID_BYTES: usize = 200 * 1024;

#[derive(Debug, Clone)]
pub struct CapturedFrame {
    pub timestamp: DateTime<Local>,
    pub image: DynamicImage,
    pub change_score: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposedGrid {
    pub jpeg_bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub frame_count: usize,
}

pub struct GridComposer;

impl GridComposer {
    /// Selects up to 4 frames chronologically:
    /// - `1..=4`: all frames in chronological order
    /// - `> 4`: first + last + top 2 middle frames with largest visual change, sorted chronologically
    pub fn select_frames(frames: &[CapturedFrame]) -> Vec<&CapturedFrame> {
        if frames.len() <= 4 {
            return frames.iter().collect();
        }

        let last_idx = frames.len() - 1;
        let mut middle_indices: Vec<usize> = (1..last_idx).collect();
        middle_indices.sort_by(|&a, &b| {
            frames[b]
                .change_score
                .total_cmp(&frames[a].change_score)
                .then_with(|| a.cmp(&b))
        });

        let mut picked = vec![0, last_idx];
        picked.extend(middle_indices.into_iter().take(2));
        picked.sort_unstable();
        picked.dedup();

        picked.into_iter().map(|idx| &frames[idx]).collect()
    }

    pub fn compose_grid(frames: &[CapturedFrame]) -> Result<ComposedGrid, AmbraError> {
        if frames.is_empty() {
            return Err(AmbraError::Validation(
                "Cannot compose grid from 0 frames".to_string(),
            ));
        }

        let selected = Self::select_frames(frames);
        let count = selected.len();

        let (canvas, width, height) = if count == 1 {
            let resized = selected[0]
                .image
                .resize(GRID_WIDTH, GRID_HEIGHT, FilterType::Triangle);
            let w = resized.width();
            let h = resized.height();
            let mut rgba = resized.to_rgba8();
            let label = selected[0].timestamp.format("%H:%M").to_string();
            draw_timestamp_badge(&mut rgba, 10, 10, &label);
            (DynamicImage::ImageRgba8(rgba), w, h)
        } else {
            let mut canvas =
                RgbaImage::from_pixel(GRID_WIDTH, GRID_HEIGHT, Rgba([16, 18, 24, 255]));
            for (idx, frame) in selected.iter().enumerate().take(4) {
                let col = (idx % 2) as u32;
                let row = (idx / 2) as u32;
                let cell_x = col * CELL_WIDTH;
                let cell_y = row * CELL_HEIGHT;

                let cell_img = frame
                    .image
                    .resize(CELL_WIDTH, CELL_HEIGHT, FilterType::Triangle)
                    .to_rgba8();
                let x_off = cell_x + (CELL_WIDTH.saturating_sub(cell_img.width())) / 2;
                let y_off = cell_y + (CELL_HEIGHT.saturating_sub(cell_img.height())) / 2;
                overlay(&mut canvas, &cell_img, i64::from(x_off), i64::from(y_off));

                let label = frame.timestamp.format("%H:%M").to_string();
                draw_timestamp_badge(&mut canvas, cell_x + 10, cell_y + 10, &label);
            }
            (DynamicImage::ImageRgba8(canvas), GRID_WIDTH, GRID_HEIGHT)
        };

        let mut jpeg_bytes = ImagePerceptionUtils::encode_jpeg(&canvas, GRID_JPEG_QUALITY)?;
        if jpeg_bytes.len() >= MAX_GRID_BYTES {
            for fallback_q in [55u8, 45u8, 35u8] {
                let candidate = ImagePerceptionUtils::encode_jpeg(&canvas, fallback_q)?;
                jpeg_bytes = candidate;
                if jpeg_bytes.len() < MAX_GRID_BYTES {
                    break;
                }
            }
        }

        Ok(ComposedGrid {
            jpeg_bytes,
            width,
            height,
            frame_count: count,
        })
    }
}

/// Draws a crisp semi-transparent `HH:MM` badge using a built-in 5x7 pixel bitmap font.
fn draw_timestamp_badge(canvas: &mut RgbaImage, x: u32, y: u32, text: &str) {
    let scale = 2u32;
    let glyph_w = 5 * scale;
    let glyph_h = 7 * scale;
    let glyph_gap = 2 * scale;
    let pad_x = 6u32;
    let pad_y = 4u32;

    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return;
    }

    let text_w =
        (chars.len() as u32) * glyph_w + (chars.len().saturating_sub(1) as u32) * glyph_gap;
    let box_w = text_w + pad_x * 2;
    let box_h = glyph_h + pad_y * 2;

    for dy in 0..box_h {
        let py = y + dy;
        if py >= canvas.height() {
            break;
        }
        for dx in 0..box_w {
            let px = x + dx;
            if px >= canvas.width() {
                break;
            }
            let bg = canvas.get_pixel_mut(px, py);
            blend_pixel(bg, Rgba([12, 14, 18, 196]));
        }
    }

    let mut cursor_x = x + pad_x;
    let text_y = y + pad_y;
    for ch in chars {
        let rows = glyph_5x7(ch);
        for (row_idx, row_bits) in rows.iter().enumerate() {
            for col_idx in 0..5u32 {
                if (row_bits >> (4 - col_idx)) & 1 == 1 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let px = cursor_x + col_idx * scale + sx;
                            let py = text_y + (row_idx as u32) * scale + sy;
                            if px < canvas.width() && py < canvas.height() {
                                canvas.put_pixel(px, py, Rgba([248, 250, 252, 255]));
                            }
                        }
                    }
                }
            }
        }
        cursor_x += glyph_w + glyph_gap;
    }
}

fn blend_pixel(dst: &mut Rgba<u8>, src: Rgba<u8>) {
    let alpha = u16::from(src.0[3]);
    let inv = 255 - alpha;
    dst.0[0] = ((u16::from(src.0[0]) * alpha + u16::from(dst.0[0]) * inv) / 255) as u8;
    dst.0[1] = ((u16::from(src.0[1]) * alpha + u16::from(dst.0[1]) * inv) / 255) as u8;
    dst.0[2] = ((u16::from(src.0[2]) * alpha + u16::from(dst.0[2]) * inv) / 255) as u8;
    dst.0[3] = 255;
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        '0' => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        '6' => [
            0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b11100,
        ],
        ':' => [
            0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b00000,
        ],
        _ => [0b00000; 7],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use image::{Rgb, RgbImage};

    fn synthetic_frame(minute: u32, r: u8, g: u8, b: u8, score: f32) -> CapturedFrame {
        let mut img = RgbImage::from_pixel(1280, 720, Rgb([r, g, b]));
        for y in 100..600 {
            for x in 100..1100 {
                if (x + y) % 24 == 0 {
                    img.put_pixel(x, y, Rgb([240, 240, 240]));
                }
            }
        }
        CapturedFrame {
            timestamp: Local.with_ymd_and_hms(2026, 12, 12, 14, minute, 0).unwrap(),
            image: DynamicImage::ImageRgb8(img),
            change_score: score,
        }
    }

    #[test]
    fn single_frame_and_two_by_two_grid_produce_under_200kb_jpeg() {
        let single = vec![synthetic_frame(5, 30, 40, 60, 10.0)];
        let g1 = GridComposer::compose_grid(&single).unwrap();
        assert!(g1.width <= GRID_WIDTH && g1.height <= GRID_HEIGHT);
        assert_eq!(g1.frame_count, 1);
        assert!(g1.jpeg_bytes.len() < MAX_GRID_BYTES);

        let batch = vec![
            synthetic_frame(0, 30, 40, 60, 5.0),
            synthetic_frame(4, 210, 220, 235, 30.0),
            synthetic_frame(8, 45, 70, 50, 22.0),
            synthetic_frame(12, 90, 55, 110, 40.0),
        ];
        let g4 = GridComposer::compose_grid(&batch).unwrap();
        assert_eq!(g4.width, GRID_WIDTH);
        assert_eq!(g4.height, GRID_HEIGHT);
        assert_eq!(g4.frame_count, 4);
        assert!(
            g4.jpeg_bytes.len() < MAX_GRID_BYTES,
            "grid bytes = {}",
            g4.jpeg_bytes.len()
        );

        let decoded = image::load_from_memory(&g4.jpeg_bytes).unwrap();
        assert_eq!(decoded.width(), 1280);
        assert_eq!(decoded.height(), 720);
    }

    #[test]
    fn selects_first_last_and_top_two_middle_frames_chronologically() {
        let frames = vec![
            synthetic_frame(0, 10, 10, 10, 0.0),
            synthetic_frame(2, 20, 20, 20, 4.0),
            synthetic_frame(4, 30, 30, 30, 38.0),
            synthetic_frame(6, 40, 40, 40, 9.0),
            synthetic_frame(8, 50, 50, 50, 44.0),
            synthetic_frame(10, 60, 60, 60, 12.0),
        ];

        let picked = GridComposer::select_frames(&frames);
        let mins: Vec<String> = picked
            .iter()
            .map(|f| f.timestamp.format("%M").to_string())
            .collect();
        assert_eq!(mins, vec!["00", "04", "08", "10"]);
    }
}
