// SPDX-License-Identifier: AGPL-3.0-only
use crate::{
    MAX_OUTPUT_BYTES, Result,
    chart::{Chart, SlideStyle, mark_critical_notes},
    judgement::{Window, bands, protect_with_resolution},
};
use serde::{Deserialize, Serialize};
use std::io::Write;
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    pub judge: bool,
    /// Show only pre-note bands for notes with surviving early ATTACK. Implies judge.
    pub early_attack_only: bool,
    pub easy: bool,
    pub divisions: bool,
    pub format: String,
    pub zoom: f64,
    pub column: Option<usize>,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            judge: false,
            early_attack_only: false,
            easy: false,
            divisions: true,
            format: "png".into(),
            zoom: 1.0,
            column: None,
        }
    }
}
impl Options {
    fn shows_judgements(&self) -> bool {
        self.judge || self.early_attack_only
    }
}
#[derive(Debug, Serialize)]
pub struct Dimensions {
    pub width: u32,
    pub height: u32,
    pub pixels_per_second: f64,
    pub columns: usize,
}
// Preserve native text size on wide full-chart images (e.g. 41 columns), with
// a fallback budget that still fits the 256 MiB render-worker limit.
const MAX_PIXELS: f64 = 40_000_000.0;
const MAX_SIDE: f64 = 32768.0;
const STRIDE: f64 = 248.0;
const FOOT: f64 = 28.0;
type Color = [u8; 4];
fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
    [r, g, b, a]
}
fn grade(g: &str) -> Color {
    match g {
        "JC" => rgba(255, 225, 94, 64),
        "JUSTICE" => rgba(255, 143, 72, 85),
        "ATTACK" => rgba(82, 218, 139, 69),
        _ => rgba(119, 186, 255, 68),
    }
}
fn validate(c: &Chart, o: &Options) -> Result<()> {
    if !o.zoom.is_finite() || !(0.5..=2.0).contains(&o.zoom) {
        return Err("zoom must be between 0.5 and 2".into());
    }
    if !matches!(o.format.as_str(), "png" | "jpg" | "jpeg") {
        return Err("Unsupported output format".into());
    }
    if o.shows_judgements() && !crate::judgement::supported(&c.notes) {
        return Err("Invalid ground-note geometry or timing for judgements".into());
    }
    Ok(())
}
fn sheet(c: &Chart, o: &Options) -> Result<(crate::layout::Layout, f64, f64)> {
    validate(c, o)?;
    let mut layout = crate::layout::layout(c, o.zoom);
    if let Some(column) = o.column {
        if column == 0 || column > layout.ranges.len() {
            return Err("Column outside chart".into());
        }
        layout.ranges = vec![layout.ranges[column - 1]];
    }
    let w = (48.0 + STRIDE * layout.ranges.len() as f64).max(720.0);
    let h = track_height(&layout) + 88.0 + FOOT;
    Ok((layout, w, h))
}
fn track_height(layout: &crate::layout::Layout) -> f64 {
    layout
        .ranges
        .iter()
        .map(|(a, b)| (b - a) * layout.pps)
        .fold(0.0, f64::max)
}
pub fn dimensions(c: &Chart, o: &Options) -> Result<Dimensions> {
    let (layout, w, h) = sheet(c, o)?;
    Ok(fit(&layout, w, h))
}
fn fit(layout: &crate::layout::Layout, w: f64, h: f64) -> Dimensions {
    let scale = (MAX_PIXELS / (w * h))
        .sqrt()
        .min(1.0)
        .min(MAX_SIDE / w)
        .min(MAX_SIDE / h);
    Dimensions {
        width: (w * scale).floor() as u32,
        height: (h * scale).floor() as u32,
        pixels_per_second: layout.pps * scale,
        columns: layout.ranges.len(),
    }
}
struct Canvas {
    pix: Pixmap,
    scale: f32,
    font: &'static fontdue::Font,
    blend: tiny_skia::BlendMode,
    clip_x: Option<(f64, f64)>,
}
// Store the strongest bevel sample at each pixel, rather than compositing
// shadows for every note. Coincident edges cannot keep getting darker/brighter.
struct Relief {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    scale: f64,
    shades: Vec<i16>,
}
impl Relief {
    fn new(v: &Canvas, left: f64, right: f64, top: f64, bottom: f64) -> Self {
        let scale = v.scale as f64;
        let left = (left * scale).floor().max(0.0) as usize;
        let right = ((right * scale).ceil() as usize).min(v.pix.width() as usize);
        let top = (top * scale).floor().max(0.0) as usize;
        let bottom = ((bottom * scale).ceil() as usize).min(v.pix.height() as usize);
        let width = right.saturating_sub(left);
        let height = bottom.saturating_sub(top);
        Self {
            left,
            top,
            width,
            height,
            scale,
            shades: vec![0; width * height],
        }
    }
    // A soft, inset bevel: its outer edge is the actual window boundary.
    fn edge(&mut self, a: (f64, f64), b: (f64, f64), inward: (f64, f64), depth: f64) {
        let depth = depth.min(4.5) * self.scale;
        if depth <= 0.0 || a == b {
            return;
        }
        let a = [a.0 * self.scale, a.1 * self.scale];
        let b = [b.0 * self.scale, b.1 * self.scale];
        let normal = [inward.0, inward.1];
        let axis = usize::from(normal[1] != 0.0);
        let lo = [
            a[0].min(b[0]) + (normal[0] * depth).min(0.0),
            a[1].min(b[1]) + (normal[1] * depth).min(0.0),
        ];
        let hi = [
            a[0].max(b[0]) + (normal[0] * depth).max(0.0),
            a[1].max(b[1]) + (normal[1] * depth).max(0.0),
        ];
        let x0 = (lo[0].floor().max(self.left as f64) as usize).min(self.left + self.width);
        let x1 = (hi[0].ceil().max(0.0) as usize).min(self.left + self.width);
        let y0 = (lo[1].floor().max(self.top as f64) as usize).min(self.top + self.height);
        let y1 = (hi[1].ceil().max(0.0) as usize).min(self.top + self.height);
        for y in y0..y1 {
            for x in x0..x1 {
                let pixel = [x as f64, y as f64];
                let coverage = (hi[0].min(pixel[0] + 1.0) - lo[0].max(pixel[0])).max(0.0)
                    * (hi[1].min(pixel[1] + 1.0) - lo[1].max(pixel[1])).max(0.0);
                let t = ((pixel[axis] + 0.5 - a[axis]) * normal[axis] / depth).clamp(0.0, 1.0);
                let fade = (1.0 - t) * (1.0 - t) * (1.0 + 2.0 * t);
                let shade = (80.0 * coverage * fade * normal[axis]).round() as i16;
                let slot = &mut self.shades[(y - self.top) * self.width + x - self.left];
                if shade.abs() > slot.abs() || (shade.abs() == slot.abs() && shade < *slot) {
                    *slot = shade;
                }
            }
        }
    }
    fn paint(self, v: &mut Canvas) {
        let stride = v.pix.width() as usize;
        let pixels = v.pix.data_mut();
        for y in 0..self.height {
            for x in 0..self.width {
                let shade = self.shades[y * self.width + x];
                if shade == 0 {
                    continue;
                }
                let color = if shade > 0 {
                    [255, 248, 220]
                } else {
                    [8, 15, 29]
                };
                let alpha = shade.unsigned_abs() as u32;
                let at = ((self.top + y) * stride + self.left + x) * 4;
                for k in 0..3 {
                    pixels[at + k] =
                        ((color[k] * alpha + pixels[at + k] as u32 * (255 - alpha)) / 255) as u8;
                }
            }
        }
    }
}
impl Canvas {
    // All rectangles belong to one nonzero-winding path. Overlapping intervals
    // are painted once, so dense JC windows never accumulate opacity.
    fn union_rects(&mut self, rects: &[[f64; 4]], color: Color) {
        let mut path = PathBuilder::new();
        for &[x1, y1, x2, y2] in rects {
            if let Some(rect) =
                tiny_skia::Rect::from_xywh(x1 as f32, y1 as f32, (x2 - x1) as f32, (y2 - y1) as f32)
            {
                path.push_rect(rect);
            }
        }
        if let Some(path) = path.finish() {
            let mut paint = Paint::default();
            paint.set_color_rgba8(color[0], color[1], color[2], color[3]);
            self.pix.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::from_scale(self.scale, self.scale),
                None,
            );
        }
    }
    fn path(&mut self, points: &[(f64, f64)], color: Color, stroke: Option<f32>, closed: bool) {
        let clipped;
        let points = if closed && let Some((left, right)) = self.clip_x {
            clipped = clip_x(points.to_vec(), left, right);
            clipped.as_slice()
        } else {
            points
        };
        if points.len() < 2 {
            return;
        }
        let mut p = PathBuilder::new();
        p.move_to(points[0].0 as f32, points[0].1 as f32);
        for &(x, y) in &points[1..] {
            p.line_to(x as f32, y as f32);
        }
        if closed {
            p.close();
        }
        if let Some(p) = p.finish() {
            let mut paint = Paint {
                blend_mode: self.blend,
                ..Default::default()
            };
            paint.set_color_rgba8(color[0], color[1], color[2], color[3]);
            let tr = Transform::from_scale(self.scale, self.scale);
            if let Some(width) = stroke {
                self.pix.stroke_path(
                    &p,
                    &paint,
                    &Stroke {
                        width,
                        ..Default::default()
                    },
                    tr,
                    None,
                );
            } else {
                self.pix.fill_path(&p, &paint, FillRule::Winding, tr, None);
            }
        }
    }
    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, color: Color) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        self.path(
            &[(x, y), (x + w, y), (x + w, y + h), (x, y + h)],
            color,
            None,
            true,
        );
    }
    fn text(&mut self, x: f64, y: f64, size: f32, text: &str, color: Color) {
        let s = self.scale;
        let mut px = x as f32 * s;
        let baseline = y as f32 * s;
        let (w, h) = (self.pix.width() as i32, self.pix.height() as i32);
        for ch in text.chars() {
            let (m, b) = self.font.rasterize(ch, size * s);
            let left = px.floor() as i32 + m.xmin;
            let top = baseline.floor() as i32 - m.ymin - m.height as i32;
            for row in 0..m.height {
                let yy = top + row as i32;
                if yy < 0 || yy >= h {
                    continue;
                }
                for col in 0..m.width {
                    let xx = left + col as i32;
                    if xx < 0 || xx >= w {
                        continue;
                    }
                    let a = b[row * m.width + col] as u32 * color[3] as u32 / 255;
                    let at = (yy as usize * w as usize + xx as usize) * 4;
                    let data = self.pix.data_mut();
                    for k in 0..3 {
                        data[at + k] =
                            ((color[k] as u32 * a + data[at + k] as u32 * (255 - a)) / 255) as u8;
                    }
                }
            }
            px += m.advance_width;
        }
    }
}
// Sutherland-Hodgman horizontal clipping: paths crossing columns never bleed.
fn clip_y(mut p: Vec<(f64, f64)>, lo: f64, hi: f64) -> Vec<(f64, f64)> {
    for (edge, lower) in [(lo, true), (hi, false)] {
        let mut out = Vec::new();
        if p.is_empty() {
            break;
        }
        let mut a = *p.last().unwrap();
        for &b in &p {
            let ia = if lower { a.1 >= edge } else { a.1 <= edge };
            let ib = if lower { b.1 >= edge } else { b.1 <= edge };
            if ia != ib {
                let r = (edge - a.1) / (b.1 - a.1);
                out.push((a.0 + (b.0 - a.0) * r, edge));
            }
            if ib {
                out.push(b);
            }
            a = b;
        }
        p = out;
    }
    p
}
// Clip vertices before rasterization: no per-note canvas or mask allocation.
fn clip_x(p: Vec<(f64, f64)>, left: f64, right: f64) -> Vec<(f64, f64)> {
    clip_y(p.into_iter().map(|(x, y)| (y, x)).collect(), left, right)
        .into_iter()
        .map(|(y, x)| (x, y))
        .collect()
}
struct Bounded(Vec<u8>);
impl Write for Bounded {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if self.0.len() + b.len() > MAX_OUTPUT_BYTES {
            return Err(std::io::Error::other("Encoded image too large"));
        }
        self.0.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl Canvas {
    #[allow(clippy::too_many_arguments)]
    fn rounded(
        &mut self,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        r: f64,
        color: Color,
        top: f64,
        bottom: f64,
    ) {
        let r = r.min(w / 2.0).min(h / 2.0);
        let mut ps = Vec::new();
        for (cx, cy, start) in [
            (x + r, y + r, std::f64::consts::PI),
            (x + w - r, y + r, std::f64::consts::PI * 1.5),
            (x + w - r, y + h - r, 0.0),
            (x + r, y + h - r, std::f64::consts::PI / 2.0),
        ] {
            for i in 0..=4 {
                let a = start + i as f64 * std::f64::consts::PI / 8.0;
                ps.push((cx + r * a.cos(), cy + r * a.sin()));
            }
        }
        self.path(&clip_y(ps, top, bottom), color, None, true);
    }
    fn gradient(
        &mut self,
        points: &[(f64, f64)],
        yb: f64,
        yt: f64,
        stops: Vec<tiny_skia::GradientStop>,
    ) {
        use tiny_skia::{LinearGradient, Point, SpreadMode};
        let clipped;
        let points = if let Some((left, right)) = self.clip_x {
            clipped = clip_x(points.to_vec(), left, right);
            clipped.as_slice()
        } else {
            points
        };
        if points.len() < 3 || yb <= yt {
            return;
        }
        let Some(shader) = LinearGradient::new(
            Point::from_xy(0.0, yt as f32),
            Point::from_xy(0.0, yb as f32),
            stops,
            SpreadMode::Pad,
            Transform::identity(),
        ) else {
            return;
        };
        let mut p = PathBuilder::new();
        p.move_to(points[0].0 as f32, points[0].1 as f32);
        for &(x, y) in &points[1..] {
            p.line_to(x as f32, y as f32);
        }
        p.close();
        if let Some(p) = p.finish() {
            let paint = Paint {
                shader,
                blend_mode: tiny_skia::BlendMode::Lighten,
                ..Default::default()
            };
            self.pix.fill_path(
                &p,
                &paint,
                FillRule::Winding,
                Transform::from_scale(self.scale, self.scale),
                None,
            );
        }
    }
}
fn slide_chains(c: &Chart) -> Vec<Vec<usize>> {
    use std::collections::{HashMap, HashSet, VecDeque};
    let mut indices: Vec<_> = c
        .longs
        .iter()
        .enumerate()
        .filter(|(_, n)| n.head.kind.starts_with('S'))
        .map(|(i, _)| i)
        .collect();
    indices.sort_by_key(|i| match c.longs[*i].head.kind.as_str() {
        "SLD" => 0,
        "SLC" => 1,
        "SXD" => 2,
        _ => 3,
    });
    let key = |t: f64, x: f64, w: f64, style: Option<SlideStyle>| {
        (t.to_bits(), x.to_bits(), w.to_bits(), style)
    };
    let mut begins: HashMap<_, VecDeque<usize>> = HashMap::new();
    let mut ends = HashSet::new();
    for &i in &indices {
        let n = &c.longs[i];
        begins
            .entry(key(
                n.head.tick,
                n.head.lane,
                n.head.width,
                n.head.slide_style,
            ))
            .or_default()
            .push_back(i);
        ends.insert(key(n.end_tick, n.end_lane, n.end_width, n.head.slide_style));
    }
    let mut heads: Vec<_> = indices
        .iter()
        .copied()
        .filter(|&i| {
            let n = &c.longs[i];
            !ends.contains(&key(
                n.head.tick,
                n.head.lane,
                n.head.width,
                n.head.slide_style,
            ))
        })
        .collect();
    for &i in &indices {
        let n = &c.longs[i];
        if n.head.kind.ends_with('D')
            && let Some(next) = begins.get(&key(
                n.end_tick,
                n.end_lane,
                n.end_width,
                n.head.slide_style,
            ))
        {
            for &j in next {
                if !heads.contains(&j) {
                    heads.push(j);
                }
            }
        }
    }
    let head_set: HashSet<_> = heads.iter().copied().collect();
    let mut chains = Vec::new();
    let mut assigned = vec![false; c.longs.len()];
    for head in heads {
        let mut chain = Vec::new();
        let mut current = Some(head);
        while let Some(i) = current {
            if assigned[i] {
                break;
            }
            assigned[i] = true;
            chain.push(i);
            let n = &c.longs[i];
            current = begins
                .get_mut(&key(
                    n.end_tick,
                    n.end_lane,
                    n.end_width,
                    n.head.slide_style,
                ))
                .and_then(VecDeque::pop_front);
            if current.is_some_and(|i| head_set.contains(&i)) {
                break;
            }
        }
        if !chain.is_empty() {
            chains.push(chain);
        }
    }
    // Degenerate zero-duration cycles have no graph head. Keep every record,
    // without following a cycle forever or painting a segment twice.
    for i in indices {
        if !assigned[i] {
            chains.push(vec![i]);
        }
    }
    chains.sort_by_key(|chain| *chain.iter().min().unwrap());
    chains
}
fn divisions(c: &Chart) -> Vec<(f64, String)> {
    let mut ticks: Vec<_> = c
        .notes
        .iter()
        .filter(|n| n.kind != "SLD_T")
        .map(|n| n.tick)
        .collect();
    ticks.sort_by(f64::total_cmp);
    ticks.dedup();
    let mut kept = Vec::new();
    for (i, &t) in ticks.iter().enumerate() {
        let mi = c
            .measures
            .partition_point(|m| m.tick <= t)
            .saturating_sub(1);
        if i > 0
            && t - ticks[i - 1] == 1.0
            && c.measures
                .partition_point(|m| m.tick <= ticks[i - 1])
                .saturating_sub(1)
                == mi
        {
            continue;
        }
        kept.push((t, mi));
    }
    kept.iter()
        .enumerate()
        .filter_map(|(i, &(t, mi))| {
            let next = kept.get(i + 1);
            let gap = match next {
                Some(&(next, nmi)) if nmi == mi => next - t,
                Some(_) => c.measures.get(mi)?.end_tick - t,
                None => c.resolution,
            };
            if gap <= 0.0 || gap.fract() != 0.0 || c.resolution.fract() != 0.0 {
                return None;
            }
            let (mut a, mut b) = (gap as u64, c.resolution as u64);
            while b != 0 {
                (a, b) = (b, a % b);
            }
            Some((
                c.seconds_at(t),
                format!("{}/{}", gap as u64 / a, c.resolution as u64 / a),
            ))
        })
        .collect()
}
fn air_color(k: &str, color: &str) -> Color {
    let a = if k == "ALD" { 255 } else { 153 };
    match color {
        "GRY" => rgba(156, 163, 175, a),
        "NON" => rgba(0, 0, 0, 0),
        "AQA" => rgba(0, 255, 255, a),
        "CYN" => rgba(0, 180, 180, a),
        "BLK" => rgba(0, 0, 0, a),
        "BLU" => rgba(0, 0, 255, a),
        "DGR" => rgba(8, 174, 226, a),
        "GRN" => rgba(0, 128, 0, a),
        "LIM" => rgba(50, 205, 50, a),
        "ORG" | "ORN" => rgba(255, 165, 0, a),
        "PNK" => rgba(255, 192, 203, a),
        "PPL" => rgba(128, 0, 128, a),
        "RED" => rgba(255, 0, 0, a),
        "VLT" => rgba(238, 130, 238, a),
        "YEL" => rgba(255, 255, 0, a),
        _ => {
            if k == "ALD" {
                rgba(236, 72, 153, 255)
            } else {
                rgba(22, 101, 52, 153)
            }
        }
    }
}
// Only HOLD and AIR paths are drawn individually. Ground SLIDE segments are
// joined below so rasterization never sees their internal horizontal edges.
fn long_path(
    v: &mut Canvas,
    n: &crate::chart::LongNote,
    x: f64,
    y: &impl Fn(f64) -> f64,
    top: f64,
    bottom: f64,
) {
    let air = n.head.kind.starts_with('A');
    let polygon = clip_y(
        vec![
            (x + n.head.lane * 10.0, y(n.head.time)),
            (x + (n.head.lane + n.head.width) * 10.0, y(n.head.time)),
            (x + (n.end_lane + n.end_width) * 10.0, y(n.end_time)),
            (x + n.end_lane * 10.0, y(n.end_time)),
        ],
        top,
        bottom,
    );
    if !air {
        v.blend = tiny_skia::BlendMode::Lighten;
        v.path(&polygon, rgba(253, 186, 116, 204), None, true);
        v.blend = tiny_skia::BlendMode::SourceOver;
    } else {
        if n.head.kind != "ALD" {
            v.path(&polygon, rgba(74, 222, 128, 13), None, true);
        }
        let middle = clip_y(
            vec![
                (
                    x + (n.head.lane + n.head.width / 2.0) * 10.0 - 3.5,
                    y(n.head.time),
                ),
                (
                    x + (n.head.lane + n.head.width / 2.0) * 10.0 + 3.5,
                    y(n.head.time),
                ),
                (
                    x + (n.end_lane + n.end_width / 2.0) * 10.0 + 3.5,
                    y(n.end_time),
                ),
                (
                    x + (n.end_lane + n.end_width / 2.0) * 10.0 - 3.5,
                    y(n.end_time),
                ),
            ],
            top,
            bottom,
        );
        v.path(&middle, air_color(&n.head.kind, &n.color), None, true);
        v.blend = tiny_skia::BlendMode::SourceOver;
    }
}

fn slide_color(unit: f64) -> tiny_skia::Color {
    let t = if unit < 0.15 {
        1.0 - unit / 0.15
    } else if unit > 0.85 {
        (unit - 0.85) / 0.15
    } else {
        0.0
    }
    .clamp(0.0, 1.0) as f32;
    tiny_skia::Color::from_rgba(
        253.0 / 255.0 * t,
        1.0 - 163.0 / 255.0 * t,
        1.0 - 10.0 / 255.0 * t,
        230.0 / 255.0,
    )
    .unwrap()
}

fn slide_path(
    v: &mut Canvas,
    c: &Chart,
    chain: &[usize],
    x: f64,
    y: &impl Fn(f64) -> f64,
    top: f64,
    bottom: f64,
) {
    let first = &c.longs[chain[0]];
    let last = &c.longs[*chain.last().unwrap()];
    let start = first.head.tick;
    let end = last.end_tick;
    if end <= start {
        return;
    }
    let style = first.head.slide_style.unwrap_or_default();
    let mut sections = vec![(first.head.time, first.head.lane, first.head.width)];
    sections.extend(chain.iter().map(|&i| {
        let n = &c.longs[i];
        (n.end_time, n.end_lane, n.end_width)
    }));
    // Removing redundant collinear samples also makes the outer edge stable
    // when Skia converts vertices to f32, especially after track clipping.
    let mut corners: Vec<(f64, f64, f64)> = Vec::new();
    for p in sections {
        while corners.len() >= 2 {
            let a = corners[corners.len() - 2];
            let b = corners[corners.len() - 1];
            if p.0 <= a.0 {
                break;
            }
            let u = (b.0 - a.0) / (p.0 - a.0);
            let linear = |start: f64, middle: f64, end: f64| {
                (middle - (start + (end - start) * u)).abs()
                    <= 32.0 * f64::EPSILON * start.abs().max(end.abs()).max(1.0)
            };
            if !linear(a.1, b.1, p.1) || !linear(a.2, b.2, p.2) {
                break;
            }
            corners.pop();
        }
        corners.push(p);
    }
    let outline = |center: bool| {
        let edge = |&(time, lane, width): &(f64, f64, f64), right: bool| {
            let xx = if center {
                x + (lane + width / 2.0) * 10.0 + if right { 3.5 } else { -3.5 }
            } else {
                x + (lane + if right { width } else { 0.0 }) * 10.0
            };
            (xx, y(time))
        };
        let points = corners
            .iter()
            .map(|p| edge(p, false))
            .chain(corners.iter().rev().map(|p| edge(p, true)))
            .collect();
        clip_y(points, top, bottom)
    };
    let body = outline(false);
    v.blend = tiny_skia::BlendMode::Lighten;
    match style {
        SlideStyle::Hold => v.path(&body, rgba(253, 186, 116, 204), None, true),
        SlideStyle::Green => v.path(&body, rgba(74, 222, 128, 153), None, true),
        _ => {
            // The gradient follows chart ticks over the whole connected route.
            // BPM changes are shader knots, not new polygons. Adding/removing
            // source subdivisions therefore cannot restart or quantize it.
            let fade_in = start + (end - start) * 0.15;
            let fade_out = start + (end - start) * 0.85;
            let mut ticks = vec![start, fade_in, fade_out, end];
            ticks.extend(
                c.tempos
                    .iter()
                    .map(|b| b.tick)
                    .filter(|&t| t > start && t < end && (t < fade_in || t > fade_out)),
            );
            ticks.sort_by(f64::total_cmp);
            ticks.dedup();
            let yb = y(first.head.time);
            let yt = y(last.end_time);
            if yb > yt {
                let stops = ticks
                    .iter()
                    .rev()
                    .map(|&tick| {
                        tiny_skia::GradientStop::new(
                            ((y(c.seconds_at(tick)) - yt) / (yb - yt)).clamp(0.0, 1.0) as f32,
                            slide_color((tick - start) / (end - start)),
                        )
                    })
                    .collect();
                v.gradient(&body, yb, yt, stops);
            }
        }
    }
    // NCL and legacy HLD omit the stripe; ordinary and GRN keep one
    // continuous stripe with the same bends and clipping as the body.
    if matches!(style, SlideStyle::Slide | SlideStyle::Green) {
        v.path(
            &outline(true),
            if style == SlideStyle::Green {
                rgba(134, 239, 172, 255)
            } else {
                rgba(0, 255, 255, 255)
            },
            None,
            true,
        );
    }
    v.blend = tiny_skia::BlendMode::SourceOver;
}
fn glyph(v: &mut Canvas, n: &crate::chart::Note, x: f64, yy: f64, top: f64, bottom: f64) {
    let xx = x + n.lane * 10.0 + 1.0;
    let ww = n.width * 10.0 - 1.0;
    let color = match n.kind.as_str() {
        _ if n.critical() => rgba(250, 204, 21, 255),
        "CHR" => rgba(250, 204, 21, 255),
        "TAP" => rgba(248, 113, 113, 255),
        "HLD_H" | "HLD_T" => rgba(251, 146, 60, 255),
        "SLD_H" | "SLD_T" => rgba(38, 93, 243, 255),
        "FLK" => rgba(147, 197, 253, 255),
        "MNE" => rgba(29, 78, 216, 255),
        _ => rgba(192, 132, 252, 255),
    };
    if matches!(
        n.kind.as_str(),
        "AIR" | "AUR" | "AUL" | "ADW" | "ADR" | "ADL" | "AHD_H" | "ASD_H" | "ASC_H"
    ) {
        let down = matches!(n.kind.as_str(), "ADW" | "ADR" | "ADL");
        let skew = match n.kind.as_str() {
            "AUR" | "ADL" => -0.7002075,
            "AUL" | "ADR" => 0.7002075,
            _ => 0.0,
        };
        let transform = |p: Vec<(f64, f64)>| {
            clip_y(
                p.into_iter()
                    .map(|(a, b)| (xx + a * ww + (b - 1.0) * 15.0 * skew, yy - 15.0 + b * 15.0))
                    .collect(),
                top,
                bottom,
            )
        };
        v.path(
            &transform(vec![(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]),
            if down {
                rgba(236, 72, 153, 51)
            } else {
                rgba(74, 222, 128, 51)
            },
            None,
            true,
        );
        let arrow = if down {
            vec![(0.2, 0.0), (0.8, 0.0), (0.8, 0.6), (0.5, 1.0), (0.2, 0.6)]
        } else {
            vec![(0.2, 1.0), (0.8, 1.0), (0.8, 0.4), (0.5, 0.0), (0.2, 0.4)]
        };
        v.path(
            &transform(arrow),
            if down {
                rgba(244, 114, 182, 255)
            } else {
                rgba(134, 239, 172, 255)
            },
            None,
            true,
        );
    } else {
        let h = if n.kind.starts_with('A') { 4.0 } else { 8.0 };
        v.rounded(xx, yy - h / 2.0 - 1.0, ww, h, 4.0, color, top, bottom);
        if matches!(n.kind.as_str(), "HLD_H" | "SLD_H") && yy >= top && yy < bottom {
            v.rounded(
                xx + 3.0,
                yy - 1.0,
                ww - 6.0,
                1.0,
                0.5,
                if n.critical() {
                    rgba(254, 240, 138, 255)
                } else if n.kind == "HLD_H" {
                    rgba(246, 195, 147, 255)
                } else {
                    rgba(98, 137, 244, 255)
                },
                top,
                bottom,
            );
        }
    }
}
fn scroll_color(v: f64) -> Color {
    let stops = [-10.0, -1.0, 0.0, 1.0, 3.0, 100.0, 500.0];
    let colors = [
        [255.0, 0.0, 242.0],
        [255.0, 130.0, 249.0],
        [0.0, 0.0, 255.0],
        [107.0, 114.0, 128.0],
        [255.0, 0.0, 0.0],
        [82.0, 1.0, 1.0],
        [0.0, 0.0, 0.0],
    ];
    let i = stops.partition_point(|x| *x <= v).saturating_sub(1).min(5);
    let r = ((v - stops[i]) / (stops[i + 1] - stops[i])).clamp(0.0, 1.0);
    let mut color = [0, 0, 0, 255];
    for (k, c) in color.iter_mut().enumerate().take(3) {
        let a: f64 = colors[i][k];
        let b: f64 = colors[i + 1][k];
        *c = (a.powf(2.2) * (1.0 - r) + b.powf(2.2) * r)
            .powf(1.0 / 2.2)
            .round() as u8;
    }
    color
}
#[allow(clippy::too_many_arguments)]
fn draw_judgements(
    v: &mut Canvas,
    windows: &[Window],
    options: &Options,
    x: f64,
    y: &impl Fn(f64) -> f64,
    top: f64,
    bottom: f64,
    start: f64,
    end: f64,
) {
    // Shared fills describe each displayed grade's union without assigning
    // input ownership; soft per-note bevels retain the individual shapes.
    let mut fills: [Vec<[f64; 4]>; 4] = std::array::from_fn(|_| Vec::new());
    let mut thin_attacks = Vec::new();
    let mut contours = Vec::new();
    for w in windows {
        if w.note.time + 0.11 < start || w.note.time - 0.11 > end {
            continue;
        }
        let range = w.note.physical_lanes();
        let (first, last) = (range.start, range.end);
        let mut all: Vec<_> = (first..last).map(|l| bands(w, l, options.easy)).collect();
        if options.early_attack_only {
            // Protection used the entire chart. Only the resulting display is
            // filtered; even a subpixel early ATTACK qualifies this whole note.
            if !all
                .iter()
                .flatten()
                .any(|b| b.grade == "ATTACK" && b.from < 0.0 && b.to > b.from)
            {
                continue;
            }
            for lane in &mut all {
                for band in lane.iter_mut() {
                    band.to = band.to.min(0.0);
                }
                lane.retain(|b| b.to > b.from);
            }
        }
        let mut i = 0;
        while i < all.len() {
            let mut j = i + 1;
            while j < all.len() && all[j] == all[i] {
                j += 1;
            }
            for band in &all[i] {
                let yt = y(w.note.time + band.to).max(top);
                let yb = y(w.note.time + band.from).min(bottom);
                if yb <= yt {
                    continue;
                }
                let xl = x + (first + i) as f64 * 10.0;
                let rect = [xl, yt, xl + (j - i) as f64 * 10.0, yb];
                // The raster scale is f32; allow its subpixel rounding at the
                // two-pixel boundary when deciding whether to boost a thin strip.
                if band.grade == "ATTACK" && (yb - yt) * v.scale as f64 <= 2.0 + 1e-6 {
                    thin_attacks.push(rect);
                } else {
                    let index = match band.grade {
                        "ATTACK" => 0,
                        "JUSTICE" => 1,
                        "TOUCH" => 2,
                        _ => 3,
                    };
                    fills[index].push(rect);
                }
            }
            i = j;
        }
        let bounds: Vec<_> = all
            .iter()
            .map(|bs| {
                bs.first()
                    .zip(bs.last())
                    .map(|(a, b)| (y(w.note.time + b.to), y(w.note.time + a.from)))
            })
            .collect();
        contours.push((first, bounds));
    }
    for (rects, name) in fills.iter().zip(["ATTACK", "JUSTICE", "TOUCH", "JC"]) {
        v.union_rects(rects, grade(name));
    }
    if contours.is_empty() {
        return;
    }
    let mut relief = Relief::new(v, x, x + 160.0, top, bottom);
    for (first, bounds) in contours {
        // Merge horizontal runs so lane boundaries do not produce raster seams.
        for side in 0..2 {
            let mut i = 0;
            while i < bounds.len() {
                let Some((yt, yb)) = bounds[i] else {
                    i += 1;
                    continue;
                };
                let edge = if side == 0 { yt } else { yb };
                let mut depth = (yb - yt) / 2.0;
                let mut j = i + 1;
                while let Some(Some((nt, nb))) = bounds.get(j) {
                    if (if side == 0 { *nt } else { *nb }) != edge {
                        break;
                    }
                    depth = depth.min((nb - nt) / 2.0);
                    j += 1;
                }
                relief.edge(
                    (x + (first + i) as f64 * 10.0, edge),
                    (x + (first + j) as f64 * 10.0, edge),
                    (0.0, if side == 0 { 1.0 } else { -1.0 }),
                    depth,
                );
                i = j;
            }
        }
        for (i, bound) in bounds.iter().enumerate() {
            let Some((yt, yb)) = *bound else {
                continue;
            };
            if yb <= yt {
                continue;
            }
            for (neighbor, edge_x, normal) in [
                (
                    i.checked_sub(1).and_then(|k| bounds[k]),
                    x + (first + i) as f64 * 10.0,
                    1.0,
                ),
                (
                    bounds.get(i + 1).copied().flatten(),
                    x + (first + i + 1) as f64 * 10.0,
                    -1.0,
                ),
            ] {
                // Only exposed sides: preserve EXT's steps without 16 lane seams.
                let spans = if let Some((nt, nb)) = neighbor {
                    [(yt, yb.min(nt)), (yt.max(nb), yb)]
                } else {
                    [(yt, yb), (0.0, 0.0)]
                };
                for (a, b) in spans {
                    if b > a {
                        relief.edge((edge_x, a), (edge_x, b), (normal, 0.0), 5.0);
                    }
                }
            }
        }
    }
    relief.paint(v);
    // Preserve even subpixel ATTACK strips after all shading.
    v.union_rects(&thin_attacks, rgba(57, 255, 136, 255));
}

// Presentation rule: HOLD head bands stop at the tail. Apply this after pair
// protection so a short hold cannot enlarge a neighboring note's window.
// The numerical judgement API and inspect retain the EXE's internal windows.
fn cap_hold_windows(c: &Chart, windows: &mut [Window]) {
    use std::collections::HashMap;
    let key =
        |ext, n: &crate::chart::Note| (ext, n.tick.to_bits(), n.lane.to_bits(), n.width.to_bits());
    let mut ends: HashMap<_, f64> = HashMap::new();
    for n in &c.longs {
        let ext = match n.head.kind.as_str() {
            "HLD" => false,
            "HXD" => true,
            _ => continue,
        };
        // Coincident heads are deduplicated by the parser; retain the union
        // of their displayed windows when their hold durations differ.
        ends.entry(key(ext, &n.head))
            .and_modify(|end| *end = end.max(n.end_time))
            .or_insert(n.end_time);
    }
    for w in windows {
        if matches!(w.note.kind.as_str(), "HLD_H" | "CHR")
            && let Some(end) = ends.get(&key(w.note.kind == "CHR", &w.note))
        {
            let late = -(end - w.note.time).max(0.0);
            for lane in &mut w.late {
                *lane = lane.max(late);
            }
            w.miss = w.miss.max(late);
        }
    }
}

/// The view uses short, bottom-aligned columns. Only visible runs are
/// rasterized. This keeps long medleys independent of canvas size limits.
pub struct Preview {
    pub chart: Chart,
    layout: crate::layout::Layout,
    height: f64,
}

impl Preview {
    const ZOOM: f64 = 0.64;
    pub fn new(chart: Chart) -> Result<Self> {
        let layout = crate::layout::wrapped(&chart, Self::ZOOM, 1400.0);
        let height = track_height(&layout).ceil() + 32.0;
        if !height.is_finite() || height > 8192.0 || layout.ranges.is_empty() {
            return Err("Unsupported column height".into());
        }
        Ok(Self {
            chart,
            layout,
            height,
        })
    }
    pub fn height(&self) -> f64 {
        self.height
    }
    pub fn width(&self) -> f64 {
        STRIDE
    }
    /// Times before the 50 px overlap is added, for accurate measure navigation.
    pub fn starts(&self) -> impl Iterator<Item = f64> + '_ {
        let overlap = 50.0 * Self::ZOOM / self.layout.pps;
        self.layout
            .ranges
            .iter()
            .map(move |(start, _)| start + overlap)
    }
    pub fn strip(&self, range: std::ops::Range<usize>, options: &Options) -> Result<Vec<u8>> {
        validate(&self.chart, options)?;
        if range.is_empty() || range.len() > 6 || range.end > self.layout.ranges.len() {
            return Err("Columns outside chart".into());
        }
        let width = STRIDE * range.len() as f64;
        let layout = crate::layout::Layout {
            pps: self.layout.pps,
            ranges: self.layout.ranges[range].to_vec(),
        };
        draw(&self.chart, options, &layout, width, self.height, false)
    }
}

pub fn render(c: &Chart, o: &Options) -> Result<Vec<u8>> {
    let (layout, w, h) = sheet(c, o)?;
    draw(c, o, &layout, w, h, true)
}

fn draw(
    c: &Chart,
    o: &Options,
    layout: &crate::layout::Layout,
    w: f64,
    h: f64,
    page: bool,
) -> Result<Vec<u8>> {
    static FONT: std::sync::OnceLock<Result<fontdue::Font>> = std::sync::OnceLock::new();
    let d = fit(layout, w, h);
    let scale = d.pixels_per_second / layout.pps;
    let pps = layout.pps;
    let bottom = h - if page { FOOT + 44.0 } else { 16.0 };
    let mut notes = c.notes.clone();
    mark_critical_notes(&mut notes);
    let mut v = Canvas {
        pix: Pixmap::new(d.width, d.height).ok_or("Image allocation failed")?,
        scale: scale as f32,
        font: FONT
            .get_or_init(|| {
                fontdue::Font::from_bytes(
                    include_bytes!("../assets/DejaVuSans.ttf") as &[u8],
                    fontdue::FontSettings::default(),
                )
                .map_err(|_| "Font load failed".to_owned())
            })
            .as_ref()
            .map_err(Clone::clone)?,
        blend: tiny_skia::BlendMode::SourceOver,
        clip_x: None,
    };
    v.pix.fill(tiny_skia::Color::from_rgba8(107, 114, 128, 255));
    let windows = if o.shows_judgements() {
        let mut windows = protect_with_resolution(&notes, o.easy, c.resolution);
        cap_hold_windows(c, &mut windows);
        windows
    } else {
        Vec::new()
    };
    let slides = slide_chains(c);
    let divs = if o.divisions {
        divisions(c)
    } else {
        Vec::new()
    };
    for (col, &(start, end)) in layout.ranges.iter().enumerate() {
        v.clip_x = None;
        let x = (if page { 68.0 } else { 44.0 }) + col as f64 * STRIDE;
        let top = bottom - (end - start) * pps;
        let y = |t: f64| bottom - (t - start) * pps;
        v.rect(x, top, 160.0, bottom - top, rgba(55, 65, 81, 255));
        for b in &c.beats {
            if b.time >= start && b.time < end {
                let yy = y(b.time);
                if b.major {
                    v.rect(x - 40.0, yy - 2.0, 200.0, 2.0, rgba(22, 163, 74, 204));
                    v.text(
                        x - 40.0,
                        yy - 6.0,
                        16.0,
                        &format!("#{}", b.measure),
                        rgba(74, 222, 128, 255),
                    );
                } else {
                    v.rect(x - 10.0, yy - 2.0, 10.0, 2.0, rgba(255, 255, 255, 102));
                    v.rect(x, yy, 160.0, 2.0, rgba(75, 85, 99, 102));
                }
            }
        }
        for b in &c.tempos {
            if b.time >= start && b.time < end {
                let yy = y(b.time);
                v.rect(x - 40.0, yy - 2.0, 40.0, 2.0, rgba(75, 85, 99, 255));
                v.text(
                    x - 39.0,
                    yy + 18.0,
                    16.0,
                    &format!("{}", b.bpm),
                    rgba(209, 213, 219, 255),
                );
            }
        }
        for (t, label) in &divs {
            if *t >= start && *t < end {
                let yy = y(*t);
                v.rect(x + 160.0, yy - 2.0, 4.0, 2.0, rgba(255, 255, 255, 255));
                v.text(x + 168.0, yy + 1.0, 16.0, label, rgba(255, 255, 255, 255));
            }
        }
        for sv in &c.scrolls {
            if sv.time < end && sv.end_time > start {
                let yt = y(sv.end_time).max(top);
                let yb = y(sv.time).min(bottom);
                let mut color = scroll_color(sv.velocity);
                if sv.global {
                    v.rect(x - 4.0, yt, 4.0, yb - yt, color);
                    v.text(
                        x - 37.0,
                        (yt + yb) / 2.0 + 5.0,
                        14.0,
                        &format!("{:.2}x", sv.velocity),
                        rgba(156, 163, 175, 255),
                    );
                } else {
                    color[3] = 26;
                    v.clip_x = Some((x, x + 160.0));
                    v.blend = tiny_skia::BlendMode::Screen;
                    v.rect(x + sv.lane * 10.0, yt, sv.width * 10.0, yb - yt, color);
                    v.blend = tiny_skia::BlendMode::SourceOver;
                    v.clip_x = None;
                }
            }
        }
        // DCM shares SFL's time/duration/value fields but is an independent
        // game list. Give it a separate right-hand marker, leaving the global
        // and regional program annotations visible when both occur together.
        let mut last_dcm_label: Option<f64> = None;
        for sv in &c.distance_scrolls {
            if sv.time < end && sv.end_time > start {
                let yt = y(sv.end_time).max(top);
                let yb = y(sv.time).min(bottom);
                let middle = (yt + yb) / 2.0;
                v.rect(
                    x + 160.0,
                    yt,
                    3.0,
                    (yb - yt).max(1.0),
                    scroll_color(sv.velocity),
                );
                if last_dcm_label.is_none_or(|last| (last - middle).abs() >= 14.0) {
                    let label = if sv.velocity != 0.0
                        && (sv.velocity.abs() < 0.01 || sv.velocity.abs() >= 1000.0)
                    {
                        format!("{:.1e}x", sv.velocity)
                    } else {
                        format!("{:.2}x", sv.velocity)
                    };
                    let color = rgba(209, 213, 219, 255);
                    v.text(x + 165.0, middle + 4.0, 10.0, &label, color);
                    last_dcm_label = Some(middle);
                }
            }
        }
        v.clip_x = Some((x, x + 160.0));
        for layer in 2..=5 {
            for n in &c.longs {
                let hold = matches!(n.head.kind.as_str(), "HLD" | "HXD");
                if n.end_time >= start && n.head.time < end && layer == 2 && hold {
                    long_path(&mut v, n, x, &y, top, bottom);
                }
            }
            if layer == 4 {
                for chain in &slides {
                    let first = &c.longs[chain[0]];
                    let last = &c.longs[*chain.last().unwrap()];
                    if last.end_time >= start && first.head.time < end {
                        slide_path(&mut v, c, chain, x, &y, top, bottom);
                    }
                }
            }
            if !o.shows_judgements() {
                for n in &notes {
                    if n.time >= start
                        && n.time < end
                        && ((layer == 3 && n.kind == "HLD_T")
                            || (layer == 5 && matches!(n.kind.as_str(), "SLD_H" | "SLD_T")))
                    {
                        glyph(&mut v, n, x, y(n.time), top, bottom);
                    }
                }
            }
        }
        draw_judgements(&mut v, &windows, o, x, &y, top, bottom, start, end);

        for n in &notes {
            if n.time >= start
                && n.time < end
                && !n.kind.starts_with('A')
                && (o.shows_judgements() || !matches!(n.kind.as_str(), "HLD_T" | "SLD_H" | "SLD_T"))
            {
                glyph(&mut v, n, x, y(n.time), top, bottom);
            }
        }
        for n in &c.longs {
            if n.end_time >= start && n.head.time < end && n.head.kind.starts_with('A') {
                long_path(&mut v, n, x, &y, top, bottom);
            }
        }
        for n in &notes {
            if n.time >= start && n.time < end && n.kind.starts_with('A') {
                glyph(&mut v, n, x, y(n.time), top, bottom);
            }
        }
    }
    v.clip_x = None;
    if page {
        v.rect(0.0, h - FOOT, w, FOOT, rgba(32, 43, 60, 255));
        v.text(
            12.0,
            h - 9.0,
            12.0,
            "github.com/watagashi-uni/chuni-chart-rs | Origin: github.com/QingQiz/MarisaBot",
            rgba(212, 225, 238, 255),
        );
    }
    let mut out = Bounded(Vec::new());
    if o.format == "png" {
        let mut enc = png::Encoder::new(&mut out, d.width, d.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().map_err(|_| "PNG header failed")?;
        writer
            .write_image_data(v.pix.data())
            .map_err(|_| "PNG encoding failed or output limit exceeded")?;
        writer.finish().map_err(|_| "PNG finish failed")?;
    } else {
        jpeg_encoder::Encoder::new(&mut out, 90)
            .encode(
                v.pix.data(),
                d.width as u16,
                d.height as u16,
                jpeg_encoder::ColorType::Rgba,
            )
            .map_err(|_| "JPEG encoding failed or output limit exceeded")?;
    }
    Ok(out.0)
}
