//! The page of a new tab. The light behind the toolbar goes on there, so its
//! colors come from the same place.

use browser_glass::{Rgb, Tint, Wash};
use std::fmt::Write;

/// Where the page begins, below the toolbar with the tabs and without them.
const TOP: [i32; 2] = [88, 48];
/// The light of the wash is even below this.
const END: i32 = 460;

/// `side`: with the tabs at the side.
pub fn html(private: bool, side: bool) -> String {
    let tint = if private { Tint::Private } else { Tint::Nebula };
    let class = match (private, side) {
        (false, false) => "",
        (false, true) => "side",
        (true, false) => "private",
        (true, true) => "private side",
    };
    include_str!("start.html")
        .replace("{class}", class)
        .replace("{compass}", include_str!("compass.svg").trim_end())
        .replace("/*dark*/", &colors(&Wash::new(tint, true)))
        .replace("/*light*/", &colors(&Wash::new(tint, false)))
        .replace("/*shape*/", &shape(&Wash::new(tint, true)))
}

fn hex(color: Rgb) -> String {
    format!("#{:06x}", color.argb() & 0xff_ffff)
}

/// The colors of the wash, with the color of the page's upper edge for both
/// places where that can be.
fn colors(wash: &Wash) -> String {
    let mut css = format!("--base:{};", hex(wash.base()));
    for (i, glow) in wash.glows().into_iter().enumerate() {
        let _ = write!(css, "--g{i}:{};", hex(glow));
    }
    for (name, top) in ["top", "side"].iter().zip(TOP) {
        let _ = write!(css, "--{name}:linear-gradient(");
        for y in (top..130).step_by(6) {
            let _ = write!(css, "{} {}px,", hex(wash.row(y as f32).0), y - top);
        }
        let _ = write!(css, "{} {}px);", hex(wash.base()), 130 - top);
    }
    css
}

/// How the glows fade: like a bell curve to the sides, and downward.
fn shape(wash: &Wash) -> String {
    let mut css = String::from("--bell:linear-gradient(90deg");
    for i in -14..=14 {
        let far = i as f32 / 4.0;
        let _ = write!(css, ",rgb(0 0 0/{:.4})", (-0.5 * far * far).exp());
    }
    css.push_str(");");
    let (share, more) = Wash::SPREAD;
    let _ = write!(css, "--s:calc(var(--w)*{share} + {more}px);");
    for (i, center) in Wash::CENTERS.iter().enumerate() {
        let _ = write!(css, "--c{i}:{center};");
        for (name, top) in ["top", "side"].iter().zip(TOP) {
            let _ = write!(css, "--{name}{i}:linear-gradient(");
            for y in (top..END).step_by(12) {
                let cover = wash.row(y as f32).1[i];
                let _ = write!(css, "rgb(0 0 0/{cover:.3}) {}px,", y - top);
            }
            let cover = wash.row(END as f32).1[i];
            let _ = write!(css, "rgb(0 0 0/{cover:.3}) {}px);", END - top);
        }
    }
    css
}
