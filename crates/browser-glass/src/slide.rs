use crate::{Area, Rgb};
use std::f32::consts::TAU;

/// Seconds in which an edge nearly arrives. The one in front is faster, so the
/// shape becomes longer on its way, like a drop.
const FRONT: f32 = 0.26;
const REAR: f32 = 0.36;
/// The same for the color.
const COLOR: f32 = 0.3;
/// After a pause, such as the start of a page, it goes on from where it was
/// instead of appearing further on.
const LONGEST_STEP: f32 = 0.032;

/// Comes to rest without going too far, and keeps its speed when the target
/// changes.
#[derive(Clone, Copy, Debug)]
struct Spring {
    at: f32,
    speed: f32,
}

impl Spring {
    fn step(&mut self, to: f32, response: f32, time: f32) {
        let pull = TAU / response;
        let off = self.at - to;
        let push = self.speed + pull * off;
        let rest = (-pull * time).exp();
        self.at = to + (off + push * time) * rest;
        self.speed = (self.speed - pull * push * time) * rest;
    }

    fn is_near(&self, to: f32) -> bool {
        (self.at - to).abs() < 0.3 && self.speed.abs() < 10.0
    }
}

/// A shape on its way to another place, size and color.
#[derive(Clone, Copy, Debug)]
pub struct Slide {
    /// Left and right, then top and bottom.
    edges: [[Spring; 2]; 2],
    fill: (Rgb, f32),
}

fn edges(area: Area) -> [[f32; 2]; 2] {
    [[area.x, area.x + area.w], [area.y, area.y + area.h]]
}

/// A color counts as much as it covers. Otherwise a strong blue would flash on
/// its way to a faint white.
fn blend(from: (Rgb, f32), to: (Rgb, f32), share: f32) -> (Rgb, f32) {
    let cover = from.1 + (to.1 - from.1) * share;
    let part = if cover > 0.0 {
        to.1 * share / cover
    } else {
        share
    };
    (from.0.mix(to.0, part), cover)
}

impl Slide {
    /// At rest.
    pub fn new(area: Area, fill: (Rgb, f32)) -> Self {
        let edges = edges(area).map(|pair| pair.map(|at| Spring { at, speed: 0.0 }));
        Self { edges, fill }
    }

    /// Goes on for some seconds. False once it has arrived.
    pub fn step(&mut self, to: Area, fill: (Rgb, f32), time: f32) -> bool {
        let time = time.clamp(0.0, LONGEST_STEP);
        let mut near = true;
        for (pair, to) in self.edges.iter_mut().zip(edges(to)) {
            let forward = to[0] + to[1] > pair[0].at + pair[1].at;
            let responses = if forward {
                [REAR, FRONT]
            } else {
                [FRONT, REAR]
            };
            for ((spring, to), response) in pair.iter_mut().zip(to).zip(responses) {
                spring.step(to, response, time);
                near &= spring.is_near(to);
            }
        }
        if near {
            *self = Self::new(to, fill);
            return false;
        }
        let share = 1.0 - (-TAU / COLOR * time).exp();
        self.fill = blend(self.fill, fill, share);
        true
    }

    pub fn area(&self) -> Area {
        let [[left, right], [top, bottom]] = self.edges.map(|pair| pair.map(|edge| edge.at));
        Area::new(left, top, (right - left).max(0.0), (bottom - top).max(0.0))
    }

    /// Flat color and how much it covers.
    pub fn fill(&self) -> (Rgb, f32) {
        self.fill
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: Area = Area::new(10.0, 5.0, 200.0, 30.0);
    const LAST: Area = Area::new(610.0, 5.0, 120.0, 30.0);
    const FILL: (Rgb, f32) = (Rgb::WHITE, 0.2);
    const FRAME: f32 = 0.016;

    #[test]
    fn it_stretches_on_its_way_and_stops_at_its_place() {
        for (from, to) in [(FIRST, LAST), (LAST, FIRST)] {
            let mut slide = Slide::new(from, FILL);
            let (mut steps, mut longest) = (0, 0.0f32);
            let (low, high) = (from.x.min(to.x), from.with(to).w);
            while slide.step(to, FILL, FRAME) {
                steps += 1;
                let area = slide.area();
                assert!(area.x >= low && area.x + area.w <= low + high, "{area:?}");
                assert_eq!((area.y, area.h), (from.y, from.h));
                longest = longest.max(area.w);
            }
            assert_eq!(slide.area(), to);
            assert!(longest > 240.0, "{longest}");
            assert!((20..45).contains(&steps), "{steps}");
        }
    }

    #[test]
    fn another_target_changes_neither_place_nor_speed_at_once() {
        let mut slide = Slide::new(FIRST, FILL);
        for _ in 0..6 {
            slide.step(LAST, FILL, FRAME);
        }
        let before = slide.area();
        let (place, mut next) = (before.x, slide);
        next.step(LAST, FILL, 0.001);
        slide.step(FIRST, FILL, 0.001);
        let (on, back) = (next.area().x - place, slide.area().x - place);
        assert!(
            on > 0.5 && back > 0.5 && (on - back).abs() < 0.5,
            "{on} {back}"
        );
        while slide.step(FIRST, FILL, FRAME) {
            assert!(slide.area().w > 0.0);
        }
        assert_eq!(slide.area(), FIRST);
    }

    #[test]
    fn a_strong_color_fades_without_a_flash() {
        let (blue, faint) = ((Rgb([0.1, 0.3, 0.6]), 0.9), (Rgb::WHITE, 0.1));
        let seen = |(color, cover): (Rgb, f32)| Rgb::BLACK.mix(color, cover).0[2];
        let mut before = seen(blue);
        for step in 1..=10 {
            let now = seen(blend(blue, faint, step as f32 / 10.0));
            assert!(now < before, "{step}: {now} after {before}");
            before = now;
        }
    }

    #[test]
    fn a_long_pause_does_not_skip_the_way() {
        let mut slide = Slide::new(FIRST, FILL);
        assert!(slide.step(LAST, FILL, 3.0));
        assert!(slide.area().x < 200.0);
    }
}
