/// A color in sRGB with channels from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb(pub [f32; 3]);

impl Rgb {
    pub const BLACK: Self = Self([0.0; 3]);
    pub const WHITE: Self = Self([1.0; 3]);

    /// From 0xRRGGBB; higher bits are ignored.
    pub const fn hex(value: u32) -> Self {
        Self([
            ((value >> 16) & 255) as f32 / 255.0,
            ((value >> 8) & 255) as f32 / 255.0,
            (value & 255) as f32 / 255.0,
        ])
    }

    /// To 0xAARRGGBB without transparency.
    pub fn argb(self) -> u32 {
        let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u32;
        self.0.iter().fold(0xff, |sum, c| sum << 8 | byte(*c))
    }

    /// `share` of the other color, the rest of this one.
    pub fn mix(self, other: Self, share: f32) -> Self {
        Self(std::array::from_fn(|i| {
            self.0[i] + (other.0[i] - self.0[i]) * share
        }))
    }

    /// From OKLCH, in which colors of the same lightness look equally light in
    /// every hue. A chroma that sRGB does not have at that hue is lowered.
    pub fn oklch(lightness: f32, chroma: f32, hue: f32) -> Self {
        let (sin, cos) = hue.to_radians().sin_cos();
        let linear = |c: f32| {
            let (a, b) = (c * cos, c * sin);
            let l = (lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
            let m = (lightness - 0.105_561_35 * a - 0.063_854_17 * b).powi(3);
            let s = (lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
            [
                4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_93 * s,
                -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
                -0.004_196_086 * l - 0.703_418_6 * m + 1.707_614_7 * s,
            ]
        };
        let mut color = linear(0.0);
        for step in (0..=20).rev() {
            color = linear(chroma * step as f32 / 20.0);
            if color.iter().all(|c| (-0.0005..=1.0005).contains(c)) {
                break;
            }
        }
        Self(color.map(|c| {
            let c = c.clamp(0.0, 1.0);
            if c <= 0.003_130_8 {
                c * 12.92
            } else {
                1.055 * c.powf(1.0 / 2.4) - 0.055
            }
        }))
    }

    /// Chroma and hue in degrees of OKLCH.
    pub fn chroma_and_hue(self) -> (f32, f32) {
        let [r, g, b] = self.linear();
        let l = (0.412_221_47 * r + 0.536_332_54 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        let a = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
        let b = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
        (a.hypot(b), b.atan2(a).to_degrees().rem_euclid(360.0))
    }

    fn linear(self) -> [f32; 3] {
        self.0.map(|c| {
            if c <= 0.040_45 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        })
    }

    /// Contrast of a text in one color on the other, from 1 to 21 as in WCAG.
    pub fn contrast(self, other: Self) -> f32 {
        let light = |c: Self| {
            let [r, g, b] = c.linear();
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        };
        let (a, b) = (light(self), light(other));
        a.max(b) / a.min(b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_survive_the_way_through_oklch() {
        assert_eq!(Rgb::hex(0x12ab34).argb(), 0xff12ab34);
        assert!((Rgb::WHITE.contrast(Rgb::BLACK) - 21.0).abs() < 0.01);
        // Known values: sRGB red is oklch(0.628 0.258 29.2).
        let (chroma, hue) = Rgb::hex(0xff0000).chroma_and_hue();
        assert!((chroma - 0.258).abs() < 0.001 && (hue - 29.2).abs() < 0.1);
        assert_eq!(Rgb::oklch(0.628, 0.2576, 29.23).argb(), 0xffff0000);
        for hue in (0..360).step_by(15) {
            let color = Rgb::oklch(0.5, 0.08, hue as f32);
            let (chroma, found) = color.chroma_and_hue();
            assert!((chroma - 0.08).abs() < 0.001, "{hue}: {chroma}");
            let apart = (found - hue as f32 + 180.0).rem_euclid(360.0) - 180.0;
            assert!(apart.abs() < 0.5, "{hue}: {found}");
        }
        // Too much chroma keeps the hue and gives a color that exists.
        let (_, hue) = Rgb::oklch(0.36, 0.3, 180.0).chroma_and_hue();
        assert!((hue - 180.0).abs() < 1.0);
    }
}
