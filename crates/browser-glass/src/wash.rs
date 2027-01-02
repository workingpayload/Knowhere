use crate::Rgb;

/// Where the light behind the glass gets its color from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tint {
    Nebula,
    Private,
    Site { hue: f32, chroma: f32 },
}

impl Tint {
    /// The strongest hue in an icon, from RGBA pixels that are not
    /// premultiplied. None if the icon is grey.
    pub fn of(pixels: &[u8]) -> Option<Self> {
        const BINS: usize = 24;
        let mut bins = [[0.0f32; 4]; BINS];
        let (mut seen, mut colored) = (0.0, 0.0);
        for pixel in pixels.chunks_exact(4) {
            let [r, g, b, a] = [0, 1, 2, 3].map(|i| f32::from(pixel[i]) / 255.0);
            let (high, low) = (r.max(g).max(b), r.min(g).min(b));
            let spread = high - low;
            seen += a;
            // Compression leaves a little color in grey icons.
            if spread < 0.08 {
                continue;
            }
            let hue = if high == r {
                (g - b) / spread
            } else if high == g {
                (b - r) / spread + 2.0
            } else {
                (r - g) / spread + 4.0
            };
            let weight = spread * a;
            colored += weight;
            let bin = (hue.rem_euclid(6.0) / 6.0 * BINS as f32) as usize % BINS;
            for (sum, part) in bins[bin].iter_mut().zip([r, g, b, 1.0]) {
                *sum += part * weight;
            }
        }
        if colored < seen * 0.04 || colored == 0.0 {
            return None;
        }
        // A hue can lie on the border of two bins, so each one counts with its
        // neighbors.
        let around = |i: usize| {
            [BINS - 1, 0, 1]
                .map(|step| bins[(i + step) % BINS])
                .iter()
                .fold([0.0; 4], |sum, bin| [0, 1, 2, 3].map(|k| sum[k] + bin[k]))
        };
        let best = (0..BINS)
            .map(around)
            .max_by(|a, b| a[3].total_cmp(&b[3]))
            .filter(|sum| sum[3] > 0.0)?;
        let (chroma, hue) =
            Rgb([best[0] / best[3], best[1] / best[3], best[2] / best[3]]).chroma_and_hue();
        Some(Self::Site {
            hue: hue.round(),
            chroma: chroma.clamp(0.05, 0.13),
        })
    }
}

/// The color of a hue with this contrast to white. OKLCH alone would make some
/// hues brighter than others, and texts on them harder to read.
fn glow(contrast: f32, chroma: f32, hue: f32) -> Rgb {
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..12 {
        let middle = (low + high) / 2.0;
        if Rgb::oklch(middle, chroma, hue).contrast(Rgb::WHITE) > contrast {
            low = middle;
        } else {
            high = middle;
        }
    }
    Rgb::oklch(low, chroma, hue)
}

/// The light behind the glass: a calm color at the top edge, so that the title
/// bar continues it, and three glows below.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wash {
    pub dark: bool,
    top: Rgb,
    base: Rgb,
    glow: [Rgb; 3],
}

impl Wash {
    pub fn new(tint: Tint, dark: bool) -> Self {
        // Hue and chroma of the three glows, then of the top and the base.
        let ([a, b, c], calm) = match tint {
            Tint::Nebula => ([(18.0, 0.115), (300.0, 0.12), (185.0, 0.075)], (300.0, 0.3)),
            Tint::Private => ([(312.0, 0.12), (288.0, 0.13), (335.0, 0.10)], (300.0, 0.45)),
            Tint::Site { hue, chroma } => (
                [
                    (hue - 32.0, chroma * 0.9),
                    (hue, chroma),
                    (hue + 38.0, chroma * 0.8),
                ],
                (hue, chroma * 3.5),
            ),
        };
        let (hue, depth) = calm;
        if dark {
            Self {
                dark,
                top: Rgb::oklch(0.235, 0.085 * depth, hue),
                base: Rgb::oklch(0.19, 0.05 * depth, hue),
                glow: [(a, 13.6), (b, 13.0), (c, 13.6)]
                    .map(|((hue, chroma), contrast)| glow(contrast, chroma, hue)),
            }
        } else {
            Self {
                dark,
                top: Rgb::oklch(0.935, 0.045 * depth, hue),
                base: Rgb::oklch(0.955, 0.022 * depth, hue),
                glow: [(a, 1.68), (b, 1.7), (c, 1.64)]
                    .map(|((hue, chroma), contrast)| glow(contrast, chroma * 0.8, hue)),
            }
        }
    }

    /// The same color everywhere.
    pub fn plain(color: Rgb, dark: bool) -> Self {
        Self {
            dark,
            top: color,
            base: color,
            glow: [color; 3],
        }
    }

    /// `share` of the other light, the rest of this one.
    pub fn mix(&self, other: &Self, share: f32) -> Self {
        Self {
            dark: other.dark,
            top: self.top.mix(other.top, share),
            base: self.base.mix(other.base, share),
            glow: std::array::from_fn(|i| self.glow[i].mix(other.glow[i], share)),
        }
    }

    /// The color of the title bar.
    pub fn top(&self) -> Rgb {
        self.top
    }

    /// The color far below the glows.
    pub fn base(&self) -> Rgb {
        self.base
    }

    /// The colors of the glows, from left to right.
    pub fn glows(&self) -> [Rgb; 3] {
        self.glow
    }

    /// So far below the top edge of the window: the color between the glows,
    /// and how much each glow covers of it at its center.
    pub fn row(&self, y: f32) -> (Rgb, [f32; 3]) {
        let glows = GLOWS.map(|(height, strength)| {
            strength * smooth(0.0, height, y) * (1.0 - 0.75 * smooth(height + 20.0, 460.0, y))
        });
        (self.top.mix(self.base, smooth(0.0, 130.0, y)), glows)
    }

    /// The centers of the glows as shares of the window's width.
    pub const CENTERS: [f32; 3] = [0.07, 0.52, 0.95];

    /// To the sides a glow fades like a bell curve. Its deviation is this share
    /// of the window's width and this many pixels more.
    pub const SPREAD: (f32, f32) = (0.17, 60.0);
}

/// A wash prepared for one picture: weights by column and by row, because each
/// glow is the product of both.
pub(crate) struct Field {
    margin: i32,
    glow: [Rgb; 3],
    columns: Vec<[f32; 3]>,
    rows: Vec<(Rgb, [f32; 3])>,
}

/// Where each glow is at its strongest, and how strong.
const GLOWS: [(f32, f32); 3] = [(62.0, 0.95), (84.0, 0.9), (58.0, 0.95)];

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Field {
    /// `origin` is the picture's place in a window of this width; everything is
    /// in device-independent pixels but the size.
    pub fn new(
        wash: &Wash,
        origin: (f32, f32),
        window: f32,
        size: (usize, usize),
        scale: f32,
    ) -> Self {
        // A lens looks this far beyond the picture.
        let margin = (40.0 * scale) as i32;
        let at = |i: i32, start: f32| start + (i as f32 + 0.5) / scale;
        let columns = (-margin..size.0 as i32 + margin)
            .map(|i| {
                let x = at(i, origin.0);
                let (share, more) = Wash::SPREAD;
                Wash::CENTERS.map(|center| {
                    let far = (x - center * window) / (window * share + more);
                    (-0.5 * far * far).exp()
                })
            })
            .collect();
        let rows = (-margin..size.1 as i32 + margin)
            .map(|j| wash.row(at(j, origin.1)))
            .collect();
        Self {
            margin,
            glow: wash.glow,
            columns,
            rows,
        }
    }

    pub fn at(&self, x: i32, y: i32) -> Rgb {
        let column =
            &self.columns[(x + self.margin).clamp(0, self.columns.len() as i32 - 1) as usize];
        let (mut color, row) =
            self.rows[(y + self.margin).clamp(0, self.rows.len() as i32 - 1) as usize];
        for i in 0..3 {
            color = color.mix(self.glow[i], column[i] * row[i]);
        }
        color
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon(parts: &[(u32, usize)]) -> Vec<u8> {
        parts
            .iter()
            .flat_map(|(argb, count)| {
                let [a, r, g, b] = argb.to_be_bytes();
                [r, g, b, a].repeat(*count)
            })
            .collect()
    }

    fn hue(parts: &[(u32, usize)]) -> Option<f32> {
        match Tint::of(&icon(parts))? {
            Tint::Site { hue, .. } => Some(hue),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_icon_gives_its_strongest_hue() {
        let near = |found: Option<f32>, wanted: f32| {
            let found = found.expect("a color");
            assert!((found - wanted).abs() < 4.0, "{found} instead of {wanted}");
        };
        // A red sign on white, with some blue.
        near(
            hue(&[(0xffffffff, 180), (0xffe02020, 60), (0xff2040e0, 16)]),
            27.0,
        );
        // Two shades to both sides of a bin's border are one hue.
        near(
            hue(&[(0xffff3e00, 40), (0xffff4200, 40), (0xff0090ff, 60)]),
            35.0,
        );
        // What is transparent does not count.
        near(hue(&[(0x05ff0000, 200), (0xff1fa060, 56)]), 157.0);
    }

    #[test]
    fn grey_and_empty_icons_have_no_hue() {
        assert_eq!(hue(&[(0xff000000, 128), (0xffffffff, 128)]), None);
        assert_eq!(hue(&[(0xff24292f, 200), (0xfff6f8fa, 56)]), None);
        assert_eq!(hue(&[(0x00ff0000, 256)]), None);
        assert_eq!(hue(&[]), None);
    }

    #[test]
    fn the_title_bar_continues_without_an_edge() {
        for dark in [true, false] {
            let wash = Wash::new(Tint::Nebula, dark);
            let field = Field::new(&wash, (0.0, 0.0), 1200.0, (1200, 90), 1.0);
            for x in (0..1200).step_by(50) {
                let color = field.at(x, 0);
                for (a, b) in color.0.iter().zip(wash.top().0) {
                    assert!((a - b).abs() < 0.006, "{x}: {color:?}");
                }
            }
        }
    }

    #[test]
    fn neighboring_pictures_continue_each_other() {
        let wash = Wash::new(Tint::Nebula, true);
        let whole = Field::new(&wash, (0.0, 0.0), 900.0, (1350, 132), 1.5);
        let lower = Field::new(&wash, (0.0, 40.0), 900.0, (1350, 72), 1.5);
        for x in [0, 333, 1349] {
            assert_eq!(whole.at(x, 60), lower.at(x, 0));
        }
    }
}
