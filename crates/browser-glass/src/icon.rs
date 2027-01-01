/// Line icons on a field of 24 by 24, drawn from their distance to a few lines
/// so that they are sharp at every size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Back,
    Forward,
    Reload,
    Close,
    Home,
    Shield,
    ShieldOff,
    Star,
    Starred,
    Lock,
    Warning,
    Globe,
    Search,
    Menu,
    Download,
    Plus,
    Up,
    Down,
}

type Line = Vec<[f32; 2]>;

/// Part of a circle, in degrees clockwise from the right.
fn arc(x: f32, y: f32, radius: f32, from: f32, to: f32) -> Line {
    let steps = ((to - from).abs() / 15.0).ceil();
    (0..=steps as i32)
        .map(|i| {
            let (sin, cos) = (from + (to - from) * i as f32 / steps)
                .to_radians()
                .sin_cos();
            [x + radius * cos, y + radius * sin]
        })
        .collect()
}

/// A cubic curve.
fn bend(points: [[f32; 2]; 4]) -> Line {
    (0..=8)
        .map(|i| {
            let t = i as f32 / 8.0;
            let u = 1.0 - t;
            let weights = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            [0, 1].map(|axis| (0..4).map(|k| weights[k] * points[k][axis]).sum())
        })
        .collect()
}

/// The right half and its mirror image as one closed line.
fn mirrored(right: Line) -> Line {
    let left: Line = right.iter().rev().map(|[x, y]| [24.0 - x, *y]).collect();
    [right, left].concat()
}

impl Icon {
    pub const ALL: [Self; 18] = [
        Self::Back,
        Self::Forward,
        Self::Reload,
        Self::Close,
        Self::Home,
        Self::Shield,
        Self::ShieldOff,
        Self::Star,
        Self::Starred,
        Self::Lock,
        Self::Warning,
        Self::Globe,
        Self::Search,
        Self::Menu,
        Self::Download,
        Self::Plus,
        Self::Up,
        Self::Down,
    ];

    fn lines(self) -> Vec<Line> {
        let shield = || {
            mirrored(
                [
                    bend([[12.0, 3.2], [14.0, 4.7], [16.4, 5.5], [18.9, 5.7]]),
                    bend([[18.9, 11.4], [18.9, 16.0], [15.8, 19.2], [12.0, 20.9]]),
                ]
                .concat(),
            )
        };
        let star = || {
            (0..=10)
                .map(|i| {
                    let radius = if i % 2 == 0 { 9.0 } else { 4.1 };
                    let (sin, cos) = (i as f32 * 36.0 - 90.0).to_radians().sin_cos();
                    [12.0 + radius * cos, 12.7 + radius * sin]
                })
                .collect()
        };
        match self {
            Self::Back => vec![
                vec![[19.2, 12.0], [5.0, 12.0]],
                vec![[11.3, 5.7], [5.0, 12.0], [11.3, 18.3]],
            ],
            Self::Forward => vec![
                vec![[4.8, 12.0], [19.0, 12.0]],
                vec![[12.7, 5.7], [19.0, 12.0], [12.7, 18.3]],
            ],
            Self::Reload => vec![
                arc(12.0, 12.2, 7.4, 12.0, 334.0),
                vec![[19.3, 4.2], [19.3, 9.0], [14.5, 9.0]],
            ],
            Self::Close => vec![
                vec![[6.2, 6.2], [17.8, 17.8]],
                vec![[17.8, 6.2], [6.2, 17.8]],
            ],
            Self::Home => vec![
                vec![[3.9, 11.4], [12.0, 4.3], [20.1, 11.4]],
                vec![[6.2, 9.6], [6.2, 19.5], [17.8, 19.5], [17.8, 9.6]],
                vec![[10.0, 19.3], [10.0, 14.4], [14.0, 14.4], [14.0, 19.3]],
            ],
            Self::Shield => vec![shield()],
            Self::ShieldOff => vec![shield(), vec![[4.4, 3.6], [19.6, 20.4]]],
            Self::Star | Self::Starred => vec![star()],
            Self::Lock => vec![
                [
                    arc(15.4, 13.0, 2.4, -90.0, 0.0),
                    arc(15.4, 17.4, 2.4, 0.0, 90.0),
                    arc(8.6, 17.4, 2.4, 90.0, 180.0),
                    arc(8.6, 13.0, 2.4, 180.0, 270.0),
                    vec![[15.4, 10.6]],
                ]
                .concat(),
                [
                    vec![[8.4, 10.6]],
                    arc(12.0, 7.8, 3.6, 180.0, 360.0),
                    vec![[15.6, 10.6]],
                ]
                .concat(),
            ],
            Self::Warning => vec![
                vec![[12.0, 4.2], [20.6, 19.0], [3.4, 19.0], [12.0, 4.2]],
                vec![[12.0, 9.8], [12.0, 13.4]],
                vec![[12.0, 16.2], [12.0, 16.25]],
            ],
            Self::Globe => vec![
                arc(12.0, 12.0, 8.2, 0.0, 360.0),
                arc(12.0, 12.0, 8.2, 0.0, 360.0)
                    .iter()
                    .map(|[x, y]| [12.0 + (x - 12.0) * 0.44, *y])
                    .collect(),
                vec![[3.8, 12.0], [20.2, 12.0]],
            ],
            Self::Search => vec![
                arc(10.7, 10.7, 6.1, 0.0, 360.0),
                vec![[15.2, 15.2], [19.8, 19.8]],
            ],
            Self::Menu => vec![
                vec![[4.8, 7.0], [19.2, 7.0]],
                vec![[4.8, 12.0], [19.2, 12.0]],
                vec![[4.8, 17.0], [19.2, 17.0]],
            ],
            Self::Download => vec![
                vec![[12.0, 4.2], [12.0, 15.0]],
                vec![[7.3, 10.5], [12.0, 15.2], [16.7, 10.5]],
                vec![[5.0, 19.6], [19.0, 19.6]],
            ],
            Self::Plus => vec![
                vec![[12.0, 5.2], [12.0, 18.8]],
                vec![[5.2, 12.0], [18.8, 12.0]],
            ],
            Self::Up => vec![vec![[6.4, 14.8], [12.0, 9.2], [17.6, 14.8]]],
            Self::Down => vec![vec![[6.4, 9.2], [12.0, 14.8], [17.6, 9.2]]],
        }
    }

    /// Calls `put` with every pixel that the icon touches and how much of it.
    /// `corner` and `side` are pixels.
    pub(crate) fn draw(
        self,
        corner: (f32, f32),
        side: f32,
        scale: f32,
        mut put: impl FnMut(usize, usize, f32),
    ) {
        let unit = side / 24.0;
        let lines: Vec<Line> = self
            .lines()
            .iter()
            .map(|line| {
                line.iter()
                    .map(|[x, y]| [corner.0 + x * unit, corner.1 + y * unit])
                    .collect()
            })
            .collect();
        // Small icons get thinner lines.
        let half = scale * (side / scale / 24.0 * 0.9 + 0.12).clamp(0.6, 0.95);
        for y in corner.1.max(0.0) as usize..(corner.1 + side).max(0.0) as usize {
            for x in corner.0.max(0.0) as usize..(corner.0 + side).max(0.0) as usize {
                let at = [x as f32 + 0.5, y as f32 + 0.5];
                let far = lines
                    .iter()
                    .flat_map(|line| line.windows(2))
                    .map(|ends| distance(at, ends[0], ends[1]))
                    .fold(f32::MAX, f32::min);
                let mut cover = (half - far + 0.5).clamp(0.0, 1.0);
                if self == Self::Starred && inside(at, &lines[0]) {
                    cover = 1.0;
                }
                if cover > 0.0 {
                    put(x, y, cover);
                }
            }
        }
    }
}

fn distance(at: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (line, from) = ([b[0] - a[0], b[1] - a[1]], [at[0] - a[0], at[1] - a[1]]);
    let length = (line[0] * line[0] + line[1] * line[1]).max(1e-6);
    let t = ((from[0] * line[0] + from[1] * line[1]) / length).clamp(0.0, 1.0);
    (from[0] - line[0] * t).hypot(from[1] - line[1] * t)
}

fn inside(at: [f32; 2], line: &Line) -> bool {
    line.windows(2)
        .filter(|ends| {
            let ([x0, y0], [x1, y1]) = (ends[0], ends[1]);
            (y0 > at[1]) != (y1 > at[1]) && at[0] < x0 + (x1 - x0) * (at[1] - y0) / (y1 - y0)
        })
        .count()
        % 2
        == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_fill_their_field_and_stay_inside() {
        for icon in Icon::ALL {
            for (side, scale) in [(14.0, 1.0), (30.0, 1.5), (48.0, 2.0)] {
                let mut touched = Vec::new();
                icon.draw((10.0, 10.0), side, scale, |x, y, cover| {
                    if cover > 0.5 {
                        touched.push((x, y));
                    }
                });
                let end = 10 + side as usize;
                assert!(
                    touched
                        .iter()
                        .all(|(x, y)| (11..end - 1).contains(x) && (11..end - 1).contains(y)),
                    "{icon:?} touches the border at {side}"
                );
                let width = |f: fn(&(usize, usize)) -> usize| {
                    let all: Vec<_> = touched.iter().map(f).collect();
                    all.iter().max().unwrap() - all.iter().min().unwrap() + 1
                };
                let largest = width(|p| p.0).max(width(|p| p.1));
                assert!(largest * 2 >= side as usize, "{icon:?} is too small");
            }
        }
    }
}
