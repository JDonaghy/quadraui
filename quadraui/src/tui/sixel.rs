//! Sixel graphics: pure pixel quantisation and DCS byte encoding.
//!
//! The second TUI image transport, for terminals that speak Sixel but not
//! the Kitty graphics protocol (Windows Terminal 1.22+, foot, mlterm).
//! Like [`crate::tui::kitty_graphics`] this module only turns pixels into
//! bytes; detection lives in `quadraui::tui::caps` and the paint-path
//! caller is `tui::cell_surface::draw_image_sixel`.
//!
//! # Shape
//!
//! [`quantize`] resamples an already-decoded RGBA image to the exact pixel
//! size of its cell placement (Sixel has no placement-side scaling, so a
//! source smaller than the placement is upscaled here) and maps every
//! pixel onto the fixed [`PALETTE_LEN`]-entry 6×6×6 colour cube, alpha
//! pre-blended onto a background colour. [`encode`] turns that indexed
//! image into one `ESC P 0;1;0 q … ESC \` sequence, leaving every pixel a
//! caller marks transparent undrawn: `P2=1` tells the terminal to keep
//! whatever was already on screen under a pixel no colour register
//! touches. The paint path uses that to leave the cells an overlay (menu,
//! tooltip) covers alone.
//!
//! The encoded image's height is always a whole number of six-pixel
//! sixel bands, rounded *down* from the placement height (see
//! [`band_height`]), so the last band never reaches past the placement's
//! bottom cell row.

use crate::types::Color;

/// Colour registers the fixed palette defines: a 6×6×6 RGB cube.
pub(crate) const PALETTE_LEN: usize = 216;

/// Levels per channel in the palette cube.
const LEVELS: u32 = 6;

/// Quantise one 8-bit channel to its nearest cube level, `0..LEVELS`.
fn level(v: u8) -> u8 {
    ((v as u32 * (LEVELS - 1) + 127) / 255) as u8
}

/// The palette register nearest `c` (alpha ignored).
pub(crate) fn palette_index(c: Color) -> u8 {
    let l = LEVELS as u8;
    level(c.r) * l * l + level(c.g) * l + level(c.b)
}

/// Register `index`'s colour as Sixel's 0–100 percent RGB triple.
fn palette_percent(index: u8) -> (u32, u32, u32) {
    let l = LEVELS as u8;
    let pct = |lv: u8| lv as u32 * 100 / (LEVELS - 1);
    (pct(index / (l * l)), pct((index / l) % l), pct(index % l))
}

/// The largest multiple of six pixels that fits in `height_px`, or
/// `height_px` itself when it is under one band.
pub(crate) fn band_height(height_px: u32) -> u32 {
    if height_px < 6 {
        height_px
    } else {
        height_px - height_px % 6
    }
}

/// An image resampled to its placement size, one palette register per
/// pixel, row-major.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IndexedImage {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<u8>,
}

/// Resample `rgba` (`src_w × src_h`, four bytes per pixel) to `target_w ×
/// target_h` by nearest neighbour and map each pixel onto the palette,
/// blending its alpha onto `background` first. An empty source yields an
/// image filled with `background`.
pub(crate) fn quantize(
    src_w: u32,
    src_h: u32,
    rgba: &[u8],
    target_w: u32,
    target_h: u32,
    background: Color,
) -> IndexedImage {
    let mut pixels = Vec::with_capacity((target_w * target_h) as usize);
    let usable = src_w > 0 && src_h > 0 && rgba.len() >= (src_w * src_h * 4) as usize;
    for y in 0..target_h {
        for x in 0..target_w {
            let color = if usable {
                let sx = (x as u64 * src_w as u64 / target_w.max(1) as u64) as u32;
                let sy = (y as u64 * src_h as u64 / target_h.max(1) as u64) as u32;
                let i = ((sy.min(src_h - 1) * src_w + sx.min(src_w - 1)) * 4) as usize;
                let px = &rgba[i..i + 4];
                background.blend(Color::rgb(px[0], px[1], px[2]), px[3] as f64 / 255.0)
            } else {
                background
            };
            pixels.push(palette_index(color));
        }
    }
    IndexedImage {
        width: target_w,
        height: target_h,
        pixels,
    }
}

/// Append one colour's sixel row, run-length encoded: a run of more than
/// three identical sixels becomes `!<count><char>`. Trailing empty sixels
/// are dropped.
fn push_rle(out: &mut String, bits: &[u8]) {
    let end = bits.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    let mut i = 0;
    while i < end {
        let b = bits[i];
        let mut run = 1;
        while i + run < end && bits[i + run] == b {
            run += 1;
        }
        let ch = (b + 63) as char;
        if run > 3 {
            out.push('!');
            out.push_str(&run.to_string());
            out.push(ch);
        } else {
            for _ in 0..run {
                out.push(ch);
            }
        }
        i += run;
    }
}

/// Encode `image` as one Sixel DCS sequence. A pixel for which
/// `transparent(x, y)` is true gets no colour, so the terminal leaves the
/// screen under it as it was (`P2=1`). The raster-attributes header
/// (`"1;1;W;H`) declares a 1:1 pixel aspect and the image's exact size.
pub(crate) fn encode(image: &IndexedImage, transparent: impl Fn(u32, u32) -> bool) -> String {
    let (w, h) = (image.width, image.height);
    let mut out = format!("\x1bP0;1;0q\"1;1;{w};{h}");
    if w == 0 || h == 0 {
        out.push_str("\x1b\\");
        return out;
    }

    let mut used = [false; PALETTE_LEN];
    for &p in &image.pixels {
        used[p as usize] = true;
    }
    for (index, _) in used.iter().enumerate().filter(|(_, u)| **u) {
        let (r, g, b) = palette_percent(index as u8);
        out.push_str(&format!("#{index};2;{r};{g};{b}"));
    }

    // One sixel-bits row per palette register, reused across bands.
    let mut rows: Vec<Vec<u8>> = vec![Vec::new(); PALETTE_LEN];
    let mut band_colors: Vec<u8> = Vec::new();
    let mut band_y = 0;
    while band_y < h {
        band_colors.clear();
        for y in band_y..(band_y + 6).min(h) {
            let bit = 1u8 << (y - band_y);
            for x in 0..w {
                if transparent(x, y) {
                    continue;
                }
                let c = image.pixels[(y * w + x) as usize];
                let row = &mut rows[c as usize];
                if row.is_empty() {
                    row.resize(w as usize, 0);
                    band_colors.push(c);
                }
                row[x as usize] |= bit;
            }
        }
        band_colors.sort_unstable();
        for (n, &c) in band_colors.iter().enumerate() {
            if n > 0 {
                out.push('$');
            }
            out.push('#');
            out.push_str(&c.to_string());
            push_rle(&mut out, &rows[c as usize]);
            rows[c as usize].clear();
        }
        band_y += 6;
        if band_y < h {
            out.push('-');
        }
    }
    out.push_str("\x1b\\");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, c: Color) -> Vec<u8> {
        (0..w * h).flat_map(|_| [c.r, c.g, c.b, c.a]).collect()
    }

    #[test]
    fn palette_maps_primaries_to_cube_corners() {
        assert_eq!(palette_index(Color::rgb(0, 0, 0)), 0);
        assert_eq!(palette_index(Color::rgb(255, 255, 255)), 215);
        assert_eq!(palette_index(Color::rgb(255, 0, 0)), 180);
        assert_eq!(palette_percent(180), (100, 0, 0));
        assert_eq!(palette_percent(215), (100, 100, 100));
    }

    #[test]
    fn band_height_rounds_down_to_whole_bands() {
        assert_eq!(band_height(40), 36);
        assert_eq!(band_height(36), 36);
        assert_eq!(band_height(4), 4);
    }

    #[test]
    fn quantize_upscales_a_smaller_source() {
        let red = Color::rgb(255, 0, 0);
        let img = quantize(1, 1, &solid(1, 1, red), 4, 3, Color::rgb(0, 0, 0));
        assert_eq!((img.width, img.height), (4, 3));
        assert!(img.pixels.iter().all(|&p| p == 180));
    }

    #[test]
    fn quantize_blends_transparent_pixels_onto_background() {
        let clear = Color::rgba(255, 0, 0, 0);
        let img = quantize(2, 2, &solid(2, 2, clear), 2, 2, Color::rgb(255, 255, 255));
        assert!(img.pixels.iter().all(|&p| p == 215));
    }

    #[test]
    fn encode_solid_single_band_exact_bytes() {
        let img = IndexedImage {
            width: 5,
            height: 6,
            pixels: vec![180; 30],
        };
        assert_eq!(
            encode(&img, |_, _| false),
            "\x1bP0;1;0q\"1;1;5;6#180;2;100;0;0#180!5~\x1b\\"
        );
    }

    #[test]
    fn encode_two_bands_separates_with_graphics_newline() {
        let img = IndexedImage {
            width: 2,
            height: 12,
            pixels: vec![0; 24],
        };
        assert_eq!(
            encode(&img, |_, _| false),
            "\x1bP0;1;0q\"1;1;2;12#0;2;0;0;0#0~~-#0~~\x1b\\"
        );
    }

    #[test]
    fn encode_multiple_colours_in_a_band_use_carriage_return() {
        // Top three rows register 0, bottom three register 215.
        let mut pixels = vec![0; 3];
        pixels.extend([215; 3]);
        let img = IndexedImage {
            width: 1,
            height: 6,
            pixels,
        };
        // bits 0b000111 = 7 -> 'F'; 0b111000 = 56 -> 'w'.
        assert_eq!(
            encode(&img, |_, _| false),
            "\x1bP0;1;0q\"1;1;1;6#0;2;0;0;0#215;2;100;100;100#0F$#215w\x1b\\"
        );
    }

    #[test]
    fn encode_leaves_transparent_pixels_undrawn() {
        let img = IndexedImage {
            width: 4,
            height: 6,
            pixels: vec![0; 24],
        };
        // Columns 1 and 2 transparent: the row reads `~??~`.
        let out = encode(&img, |x, _| x == 1 || x == 2);
        assert!(out.ends_with("#0~??~\x1b\\"), "{out:?}");
        // Trailing transparent columns are trimmed from the row.
        let out = encode(&img, |x, _| x >= 2);
        assert!(out.ends_with("#0~~\x1b\\"), "{out:?}");
    }

    #[test]
    fn encode_fully_transparent_image_has_no_sixel_data() {
        let img = IndexedImage {
            width: 3,
            height: 6,
            pixels: vec![0; 18],
        };
        assert_eq!(
            encode(&img, |_, _| true),
            "\x1bP0;1;0q\"1;1;3;6#0;2;0;0;0\x1b\\"
        );
    }
}
