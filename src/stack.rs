//! Live stacking: each new picture is turned and moved so its stars sit
//! on the first picture's stars, then added in. The noise falls with
//! every picture, and the faint parts of a galaxy come out of it.
//!
//! The stack keeps a sum and a count for every point, so the edges a
//! drifting mount leaves are the mean of the pictures that cover them.

use crate::camera::Frame;

/// Two stars this close, in grid pixels, are taken as the same star.
const NEAR: f64 = 2.5;
/// A picture is added only when this many of its stars find their place,
/// and a third of them: three can fall into place by chance.
const MIN_MATCH: usize = 4;
/// The brightest stars used to line pictures up.
const BRIGHTEST: usize = 25;

/// A turn and a move, from a point of the first picture to the same
/// point in a new one: x' = c·x − s·y + dx, y' = s·x + c·y + dy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    pub c: f64,
    pub s: f64,
    pub dx: f64,
    pub dy: f64,
}

impl Move {
    fn at(&self, (x, y): (f64, f64)) -> (f64, f64) {
        (self.c * x - self.s * y + self.dx, self.s * x + self.c * y + self.dy)
    }

    /// The turn in degrees.
    #[cfg(test)]
    pub fn angle(&self) -> f64 {
        self.s.atan2(self.c).to_degrees()
    }
}

/// The turn and move that takes the points `a` onto the points `b`
/// best, pair by pair (least squares).
fn fit(pairs: &[((f64, f64), (f64, f64))]) -> Move {
    let n = pairs.len() as f64;
    let (ax, ay) = pairs.iter().fold((0.0, 0.0), |(x, y), (a, _)| (x + a.0, y + a.1));
    let (bx, by) = pairs.iter().fold((0.0, 0.0), |(x, y), (_, b)| (x + b.0, y + b.1));
    let (ax, ay, bx, by) = (ax / n, ay / n, bx / n, by / n);
    let (mut dot, mut cross) = (0.0, 0.0);
    for (a, b) in pairs {
        let (px, py, qx, qy) = (a.0 - ax, a.1 - ay, b.0 - bx, b.1 - by);
        dot += px * qx + py * qy;
        cross += px * qy - py * qx;
    }
    let t = cross.atan2(dot);
    let (c, s) = (t.cos(), t.sin());
    Move { c, s, dx: bx - (c * ax - s * ay), dy: by - (s * ax + c * ay) }
}

/// Each star of `a` with the nearest star of `b` it lands on, under `m`.
fn pairs(a: &[(f64, f64)], b: &[(f64, f64)], m: &Move) -> Vec<((f64, f64), (f64, f64))> {
    a.iter()
        .filter_map(|&p| {
            let q = m.at(p);
            let d = |r: &(f64, f64)| (r.0 - q.0).powi(2) + (r.1 - q.1).powi(2);
            let best = b.iter().min_by(|r, s| d(r).total_cmp(&d(s)))?;
            (d(best) <= NEAR * NEAR).then_some((p, *best))
        })
        .collect()
}

/// Find how a new picture's stars `b` sit against the first picture's
/// stars `a`: any turn and any move. Every pair of stars in one picture
/// is tried against every pair the same distance apart in the other;
/// the turn and move that put the most stars in place wins, and is then
/// fitted on all of them.
pub fn align(a: &[(f64, f64)], b: &[(f64, f64)]) -> Option<(Move, usize)> {
    let a = &a[..a.len().min(BRIGHTEST)];
    let b = &b[..b.len().min(BRIGHTEST)];
    let dist = |p: (f64, f64), q: (f64, f64)| ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sqrt();
    let mut best: Option<(Move, usize)> = None;
    for i in 0..a.len() {
        for j in i + 1..a.len() {
            let da = dist(a[i], a[j]);
            if da < 4.0 * NEAR {
                continue;
            }
            for k in 0..b.len() {
                for l in 0..b.len() {
                    if k == l || (dist(b[k], b[l]) - da).abs() > NEAR {
                        continue;
                    }
                    let m = fit(&[(a[i], b[k]), (a[j], b[l])]);
                    let n = pairs(a, b, &m).len();
                    if best.is_none_or(|(_, top)| n > top) {
                        best = Some((m, n));
                    }
                }
            }
        }
    }
    let need = MIN_MATCH.max(a.len().min(b.len()) / 3);
    let (mut m, mut n) = best.filter(|(_, n)| *n >= need)?;
    // Fit on every star in place, twice: the second fit may bring in a
    // star at the edge that the first missed.
    for _ in 0..2 {
        let p = pairs(a, b, &m);
        if p.len() < n {
            break;
        }
        n = p.len();
        m = fit(&p);
    }
    Some((m, n))
}

/// A stack of pictures from one camera.
pub struct Stack {
    w: usize,
    h: usize,
    colours: usize,
    /// Each colour's sum, row by row, one plane after the other.
    sum: Vec<f32>,
    /// How many pictures were added at each point.
    n: Vec<u16>,
    /// The first picture's stars, which the others are lined up on.
    stars: Vec<(f64, f64)>,
    pub added: usize,
    pub left_out: usize,
    pub seconds: f64,
    date: Option<String>,
    /// The turn and move of the last picture added.
    pub last: Option<Move>,
}

impl Stack {
    pub fn new() -> Stack {
        Stack { w: 0, h: 0, colours: 0, sum: Vec::new(), n: Vec::new(), stars: Vec::new(), added: 0, left_out: 0, seconds: 0.0, date: None, last: None }
    }

    /// Line a picture up on the first one and add it. `secs` is its
    /// exposure, for the total.
    pub fn add(&mut self, f: &Frame, secs: f64) -> Result<(), String> {
        let (w, h) = f.grid();
        let spots: Vec<(f64, f64)> = f.spots.iter().map(|s| (s.0, s.1)).collect();
        if self.added == 0 {
            if spots.len() < MIN_MATCH {
                self.left_out += 1;
                return Err(format!("left a picture out: {} stars, and the stack needs {MIN_MATCH} to line up on", spots.len()));
            }
            self.w = w;
            self.h = h;
            self.colours = f.colours();
            self.sum = vec![0.0; w * h * self.colours];
            self.n = vec![0; w * h];
            self.stars = spots.clone();
            self.date = f.date.clone();
        } else if (w, h, f.colours()) != (self.w, self.h, self.colours) {
            self.left_out += 1;
            return Err("left a picture out: its size changed; k twice starts a new stack".into());
        }
        let m = if self.added == 0 {
            Move { c: 1.0, s: 0.0, dx: 0.0, dy: 0.0 }
        } else {
            match align(&self.stars, &spots) {
                Some((m, _)) => m,
                None => {
                    self.left_out += 1;
                    return Err(format!("left a picture out: its {} stars did not line up with the stack's", spots.len()));
                }
            }
        };
        let planes: Vec<Vec<f32>> = (0..self.colours).map(|c| f.plane(c)).collect();
        let (wf, hf) = ((w - 1) as f64, (h - 1) as f64);
        for y in 0..h {
            // Along a row the point in the new picture moves by (c, s).
            let (mut u, mut v) = m.at((0.0, y as f64));
            for x in 0..w {
                if u >= 0.0 && v >= 0.0 && u <= wf && v <= hf {
                    let (x0, y0) = (u as usize, v as usize);
                    // On the last row or column the next one is itself.
                    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
                    let (fx, fy) = ((u - x0 as f64) as f32, (v - y0 as f64) as f32);
                    let (r0, r1) = (y0 * w, y1 * w);
                    for (c, p) in planes.iter().enumerate() {
                        let top = p[r0 + x0] + (p[r0 + x1] - p[r0 + x0]) * fx;
                        let low = p[r1 + x0] + (p[r1 + x1] - p[r1 + x0]) * fx;
                        self.sum[c * w * h + y * w + x] += top + (low - top) * fy;
                    }
                    self.n[y * w + x] += 1;
                }
                u += m.c;
                v += m.s;
            }
        }
        self.added += 1;
        self.seconds += secs;
        self.last = Some(m);
        Ok(())
    }

    /// The stack as a picture: the mean at every point, as a FITS file
    /// of floats, so it shows, measures and saves like any picture.
    pub fn frame(&self) -> Result<Frame, String> {
        let mut head = String::new();
        let mut card = |s: String| head.push_str(&format!("{s:<80}"));
        card(format!("SIMPLE  = {:>20}", "T"));
        card(format!("BITPIX  = {:>20}", -32));
        card(format!("NAXIS   = {:>20}", if self.colours == 3 { 3 } else { 2 }));
        card(format!("NAXIS1  = {:>20}", self.w));
        card(format!("NAXIS2  = {:>20}", self.h));
        if self.colours == 3 {
            card(format!("NAXIS3  = {:>20}", 3));
        }
        card(format!("EXPTIME = {:>20} / seconds, all pictures together", self.seconds));
        card(format!("NCOMBINE= {:>20} / pictures stacked", self.added));
        if let Some(d) = &self.date {
            card(format!("DATE-OBS= '{d}' / the first picture"));
        }
        card("END".into());
        let mut b = head.into_bytes();
        b.resize(b.len().div_ceil(2880) * 2880, b' ');
        let plane = self.w * self.h;
        b.reserve(4 * self.sum.len() + 2880);
        for (i, s) in self.sum.iter().enumerate() {
            let n = self.n[i % plane].max(1) as f32;
            b.extend_from_slice(&(s / n).to_be_bytes());
        }
        b.resize(b.len().div_ceil(2880) * 2880, 0);
        Frame::parse(b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stars scattered by a simple random walk, the same each run.
    fn field(n: usize, w: f64, h: f64) -> Vec<(f64, f64)> {
        let mut seed = 99u32;
        let mut r = || {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            (seed >> 8) as f64 / (1u32 << 24) as f64
        };
        (0..n).map(|_| (10.0 + r() * (w - 20.0), 10.0 + r() * (h - 20.0))).collect()
    }

    #[test]
    fn a_moved_and_turned_field_lines_up() {
        let a = field(30, 800.0, 600.0);
        let truth = Move { c: 0.4f64.to_radians().cos(), s: 0.4f64.to_radians().sin(), dx: 17.3, dy: -8.6 };
        // Some stars drop out at the edge and two new ones come in.
        let mut b: Vec<(f64, f64)> = a.iter().skip(3).map(|&p| truth.at(p)).collect();
        b.extend([(400.5, 300.5), (120.0, 500.0)]);
        let (m, n) = align(&a, &b).unwrap();
        assert!(n >= 20, "{n} stars matched");
        assert!((m.dx - truth.dx).abs() < 0.01 && (m.dy - truth.dy).abs() < 0.01, "{m:?}");
        assert!((m.angle() - 0.4).abs() < 0.001, "{}", m.angle());
    }

    #[test]
    fn a_field_turned_half_round_lines_up() {
        // After a meridian flip the picture is upside down.
        let a = field(20, 800.0, 600.0);
        let truth = Move { c: -1.0, s: 0.0, dx: 800.0, dy: 600.0 };
        let b: Vec<(f64, f64)> = a.iter().map(|&p| truth.at(p)).collect();
        let (m, _) = align(&a, &b).unwrap();
        assert!((m.angle().abs() - 180.0).abs() < 0.01, "{}", m.angle());
    }

    #[test]
    fn another_part_of_the_sky_does_not_line_up() {
        let a = field(25, 800.0, 600.0);
        let b: Vec<(f64, f64)> = field(40, 800.0, 600.0).into_iter().skip(25).collect();
        assert!(align(&a, &b).is_none());
    }

    /// A 16-bit FITS picture with stars at `stars` on a noisy sky; the
    /// noise comes from `seed`, so each picture gets its own.
    fn fits(w: usize, h: usize, stars: &[(f64, f64)], seed: u32) -> Frame {
        let mut head = String::new();
        let mut card = |s: String| head.push_str(&format!("{s:<80}"));
        for c in ["SIMPLE  =                    T", "BITPIX  =                   16", "NAXIS   =                    2"] {
            card(c.into());
        }
        card(format!("NAXIS1  = {w:>20}"));
        card(format!("NAXIS2  = {h:>20}"));
        card("BZERO   =                32768".into());
        card("EXPTIME =                   10".into());
        card("END".into());
        let mut b = head.into_bytes();
        b.resize(b.len().div_ceil(2880) * 2880, b' ');
        let mut seed = seed;
        for y in 0..h {
            for x in 0..w {
                seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
                let mut v = 1000.0 + ((seed >> 16) % 200) as f64;
                for &(sx, sy) in stars {
                    let d2 = (x as f64 - sx).powi(2) + (y as f64 - sy).powi(2);
                    v += 20000.0 * (-d2 / (2.0 * 1.5 * 1.5)).exp();
                }
                b.extend_from_slice(&((v as i32 - 32768) as i16).to_be_bytes());
            }
        }
        b.resize(b.len().div_ceil(2880) * 2880, 0);
        Frame::parse(b).unwrap()
    }

    #[test]
    fn a_stack_lines_up_drifting_pictures_and_lowers_the_noise() {
        let stars = field(12, 200.0, 150.0);
        let mut st = Stack::new();
        for i in 0..8 {
            // The mount drifts a little to the right and down each time.
            let shift: Vec<(f64, f64)> = stars.iter().map(|&(x, y)| (x + 0.7 * i as f64, y + 0.4 * i as f64)).collect();
            st.add(&fits(200, 150, &shift, 1 + i), 10.0).unwrap();
        }
        assert_eq!((st.added, st.left_out, st.seconds), (8, 0, 80.0));
        let last = st.last.unwrap();
        assert!((last.dx - 4.9).abs() < 0.1 && (last.dy - 2.8).abs() < 0.1, "{last:?}");
        let one = fits(200, 150, &stars, 1);
        let f = st.frame().unwrap();
        assert_eq!((f.combined, f.exptime), (8, Some(80.0)));
        // Every point has sky in it, the last row and column too.
        assert!(f.min > 900.0, "lowest {}", f.min);
        // The stars stay as sharp as in one picture: they were lined up,
        // not smeared along the drift.
        assert!(f.hfr.unwrap() < 1.2 * one.hfr.unwrap(), "stack {:?}, one {:?}", f.hfr, one.hfr);
        // The sky's spread falls: eight pictures give about a third.
        let spread = |p: &[f32]| {
            let corner: Vec<f64> = (0..20).flat_map(|y| (0..20).map(move |x| (x, y))).map(|(x, y)| p[(y + 60) * 200 + x + 100] as f64).collect();
            let mean = corner.iter().sum::<f64>() / corner.len() as f64;
            (corner.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / corner.len() as f64).sqrt()
        };
        let (a, b) = (spread(&one.plane(0)), spread(&f.plane(0)));
        assert!(b < 0.5 * a, "one picture {a:.1}, stack {b:.1}");
    }

    #[test]
    fn a_picture_of_clouds_is_left_out() {
        let stars = field(12, 200.0, 150.0);
        let mut st = Stack::new();
        st.add(&fits(200, 150, &stars, 1), 10.0).unwrap();
        assert!(st.add(&fits(200, 150, &[], 2), 10.0).is_err());
        assert_eq!((st.added, st.left_out), (1, 1));
    }
}

