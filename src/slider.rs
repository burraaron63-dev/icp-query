//! Port of the original NumPy slider solver: quantize colors, then scan runs.
//!
//! The upstream gap is a flat square punched out of a photographic background,
//! so the gap's fill is one of the few colors covering a large area. Quantizing
//! to four levels per channel folds the antialiased border into that fill, and
//! the widest run of tall same-color columns with a roughly square aspect ratio
//! marks the gap.
use base64::{Engine, engine::general_purpose::STANDARD};
use std::collections::HashMap;

/// Refuse frames large enough to exhaust memory before allocating one.
const MAX_PIXELS: usize = 16 << 20;

/// Return the slider's x offset in full-resolution pixels, or `None` when the
/// gap cannot be located and the captcha should be re-fetched.
pub fn match_slider_offset(small_b64: &str, big_b64: &str) -> Option<u32> {
    let small = STANDARD.decode(small_b64.trim()).ok()?;
    let big = STANDARD.decode(big_b64.trim()).ok()?;
    // Only the slider's footprint matters, so its pixels are never decoded.
    let (small_width, small_height) = size(&small)?;
    let (pixels, width, height) = decode_rgb(&big)?;

    // The original scans every other row and column, so offsets come back halved.
    let w = width.div_ceil(2);
    let h = height.div_ceil(2);
    let min_side = ((f64::from(small_width.min(small_height)) * 0.25) as usize).max(1);
    let skip_left = small_width as usize / 4;
    // A gap this close to square and this large needs no further search.
    let good_enough = min_side * min_side * 3 / 2;
    if h <= min_side || skip_left >= w {
        return None;
    }

    let mut colors = vec![0u32; w * h];
    for y in 0..h {
        for x in 0..w {
            let p = (2 * y * width + 2 * x) * 3;
            let [r, g, b] = [pixels[p] & !3, pixels[p + 1] & !3, pixels[p + 2] & !3];
            colors[y * w + x] = u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16;
        }
    }

    let mut counts: HashMap<u32, usize> = HashMap::new();
    for &color in &colors {
        *counts.entry(color).or_default() += 1;
    }
    let mut ranked: Vec<_> = counts.into_iter().collect();
    // Ties break on the color value so the same image always yields the same offset.
    ranked.sort_unstable_by_key(|&(color, count)| (std::cmp::Reverse(count), color));
    ranked.truncate(3);

    let mut best_area = 0;
    let mut best_x = 0;
    // run[y * w + x] counts matching pixels in column x ending at row y.
    let mut run = vec![0usize; w * h];
    for (target, _) in ranked {
        for x in 0..w {
            run[x] = usize::from(colors[x] == target);
        }
        for y in 1..h {
            for x in 0..w {
                let (here, above) = (y * w + x, (y - 1) * w + x);
                run[here] = if colors[here] == target {
                    run[above] + 1
                } else {
                    0
                };
            }
        }
        for y in min_side..h {
            let row = &run[y * w..(y + 1) * w];
            let mut x = skip_left;
            while x < w {
                if row[x] < min_side {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < w && row[x] >= min_side {
                    x += 1;
                }
                let run_width = x - start;
                let run_height = row[start];
                let ratio = run_width as f64 / run_height as f64;
                let area = run_width * run_height;
                if ratio > 0.7 && ratio < 1.4 && area > best_area {
                    best_area = area;
                    best_x = start;
                    if best_area >= good_enough {
                        return Some((best_x * 2) as u32);
                    }
                }
            }
        }
    }
    (best_area > 0).then(|| (best_x * 2) as u32)
}

fn reader(data: &[u8]) -> Option<png::Reader<&[u8]>> {
    let mut decoder = png::Decoder::new(data);
    // Expand palettes and 16-bit samples so every frame arrives as 8-bit channels.
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    decoder.read_info().ok()
}

fn size(data: &[u8]) -> Option<(u32, u32)> {
    let info = reader(data)?;
    let (width, height) = (info.info().width, info.info().height);
    (width > 0 && height > 0).then_some((width, height))
}

/// Decode to packed 8-bit RGB triples plus the frame's width and height.
fn decode_rgb(data: &[u8]) -> Option<(Vec<u8>, usize, usize)> {
    let mut reader = reader(data)?;
    let (width, height) = (reader.info().width as usize, reader.info().height as usize);
    if width == 0 || height == 0 || width.checked_mul(height)? > MAX_PIXELS {
        return None;
    }
    let mut buffer = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buffer).ok()?;
    let channels = match frame.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        // normalize_to_color8 expands palettes, so an indexed frame is unexpected.
        png::ColorType::Indexed => return None,
    };
    let mut rgb = Vec::with_capacity(width * height * 3);
    for row in buffer[..frame.buffer_size()].chunks_exact(frame.line_size) {
        for pixel in row.chunks_exact(channels).take(width) {
            match channels {
                1 | 2 => rgb.extend_from_slice(&[pixel[0], pixel[0], pixel[0]]),
                _ => rgb.extend_from_slice(&pixel[..3]),
            }
        }
    }
    (rgb.len() == width * height * 3).then_some((rgb, width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draw a busy background with a flat square gap punched in, standing in for
    /// the photographic backgrounds the solver is tuned for. A gray ramp keeps
    /// every background color off the gap's color and spread thin enough that
    /// the gap is the largest same-color square.
    fn synthetic(gap_x: u32, gap_y: u32, side: u32) -> String {
        let (width, height) = (500u32, 190u32);
        let mut rgb = Vec::with_capacity((width * height * 3) as usize);
        for y in 0..height {
            for x in 0..width {
                let inside =
                    (gap_x..gap_x + side).contains(&x) && (gap_y..gap_y + side).contains(&y);
                if inside {
                    rgb.extend_from_slice(&[200, 40, 40]);
                } else {
                    let shade = ((x * 7 + y * 13) % 256) as u8;
                    rgb.extend_from_slice(&[shade, shade, shade]);
                }
            }
        }
        let mut png_bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut png_bytes, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&rgb).unwrap();
        drop(writer);
        STANDARD.encode(&png_bytes)
    }

    fn blank(width: u32, height: u32) -> String {
        let mut png_bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut png_bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&vec![0; (width * height * 4) as usize])
            .unwrap();
        drop(writer);
        STANDARD.encode(&png_bytes)
    }

    #[test]
    fn locates_a_synthetic_gap() {
        let small = blank(70, 70);
        // Even offsets survive the half-resolution scan exactly.
        for gap_x in [120, 200, 310] {
            let offset = match_slider_offset(&small, &synthetic(gap_x, 60, 70)).unwrap();
            assert_eq!(offset, gap_x, "gap at x={gap_x} resolved to {offset}");
        }
    }

    #[test]
    fn matches_the_python_offset_on_a_live_captcha() {
        // Captured from the upstream captcha endpoint. The original NumPy solver
        // answered 132 for this pair; the port must agree.
        let big = STANDARD.encode(include_bytes!("../tests/fixtures/slider_big.png"));
        let small = STANDARD.encode(include_bytes!("../tests/fixtures/slider_small.png"));
        assert_eq!(match_slider_offset(&small, &big), Some(132));
    }

    #[test]
    fn rejects_unusable_input() {
        let small = blank(70, 70);
        assert_eq!(match_slider_offset(&small, "not base64 at all"), None);
        assert_eq!(
            match_slider_offset(&small, &STANDARD.encode(b"not a png")),
            None
        );
        assert_eq!(match_slider_offset("", &synthetic(200, 60, 70)), None);
        // A background narrower than the slider's skipped margin has nowhere to scan.
        assert_eq!(match_slider_offset(&small, &blank(8, 8)), None);
    }
}
