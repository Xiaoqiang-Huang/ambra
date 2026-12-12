use std::io::Cursor;

use ambra_core::AmbraError;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, RgbaImage};

pub const MAX_CAPTURE_LONG_EDGE: u32 = 1280;
pub const DHASH_HAMMING_THRESHOLD: u32 = 5;
pub const HISTOGRAM_L1_THRESHOLD: f32 = 0.035;
pub const STAGING_JPEG_QUALITY: u8 = 65;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameFingerprint {
    pub dhash: u64,
    pub histogram: [f32; 16],
}

pub struct ImagePerceptionUtils;

impl ImagePerceptionUtils {
    /// Downscales an image in memory so its longest edge is `<= max_long_edge`.
    pub fn downscale_long_edge(img: &DynamicImage, max_long_edge: u32) -> DynamicImage {
        if max_long_edge == 0 {
            return img.clone();
        }
        let w = img.width();
        let h = img.height();
        if w <= max_long_edge && h <= max_long_edge {
            return img.clone();
        }
        img.resize(max_long_edge, max_long_edge, FilterType::Triangle)
    }

    pub fn downscale_rgba(rgba: RgbaImage, max_long_edge: u32) -> DynamicImage {
        let dyn_img = DynamicImage::ImageRgba8(rgba);
        Self::downscale_long_edge(&dyn_img, max_long_edge)
    }

    /// Computes a 64-bit horizontal gradient dHash from a 9x8 grayscale thumbnail.
    pub fn compute_dhash_64(img: &DynamicImage) -> u64 {
        let gray = img.resize_exact(9, 8, FilterType::Triangle).to_luma8();
        let mut hash: u64 = 0;
        for y in 0..8u32 {
            for x in 0..8u32 {
                let left = gray.get_pixel(x, y).0[0];
                let right = gray.get_pixel(x + 1, y).0[0];
                if left > right {
                    let bit = y * 8 + x;
                    hash |= 1u64 << bit;
                }
            }
        }
        hash
    }

    pub fn hamming_distance(a: u64, b: u64) -> u32 {
        (a ^ b).count_ones()
    }

    /// Computes an L1-normalized 16-bin grayscale histogram on a 160x90 thumbnail.
    pub fn compute_gray_histogram_16(img: &DynamicImage) -> [f32; 16] {
        let gray = img.resize_exact(160, 90, FilterType::Triangle).to_luma8();
        let mut counts = [0u32; 16];
        for px in gray.pixels() {
            let bin = ((px.0[0] as usize) >> 4).min(15);
            counts[bin] += 1;
        }
        let total = (gray.width() * gray.height()).max(1) as f32;
        let mut hist = [0.0f32; 16];
        for (i, &c) in counts.iter().enumerate() {
            hist[i] = (c as f32) / total;
        }
        hist
    }

    /// Computes `0.5 * sum(|a[i] - b[i]|)` in `[0.0, 1.0]`.
    pub fn histogram_l1_distance(a: &[f32; 16], b: &[f32; 16]) -> f32 {
        let sum: f32 = a.iter().zip(b.iter()).map(|(x, y)| (x - y).abs()).sum();
        0.5 * sum
    }

    pub fn fingerprint(img: &DynamicImage) -> FrameFingerprint {
        FrameFingerprint {
            dhash: Self::compute_dhash_64(img),
            histogram: Self::compute_gray_histogram_16(img),
        }
    }

    /// Keeps the frame only if it is the first frame in the batch or exceeds either visual threshold.
    pub fn should_keep_frame(prev: Option<&FrameFingerprint>, cur: &FrameFingerprint) -> bool {
        let Some(prev_fp) = prev else {
            return true;
        };
        let hamming = Self::hamming_distance(prev_fp.dhash, cur.dhash);
        let hist_diff = Self::histogram_l1_distance(&prev_fp.histogram, &cur.histogram);
        hamming > DHASH_HAMMING_THRESHOLD || hist_diff > HISTOGRAM_L1_THRESHOLD
    }

    pub fn change_score(prev: Option<&FrameFingerprint>, cur: &FrameFingerprint) -> f32 {
        let Some(prev_fp) = prev else {
            return 0.0;
        };
        let hamming = Self::hamming_distance(prev_fp.dhash, cur.dhash) as f32;
        let hist_diff = Self::histogram_l1_distance(&prev_fp.histogram, &cur.histogram);
        hamming + hist_diff * 100.0
    }

    pub fn encode_jpeg(img: &DynamicImage, quality: u8) -> Result<Vec<u8>, AmbraError> {
        let rgb = img.to_rgb8();
        let mut buf = Cursor::new(Vec::new());
        let encoder = JpegEncoder::new_with_quality(&mut buf, quality.clamp(1, 100));
        rgb.write_with_encoder(encoder).map_err(|e| {
            AmbraError::VaultIo(format!("Failed to encode JPEG (q={quality}): {e}"))
        })?;
        Ok(buf.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    fn make_editor_frame(cursor_on: bool) -> DynamicImage {
        let mut img = RgbImage::from_pixel(1920, 1080, Rgb([26, 28, 36]));
        // Draw simulated code lines
        for row in 0..20 {
            let y_base = 120 + row * 36;
            for x in 100..900 {
                if (x + row * 17) % 11 != 0 {
                    for dy in 0..8 {
                        img.put_pixel(x, y_base + dy, Rgb([195, 205, 220]));
                    }
                }
            }
        }
        // Subtle 2x16 cursor blink
        if cursor_on {
            for y in 200..216 {
                for x in 420..422 {
                    img.put_pixel(x, y, Rgb([255, 255, 255]));
                }
            }
        }
        DynamicImage::ImageRgb8(img)
    }

    fn make_browser_frame() -> DynamicImage {
        let mut img = RgbImage::from_pixel(1920, 1080, Rgb([245, 247, 252]));
        for y in 0..140 {
            for x in 0..1920 {
                img.put_pixel(x, y, Rgb([40, 88, 180]));
            }
        }
        for y in 240..880 {
            for x in 200..1600 {
                img.put_pixel(x, y, Rgb([215, 224, 238]));
            }
        }
        DynamicImage::ImageRgb8(img)
    }

    #[test]
    fn downscales_to_max_long_edge_1280() {
        let frame = make_editor_frame(false);
        let scaled = ImagePerceptionUtils::downscale_long_edge(&frame, MAX_CAPTURE_LONG_EDGE);
        assert_eq!(scaled.width(), 1280);
        assert_eq!(scaled.height(), 720);
    }

    #[test]
    fn identical_and_cursor_blink_frames_are_dropped_while_changed_frames_are_kept() {
        let frame_a = ImagePerceptionUtils::downscale_long_edge(
            &make_editor_frame(false),
            MAX_CAPTURE_LONG_EDGE,
        );
        let frame_b = ImagePerceptionUtils::downscale_long_edge(
            &make_editor_frame(true),
            MAX_CAPTURE_LONG_EDGE,
        );
        let frame_c =
            ImagePerceptionUtils::downscale_long_edge(&make_browser_frame(), MAX_CAPTURE_LONG_EDGE);

        let fp_a = ImagePerceptionUtils::fingerprint(&frame_a);
        let fp_b = ImagePerceptionUtils::fingerprint(&frame_b);
        let fp_c = ImagePerceptionUtils::fingerprint(&frame_c);

        let hist_sum: f32 = fp_a.histogram.iter().sum();
        assert!((hist_sum - 1.0).abs() < 1e-4);

        // First frame always kept
        assert!(ImagePerceptionUtils::should_keep_frame(None, &fp_a));
        // Identical dropped
        assert!(!ImagePerceptionUtils::should_keep_frame(Some(&fp_a), &fp_a));
        // Subtle cursor blink dropped
        assert!(
            ImagePerceptionUtils::hamming_distance(fp_a.dhash, fp_b.dhash)
                <= DHASH_HAMMING_THRESHOLD
        );
        assert!(
            ImagePerceptionUtils::histogram_l1_distance(&fp_a.histogram, &fp_b.histogram)
                <= HISTOGRAM_L1_THRESHOLD
        );
        assert!(!ImagePerceptionUtils::should_keep_frame(Some(&fp_a), &fp_b));
        // Major screen switch kept
        assert!(ImagePerceptionUtils::should_keep_frame(Some(&fp_a), &fp_c));
    }
}
