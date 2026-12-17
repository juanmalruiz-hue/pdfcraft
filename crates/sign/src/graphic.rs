//! A picture in a visible signature, where the signer's name would be large (Acrobat: Configure
//! Signature Appearance ▸ Draw or Image, and typed signatures). Drawn as Fill & Sign draws its
//! signatures: ink smoothed and stroked with round ends, typed outlines filled with the non-zero
//! winding rule, images with their alpha as a soft mask.

use std::sync::Arc;

use pdfcraft_annot::appearance::smooth_segments;
use pdfcraft_cos::{Dict, Document, ObjRef, Object, Stream};

use crate::SignError;

/// Bounds the content stream a graphic from settings or an agent can produce. A typed name in
/// the script font stays under 262,144 points.
const MAX_POINTS: usize = 300_000;
/// Image limits: a side and the whole picture (the UI keeps signature images under 4 MP).
const MAX_SIDE: u32 = 8192;
const MAX_PIXELS: u64 = 1 << 24;

/// Placement of an imported image behind the visible signature's detail text.
/// All values are percentages. Position is measured from the left and top of
/// the remaining space after fitting the image. Size preserves its aspect ratio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackgroundPlacement {
    pub x: u8,
    pub y: u8,
    pub size: u8,
    pub opacity: u8,
}

impl Default for BackgroundPlacement {
    fn default() -> Self {
        Self { x: 50, y: 50, size: 100, opacity: 100 }
    }
}

impl BackgroundPlacement {
    /// Fitted image rectangle in PDF coordinates. Used by the preview and the signed appearance.
    pub fn image_rect(self, area: [f64; 4], width: u32, height: u32) -> [f64; 4] {
        let (w, h) = (f64::from(width.max(1)), f64::from(height.max(1)));
        let scale = (area[2].max(0.0) / w).min(area[3].max(0.0) / h) * f64::from(self.size.clamp(1, 100)) / 100.0;
        let (iw, ih) = (w * scale, h * scale);
        let x = area[0] + (area[2] - iw).max(0.0) * f64::from(self.x.min(100)) / 100.0;
        let y = area[1] + (area[3] - ih).max(0.0) * f64::from(100 - self.y.min(100)) / 100.0;
        [x, y, iw, ih]
    }
}


/// Layout of text blocks in a visible signature. Coordinates are PDF points, with y up.
/// Kept in the signing crate so the preview and the signed appearance use identical wrapping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextLayout {
    /// 0: details only, 1: identity left / details right, 2: identity above details.
    pub composition: u8,
    /// Share of the available width or height assigned to the identity.
    pub split: u8,
    pub primary_font_max: u8,
    pub primary_alignment: u8,
    pub primary_dni: bool,
    pub details_dni: bool,
    /// 0: background, 1: graphic at left, 2: graphic at right.
    pub image_mode: u8,
    pub detail_font_max: u8,
    pub detail_alignment: u8,
    pub gap: u8,
}

impl Default for TextLayout {
    fn default() -> Self {
        Self { composition: 0, split: 50, primary_font_max: 36, primary_alignment: 1,
            primary_dni: true, details_dni: true, image_mode: 0, detail_font_max: 12, detail_alignment: 0, gap: 2 }
    }
}

/// Remove only an explicit DNI suffix as displayed by Spanish certificate subjects.
/// The certificate itself and the cryptographic signer identity are never changed.
pub fn visible_name(name: &str, with_dni: bool) -> &str {
    if !with_dni {
        if let Some((base, suffix)) = name.rsplit_once(" - DNI ") {
            if !base.is_empty() && !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ') {
                return base.trim_end();
            }
        }
    }
    name
}

#[derive(Clone, Debug)]
pub struct TextLine {
    pub text: String,
    pub x: f64,
    pub baseline: f64,
    pub size: f64,
}

#[derive(Clone, Debug, Default)]
pub struct ComposedAppearance {
    pub graphic_area: Option<[f64; 4]>,
    pub lines: Vec<TextLine>,
}

/// Fit a block in [x, y, width, height], increasing the text to its configured maximum
/// where possible and wrapping and shrinking it as the available rectangle changes.
fn fit_text(lines: &[String], area: [f64; 4], maximum: u8, alignment: u8, unicode: bool) -> Vec<TextLine> {
    use pdfcraft_fonts::{helvetica_width, inter_width, wrap, wrap_with};
    let [x, y, w, h] = area;
    if lines.is_empty() || w <= 0.1 || h <= 0.1 { return Vec::new(); }
    let measure = |s: &str, size: f64| if unicode { inter_width(s, size) } else { helvetica_width(s, size) };
    let wrapped = |size| -> Vec<String> { lines.iter().flat_map(|l| {
        if unicode { wrap_with(l, size, w, inter_width) } else { wrap(l, size, w) }
    }).collect() };
    let fits = |size: f64, all: &[String]| all.len() as f64 * size * 1.15 <= h + 1e-6
        && all.iter().all(|l| measure(l, size) <= w + 1e-6);
    let mut lo = 0.0;
    let mut hi = f64::from(maximum.clamp(1, 72)).min(h / 1.15);
    for _ in 0..22 {
        let mid = (lo + hi) / 2.0;
        if fits(mid, &wrapped(mid)) { lo = mid; } else { hi = mid; }
    }
    // Floor only to the precision the PDF writer supports, so rounding cannot cause clipping.
    let size = (lo * 100.0).floor() / 100.0;
    if size < 0.1 { return Vec::new(); }
    let all = wrapped(size);
    let top = y + h;
    all.into_iter().enumerate().map(|(i, text)| {
        let spare = (w - measure(&text, size)).max(0.0);
        TextLine { text, x: x + spare * f64::from(alignment.min(2)) / 2.0,
            baseline: top - size * 0.9 - i as f64 * size * 1.15, size }
    }).collect()
}

pub fn compose_appearance(w: f64, h: f64, options: TextLayout, name: &str, details: &[String],
                          graphic: bool, unicode: bool) -> ComposedAppearance {
    if !w.is_finite() || !h.is_finite() || w <= 1.0 || h <= 1.0 { return ComposedAppearance::default(); }
    let pad = (w.min(h) * 0.04).clamp(0.25, 4.0);
    let mut text = [pad, pad, (w - 2.0 * pad).max(0.0), (h - 2.0 * pad).max(0.0)];
    let gap = f64::from(options.gap.min(20)).min(text[2].min(text[3]) / 4.0);
    let mut out = ComposedAppearance::default();
    if graphic {
        if options.image_mode == 0 || (details.is_empty() && options.composition == 0) {
            out.graphic_area = Some(text);
        } else {
            let width = ((text[2] - gap) * 0.35).max(0.0);
            let area = [if options.image_mode == 1 { text[0] } else { text[0] + text[2] - width }, text[1], width, text[3]];
            out.graphic_area = Some(area);
            if options.image_mode == 1 { text[0] += width + gap; }
            text[2] = (text[2] - width - gap).max(0.0);
        }
    }
    if options.composition != 0 && !name.is_empty() {
        let share = f64::from(options.split.clamp(15, 85)) / 100.0;
        let [x, y, width, height] = text;
        let a = if options.composition == 1 {
            let primary = ((width - gap) * share).max(0.0);
            text = [x + primary + gap, y, (width - primary - gap).max(0.0), height];
            [x, y, primary, height]
        } else {
            let primary = ((height - gap) * share).max(0.0);
            text = [x, y, width, (height - primary - gap).max(0.0)];
            [x, y + height - primary, width, primary]
        };
        let principal = vec![visible_name(name, options.primary_dni).to_string()];
        out.lines.extend(fit_text(&principal, a, options.primary_font_max, options.primary_alignment, unicode));
    }
    out.lines.extend(fit_text(details, text, options.detail_font_max, options.detail_alignment, unicode));
    out
}

#[cfg(test)]
mod custom_layout_tests {
    use super::*;
    #[test]
    fn custom_layout_adapts_three_arrangements_to_rectangles() {
        let name = "MALDONADO RUIZ JUAN - DNI 12345678X";
        let details = vec!["Firmado digitalmente por".into(), name.into(), "Fecha: 2026.12.17".into()];
        let wider = compose_appearance(280.0, 60.0, TextLayout { detail_font_max: 30, ..TextLayout::default() }, name, &details, true, false);
        let narrower = compose_appearance(100.0, 60.0, TextLayout { detail_font_max: 30, ..TextLayout::default() }, name, &details, true, false);
        assert!(wider.lines[0].size >= narrower.lines[0].size);
        for mode in 0..=2 {
            for (w, h) in [(240.0, 50.0), (90.0, 100.0), (125.0, 45.0)] {
                let composed = compose_appearance(w, h, TextLayout { composition: mode, primary_dni: false, ..TextLayout::default() }, name, &details, true, false);
                assert!(composed.graphic_area.is_some() && !composed.lines.is_empty());
                for l in composed.lines {
                    assert!(l.x >= 0.0 && l.baseline >= 0.0 && l.baseline <= h);
                    assert!(l.x + pdfcraft_fonts::helvetica_width(&l.text, l.size) <= w + 0.02);
                }
            }
        }
        assert_eq!(visible_name(name, false), "MALDONADO RUIZ JUAN");
        assert_eq!(visible_name(name, true), name);
    }
}

#[derive(Clone, PartialEq)]
pub enum Graphic {
    /// Drawn strokes, y up, in units where the drawing pad is 1 wide (as Fill & Sign saves them).
    Strokes(Vec<Vec<[f64; 2]>>),
    /// Closed outlines, y up, filled with the non-zero winding rule: a typed signature in the script font.
    Outlines(Vec<Vec<[f64; 2]>>),
    /// Straight (not premultiplied) RGBA pixels, rows from the top.
    Image { width: u32, height: u32, rgba: Arc<Vec<u8>> },
}

/// Sizes only: a graphic can hold megabytes of pixels or points.
impl std::fmt::Debug for Graphic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Graphic::Strokes(s) => write!(f, "Strokes({} strokes, {} points)", s.len(), s.iter().map(Vec::len).sum::<usize>()),
            Graphic::Outlines(c) => write!(f, "Outlines({} contours, {} points)", c.len(), c.iter().map(Vec::len).sum::<usize>()),
            Graphic::Image { width, height, rgba } => write!(f, "Image({width}x{height}, {} bytes)", rgba.len()),
        }
    }
}

fn bad(why: &str) -> SignError {
    SignError::Pdf(format!("the signature graphic {why}"))
}

/// The drawing's bounds `[x0, y0, x1, y1]` over `points`, refusing non-finite or unbounded ones.
fn bounds<'a>(points: impl Iterator<Item = &'a [f64; 2]>) -> Result<[f64; 4], SignError> {
    let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    for p in points {
        if !p.iter().all(|v| v.is_finite()) {
            return Err(bad("has a point that isn't a number"));
        }
        b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
    }
    if !b.iter().all(|v| v.is_finite()) {
        return Err(bad("is empty"));
    }
    if !((b[2] - b[0]).is_finite() && (b[3] - b[1]).is_finite()) {
        return Err(bad("is too large"));
    }
    Ok(b)
}

/// `(scale, x, y)` placing `b` as large as fits in `area` (`[x, y, w, h]`), centred.
fn fit(b: [f64; 4], area: [f64; 4]) -> (f64, f64, f64) {
    // A dot or a straight line has no extent on an axis; it is placed by the other one.
    let (bw, bh) = ((b[2] - b[0]).max(1e-9), (b[3] - b[1]).max(1e-9));
    let k = (area[2] / bw).min(area[3] / bh);
    (k, area[0] + (area[2] - (b[2] - b[0]) * k) / 2.0, area[1] + (area[3] - (b[3] - b[1]) * k) / 2.0)
}

impl Graphic {
    fn check(&self) -> Result<(), SignError> {
        let points = match self {
            Graphic::Strokes(s) => s.iter().map(Vec::len).sum::<usize>(),
            Graphic::Outlines(c) => {
                if !c.iter().any(|c| c.len() > 2) {
                    return Err(bad("has no outline that encloses anything"));
                }
                c.iter().map(Vec::len).sum()
            }
            Graphic::Image { width, height, rgba } => {
                if *width == 0 || *height == 0 || *width > MAX_SIDE || *height > MAX_SIDE || u64::from(*width) * u64::from(*height) > MAX_PIXELS {
                    return Err(bad(&format!("image is {width} x {height} pixels; at most {MAX_SIDE} per side and 16 megapixels")));
                }
                let expected = (*width as usize).checked_mul(*height as usize).and_then(|n| n.checked_mul(4));
                if expected != Some(rgba.len()) {
                    return Err(bad("image's pixels don't match its size"));
                }
                return Ok(());
            }
        };
        if points > MAX_POINTS {
            return Err(bad(&format!("has {points} points; at most {MAX_POINTS}")));
        }
        Ok(())
    }

    /// Draw an imported image behind the details, using the same PDF image and
    /// soft-mask path as the ordinary graphic. `area` uses PDF coordinates (y up).
    pub(crate) fn draw_background(
        &self, doc: &mut Document, area: [f64; 4], placement: BackgroundPlacement,
    ) -> Result<(String, Option<ObjRef>), SignError> {
        self.check()?;
        let Graphic::Image { width, height, rgba } = self else {
            return Err(bad("must be an image to use background placement"));
        };
        let placed = placement.image_rect(area, *width, *height);
        let opacity = u16::from(placement.opacity.min(100));
        let adjusted = if opacity == 100 {
            Arc::clone(rgba)
        } else {
            let mut pixels = rgba.as_ref().clone();
            for pixel in pixels.chunks_exact_mut(4) {
                pixel[3] = ((u16::from(pixel[3]) * opacity + 50) / 100) as u8;
            }
            Arc::new(pixels)
        };
        let image = Graphic::Image { width: *width, height: *height, rgba: adjusted };
        image.draw(doc, placed)
    }

    /// Check the graphic and draw it into `area` (`[x, y, w, h]` in the appearance's space):
    /// content operators, and the image XObject added to `doc` that they name `/Im1`.
    pub(crate) fn draw(&self, doc: &mut Document, area: [f64; 4]) -> Result<(String, Option<ObjRef>), SignError> {
        self.check()?;
        let n = crate::pdf::fmt;
        match self {
            Graphic::Strokes(strokes) => {
                let curves: Vec<Vec<[(f64, f64); 3]>> =
                    strokes.iter().map(|s| smooth_segments(&s.iter().map(|p| (p[0], p[1])).collect::<Vec<_>>())).collect();
                // Curves stay within their points and control points.
                let controls: Vec<[f64; 2]> = curves.iter().flatten().flat_map(|[a, b, _]| [[a.0, a.1], [b.0, b.1]]).collect();
                let b = bounds(strokes.iter().flatten().chain(&controls))?;
                // Fill & Sign draws 1.5 pt ink on a 150 pt wide pad: 1% of the pad's width.
                let probe = fit(b, area).0;
                let width = (probe * 0.01).clamp(0.3, 4.0);
                let inset = [area[0] + width / 2.0, area[1] + width / 2.0, (area[2] - width).max(0.0), (area[3] - width).max(0.0)];
                let (k, x, y) = fit(b, inset);
                let at = |p: (f64, f64)| format!("{} {}", n(x + (p.0 - b[0]) * k), n(y + (p.1 - b[1]) * k));
                let mut c = format!("q 0 G {} w 1 J 1 j\n", n(width));
                for (s, segments) in strokes.iter().zip(&curves) {
                    let Some(first) = s.first() else { continue };
                    let start = at((first[0], first[1]));
                    c.push_str(&format!("{start} m\n"));
                    if segments.is_empty() {
                        // A dot: a zero-length line, which round caps draw as a disc.
                        c.push_str(&format!("{start} l\n"));
                    }
                    for [p, q, e] in segments {
                        c.push_str(&format!("{} {} {} c\n", at(*p), at(*q), at(*e)));
                    }
                    c.push_str("S\n");
                }
                c.push_str("Q\n");
                Ok((c, None))
            }
            Graphic::Outlines(contours) => {
                let closed: Vec<&Vec<[f64; 2]>> = contours.iter().filter(|c| c.len() > 2).collect();
                let b = bounds(closed.iter().copied().flatten())?;
                let (k, x, y) = fit(b, area);
                let mut c = String::from("q 0 g\n");
                for contour in closed {
                    for (i, p) in contour.iter().enumerate() {
                        c.push_str(&format!("{} {} {}\n", n(x + (p[0] - b[0]) * k), n(y + (p[1] - b[1]) * k), if i == 0 { "m" } else { "l" }));
                    }
                    c.push_str("h\n");
                }
                c.push_str("f\nQ\n");
                Ok((c, None))
            }
            Graphic::Image { width, height, rgba } => {
                let (w, h) = (f64::from(*width), f64::from(*height));
                let (k, x, y) = fit([0.0, 0.0, w, h], area);
                let image = image_xobject(doc, *width, *height, rgba);
                Ok((format!("q {} 0 0 {} {} {} cm /Im1 Do Q\n", n(w * k), n(h * k), n(x), n(y)), Some(image)))
            }
        }
    }
}

/// An RGB image XObject, with a soft mask when any pixel isn't opaque. `rgba` is checked.
fn image_xobject(doc: &mut Document, width: u32, height: u32, rgba: &[u8]) -> ObjRef {
    let dict = |space: &str| {
        let mut d = Dict::new();
        d.set(b"Type".to_vec(), Object::name("XObject"));
        d.set(b"Subtype".to_vec(), Object::name("Image"));
        d.set(b"Width".to_vec(), Object::Int(i64::from(width)));
        d.set(b"Height".to_vec(), Object::Int(i64::from(height)));
        d.set(b"ColorSpace".to_vec(), Object::name(space));
        d.set(b"BitsPerComponent".to_vec(), Object::Int(8));
        d
    };
    let (pixels, _) = rgba.as_chunks::<4>();
    let rgb: Vec<u8> = pixels.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut d = dict("DeviceRGB");
    if pixels.iter().any(|p| p[3] != 255) {
        let alpha: Vec<u8> = pixels.iter().map(|p| p[3]).collect();
        let mask = doc.add(Object::Stream(Stream::flate(dict("DeviceGray"), &alpha)));
        d.set(b"SMask".to_vec(), Object::Ref(mask));
    }
    doc.add(Object::Stream(Stream::flate(d, &rgb)))
}
