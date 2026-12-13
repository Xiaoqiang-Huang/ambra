//! Local OCR + pixel blackout redaction for images sent to non-local Cloud VLMs.
//!
//! Inspired by Magpie's `internal/imgmask`:
//! - Runs 100% locally using Windows native WinRT OCR (`Windows.Media.Ocr.OcrEngine`),
//!   requiring zero external executables and zero model downloads.
//! - Matches extracted OCR text lines against the exact same `PrivacyShield` rules,
//!   checksums, custom words, and allowlist used for text redaction.
//! - Paints opaque dark charcoal blackout boxes (`#121214`) over every word bounding box
//!   overlapping a detected sensitive span before re-encoding and sending to the cloud VLM.
//! - Fail-closed when a hard-blocked secret (e.g. private key) appears in an image.

use std::io::Cursor;

use ambra_core::{
    AmbraError, PrivacyRedactionConfig, PrivacyShield, RedactAction, RedactionHitDto,
};
use base64::Engine;
use image::codecs::jpeg::JpegEncoder;
use image::{ImageFormat, Rgba, RgbaImage};

const BLACKOUT_COLOR: Rgba<u8> = Rgba([18, 18, 20, 255]);
const BOX_PADDING_PX: i32 = 3;
const MAX_OCR_PIXELS: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrWordBox {
    pub text: String,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrLineBox {
    pub words: Vec<OcrWordBox>,
}

/// Pluggable local OCR engine (Windows native WinRT OCR in production, mockable in unit tests).
pub trait OcrEngineTrait: Send + Sync {
    fn name(&self) -> &'static str;
    fn recognize(&self, img: &RgbaImage) -> Result<Vec<OcrLineBox>, String>;
}

/// Returns the default platform OCR engine (Windows native WinRT OCR on Windows).
pub fn default_ocr_engine() -> std::sync::Arc<dyn OcrEngineTrait> {
    #[cfg(target_os = "windows")]
    {
        std::sync::Arc::new(WinRtOcrEngine)
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::sync::Arc::new(UnavailableOcrEngine)
    }
}

#[cfg(not(target_os = "windows"))]
pub struct UnavailableOcrEngine;

#[cfg(not(target_os = "windows"))]
impl OcrEngineTrait for UnavailableOcrEngine {
    fn name(&self) -> &'static str {
        "none"
    }

    fn recognize(&self, _img: &RgbaImage) -> Result<Vec<OcrLineBox>, String> {
        Err("Local OS OCR is only built in on Windows".to_string())
    }
}

#[cfg(target_os = "windows")]
pub struct WinRtOcrEngine;

#[cfg(target_os = "windows")]
impl OcrEngineTrait for WinRtOcrEngine {
    fn name(&self) -> &'static str {
        "windows-winrt-ocr"
    }

    fn recognize(&self, img: &RgbaImage) -> Result<Vec<OcrLineBox>, String> {
        winrt_recognize_rgba(img)
    }
}

#[cfg(target_os = "windows")]
fn winrt_recognize_rgba(img: &RgbaImage) -> Result<Vec<OcrLineBox>, String> {
    use windows::core::HSTRING;
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Security::Cryptography::CryptographicBuffer;

    let (width, height) = img.dimensions();
    if width == 0 || height == 0 {
        return Ok(Vec::new());
    }
    let max_dim = OcrEngine::MaxImageDimension().unwrap_or(4096);
    if width > max_dim || height > max_dim {
        return Err(format!(
            "Image dimensions {width}x{height} exceed Windows OCR limit {max_dim}"
        ));
    }

    // Convert RGBA8 -> BGRA8 for Windows SoftwareBitmap
    let mut bgra = Vec::with_capacity(img.as_raw().len());
    for px in img.pixels() {
        bgra.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }

    let buffer = CryptographicBuffer::CreateFromByteArray(&bgra)
        .map_err(|e| format!("WinRT CryptographicBuffer failed: {e}"))?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        width as i32,
        height as i32,
    )
    .map_err(|e| format!("WinRT SoftwareBitmap creation failed: {e}"))?;

    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .or_else(|_| {
            let zh = Language::CreateLanguage(&HSTRING::from("zh-Hans-CN"))?;
            OcrEngine::TryCreateFromLanguage(&zh)
        })
        .or_else(|_| {
            let en = Language::CreateLanguage(&HSTRING::from("en-US"))?;
            OcrEngine::TryCreateFromLanguage(&en)
        })
        .map_err(|e| format!("Windows OCR language pack unavailable: {e}"))?;

    let ocr_result = engine
        .RecognizeAsync(&bitmap)
        .map_err(|e| format!("WinRT RecognizeAsync failed: {e}"))?
        .get()
        .map_err(|e| format!("WinRT OCR await failed: {e}"))?;

    let lines = ocr_result
        .Lines()
        .map_err(|e| format!("WinRT OCR Lines() failed: {e}"))?;
    let mut out = Vec::with_capacity(lines.Size().unwrap_or(0) as usize);
    for i in 0..lines.Size().unwrap_or(0) {
        let Ok(line) = lines.GetAt(i) else {
            continue;
        };
        let Ok(words) = line.Words() else {
            continue;
        };
        let mut word_boxes = Vec::with_capacity(words.Size().unwrap_or(0) as usize);
        for j in 0..words.Size().unwrap_or(0) {
            let Ok(word) = words.GetAt(j) else {
                continue;
            };
            let text = word.Text().map(|s| s.to_string_lossy()).unwrap_or_default();
            if text.is_empty() {
                continue;
            }
            let Ok(rect) = word.BoundingRect() else {
                continue;
            };
            word_boxes.push(OcrWordBox {
                text,
                x: rect.X.max(0.0).floor() as u32,
                y: rect.Y.max(0.0).floor() as u32,
                width: rect.Width.max(1.0).ceil() as u32,
                height: rect.Height.max(1.0).ceil() as u32,
            });
        }
        if !word_boxes.is_empty() {
            out.push(OcrLineBox { words: word_boxes });
        }
    }
    Ok(out)
}

#[derive(Debug, Clone)]
pub struct ImageBlackoutOutcome {
    pub image_base64: String,
    pub blackout_boxes: usize,
    pub hits: Vec<RedactionHitDto>,
    pub ocr_engine: String,
    pub unread_reason: Option<String>,
}

/// Scans an image (raw base64 or `data:image/...;base64,...`) with local OCR, blacks out
/// pixel regions overlapping any sensitive span detected by `PrivacyShield`, and re-encodes.
pub fn blackout_sensitive_image_base64(
    image_b64: &str,
    shield: &PrivacyShield,
    cfg: &PrivacyRedactionConfig,
    ocr_engine: &dyn OcrEngineTrait,
) -> Result<ImageBlackoutOutcome, AmbraError> {
    if !cfg.enabled || !cfg.image_ocr_blackout || image_b64.trim().is_empty() {
        return Ok(ImageBlackoutOutcome {
            image_base64: image_b64.to_string(),
            blackout_boxes: 0,
            hits: Vec::new(),
            ocr_engine: ocr_engine.name().to_string(),
            unread_reason: None,
        });
    }

    let (data_url_prefix, raw_b64) = match image_b64.split_once(";base64,") {
        Some((head, body)) if head.starts_with("data:image/") => {
            (Some(format!("{head};base64,")), body)
        }
        _ => (None, image_b64),
    };

    let bytes = match base64::engine::general_purpose::STANDARD.decode(raw_b64.trim()) {
        Ok(b) => b,
        Err(err) => {
            return Ok(ImageBlackoutOutcome {
                image_base64: image_b64.to_string(),
                blackout_boxes: 0,
                hits: Vec::new(),
                ocr_engine: ocr_engine.name().to_string(),
                unread_reason: Some(format!("Invalid base64 image: {err}")),
            });
        }
    };

    let detected_format = image::guess_format(&bytes).unwrap_or(ImageFormat::Jpeg);
    let dyn_img = match image::load_from_memory(&bytes) {
        Ok(im) => im,
        Err(err) => {
            return Ok(ImageBlackoutOutcome {
                image_base64: image_b64.to_string(),
                blackout_boxes: 0,
                hits: Vec::new(),
                ocr_engine: ocr_engine.name().to_string(),
                unread_reason: Some(format!("Cannot decode image: {err}")),
            });
        }
    };

    let (w, h) = (dyn_img.width(), dyn_img.height());
    if u64::from(w).saturating_mul(u64::from(h)) > MAX_OCR_PIXELS {
        return Ok(ImageBlackoutOutcome {
            image_base64: image_b64.to_string(),
            blackout_boxes: 0,
            hits: Vec::new(),
            ocr_engine: ocr_engine.name().to_string(),
            unread_reason: Some("Image exceeds max OCR pixel budget".to_string()),
        });
    }

    let mut rgba = dyn_img.to_rgba8();
    let lines = match ocr_engine.recognize(&rgba) {
        Ok(l) => l,
        Err(reason) => {
            return Ok(ImageBlackoutOutcome {
                image_base64: image_b64.to_string(),
                blackout_boxes: 0,
                hits: Vec::new(),
                ocr_engine: ocr_engine.name().to_string(),
                unread_reason: Some(reason),
            });
        }
    };

    let mut boxes_to_cover: Vec<(u32, u32, u32, u32)> = Vec::new();
    let mut hits: Vec<RedactionHitDto> = Vec::new();

    for line in &lines {
        let (line_text, word_ranges) = assemble_ocr_line(&line.words);
        if line_text.is_empty() {
            continue;
        }
        let spans = shield.find_sensitive_spans(&line_text, cfg);
        for sp in spans {
            if sp.action == RedactAction::Block {
                return Err(AmbraError::Validation(format!(
                    "隐私脱敏已拦截本次云端视觉请求：截图中检测到高危 {}，未向云端上传图像。",
                    sp.kind.as_str()
                )));
            }
            let matched = &line_text[sp.start..sp.end];
            let char_len = matched.chars().count();
            hits.push(RedactionHitDto {
                kind: sp.kind.as_str().to_string(),
                placeholder: "[IMAGE_OCR_BLACKOUT]".to_string(),
                action: sp.action,
                hint: format!("OCR 区域涂黑, {char_len} chars"),
                char_len,
            });
            for (word_idx, w_start, w_end) in &word_ranges {
                if *w_start < sp.end && *w_end > sp.start {
                    let wb = &line.words[*word_idx];
                    boxes_to_cover.push((wb.x, wb.y, wb.width, wb.height));
                }
            }
        }
    }

    if boxes_to_cover.is_empty() {
        return Ok(ImageBlackoutOutcome {
            image_base64: image_b64.to_string(),
            blackout_boxes: 0,
            hits,
            ocr_engine: ocr_engine.name().to_string(),
            unread_reason: None,
        });
    }

    for &(bx, by, bw, bh) in &boxes_to_cover {
        paint_blackout_rect(&mut rgba, bx, by, bw, bh);
    }

    let encoded_bytes = encode_image(&rgba, detected_format)?;
    let encoded_b64 = base64::engine::general_purpose::STANDARD.encode(encoded_bytes);
    let final_b64 = match data_url_prefix {
        Some(prefix) => format!("{prefix}{encoded_b64}"),
        None => encoded_b64,
    };

    Ok(ImageBlackoutOutcome {
        image_base64: final_b64,
        blackout_boxes: boxes_to_cover.len(),
        hits,
        ocr_engine: ocr_engine.name().to_string(),
        unread_reason: None,
    })
}

fn assemble_ocr_line(words: &[OcrWordBox]) -> (String, Vec<(usize, usize, usize)>) {
    let mut text = String::new();
    let mut ranges = Vec::with_capacity(words.len());
    let mut prev_ascii = false;
    for (idx, w) in words.iter().enumerate() {
        let cur_starts_ascii = w
            .text
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric());
        if !text.is_empty() && prev_ascii && cur_starts_ascii {
            text.push(' ');
        }
        let start = text.len();
        text.push_str(&w.text);
        let end = text.len();
        ranges.push((idx, start, end));
        prev_ascii = w
            .text
            .chars()
            .last()
            .is_some_and(|c| c.is_ascii_alphanumeric());
    }
    (text, ranges)
}

fn paint_blackout_rect(img: &mut RgbaImage, bx: u32, by: u32, bw: u32, bh: u32) {
    let (img_w, img_h) = img.dimensions();
    if img_w == 0 || img_h == 0 {
        return;
    }
    let x0 = (bx as i32 - BOX_PADDING_PX).max(0) as u32;
    let y0 = (by as i32 - BOX_PADDING_PX).max(0) as u32;
    let x1 = (bx.saturating_add(bw) as i32 + BOX_PADDING_PX).min(img_w as i32) as u32;
    let y1 = (by.saturating_add(bh) as i32 + BOX_PADDING_PX).min(img_h as i32) as u32;
    for y in y0..y1 {
        for x in x0..x1 {
            img.put_pixel(x, y, BLACKOUT_COLOR);
        }
    }
}

fn encode_image(rgba: &RgbaImage, format: ImageFormat) -> Result<Vec<u8>, AmbraError> {
    let mut out = Vec::new();
    match format {
        ImageFormat::Png => {
            image::DynamicImage::ImageRgba8(rgba.clone())
                .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
                .map_err(|e| {
                    AmbraError::AiProvider(format!("Failed encoding redacted PNG: {e}"))
                })?;
        }
        _ => {
            let rgb = image::DynamicImage::ImageRgba8(rgba.clone()).to_rgb8();
            let mut encoder = JpegEncoder::new_with_quality(&mut out, 88);
            encoder.encode_image(&rgb).map_err(|e| {
                AmbraError::AiProvider(format!("Failed encoding redacted JPEG: {e}"))
            })?;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockOcr {
        lines: Vec<OcrLineBox>,
    }

    impl OcrEngineTrait for MockOcr {
        fn name(&self) -> &'static str {
            "mock-ocr"
        }

        fn recognize(&self, _img: &RgbaImage) -> Result<Vec<OcrLineBox>, String> {
            Ok(self.lines.clone())
        }
    }

    fn white_png_base64(w: u32, h: u32) -> String {
        let img = RgbaImage::from_pixel(w, h, Rgba([255, 255, 255, 255]));
        let mut buf = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
            .unwrap();
        base64::engine::general_purpose::STANDARD.encode(buf)
    }

    #[test]
    fn ocr_blackout_paints_only_sensitive_word_boxes_and_keeps_safe_pixels() {
        let shield = PrivacyShield::new();
        let cfg = PrivacyRedactionConfig::default();
        let ocr = MockOcr {
            lines: vec![OcrLineBox {
                words: vec![
                    OcrWordBox {
                        text: "Phone:".into(),
                        x: 10,
                        y: 10,
                        width: 30,
                        height: 12,
                    },
                    OcrWordBox {
                        text: "13812345678".into(),
                        x: 50,
                        y: 10,
                        width: 60,
                        height: 12,
                    },
                ],
            }],
        };

        let raw_b64 = white_png_base64(160, 60);
        let outcome = blackout_sensitive_image_base64(&raw_b64, &shield, &cfg, &ocr).unwrap();
        assert_eq!(outcome.blackout_boxes, 1);
        assert_eq!(outcome.hits.len(), 1);
        assert_eq!(outcome.hits[0].kind, "PHONE");

        let decoded_bytes = base64::engine::general_purpose::STANDARD
            .decode(&outcome.image_base64)
            .unwrap();
        let decoded_img = image::load_from_memory(&decoded_bytes).unwrap().to_rgba8();
        // Inside sensitive phone box -> painted dark charcoal blackout
        assert_eq!(*decoded_img.get_pixel(65, 15), BLACKOUT_COLOR);
        // Safe non-sensitive area -> untouched white
        assert_eq!(*decoded_img.get_pixel(15, 15), Rgba([255, 255, 255, 255]));
        assert_eq!(*decoded_img.get_pixel(140, 45), Rgba([255, 255, 255, 255]));
    }

    #[test]
    fn ocr_blackout_blocks_image_containing_private_key() {
        let shield = PrivacyShield::new();
        let cfg = PrivacyRedactionConfig::default();
        let ocr = MockOcr {
            lines: vec![OcrLineBox {
                words: vec![OcrWordBox {
                    text: "-----BEGIN PRIVATE KEY-----MIIEvQIBADAN-----END PRIVATE KEY-----".into(),
                    x: 5,
                    y: 5,
                    width: 100,
                    height: 20,
                }],
            }],
        };
        let raw_b64 = white_png_base64(120, 40);
        let err = blackout_sensitive_image_base64(&raw_b64, &shield, &cfg, &ocr).unwrap_err();
        assert!(err.to_string().contains("PRIVATE_KEY"));
    }
}
