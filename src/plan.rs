//! Tonight's plan. indi works out when it is dark and which Messier and
//! Caldwell objects stand high in the dark; Claude picks the ones to
//! stack and puts them in order through the night.

use crate::sky;
use orbit::astro;
use starmap::DsoKind;

/// The night is followed in steps of this many days (15 minutes).
const STEP: f64 = 15.0 / 1440.0;
/// An object is high enough to stack above this height, in degrees. Up
/// north the Orion Nebula never gets higher than 25°.
const HIGH: f64 = 20.0;
/// And it must stay that high for this many hours of the dark.
const HOURS: f64 = 1.0;

/// What Claude is asked. The list of objects goes in on its own.
pub const PROMPT: &str = "You plan a night of live stacking: short exposures from a small \
telescope, lined up and added as they come. The input has the site, tonight's dark hours, \
the Moon, the gear and the objects that stand high in the dark tonight. Pick 3 to 6 objects \
and put them in order through the night: each in its best hours, none overlapping, all inside \
the dark. Prefer objects that fill a good part of the field of view without spilling over it, \
that stand high, and that are far from a bright Moon. Answer with one line per object and \
nothing else, in this form:\n\
HH:MM-HH:MM | ID | exposure in seconds | why, in at most ten words\n\
Use the local times and the IDs from the list (M31, C14).";

/// One object tonight: how high it gets in the dark and for how long.
pub struct Cand {
    pub id: &'static str,
    label: String,
    kind: &'static str,
    mag: Option<f64>,
    size: (f64, f64),
    /// When it stands highest in the dark (Julian date), and how high.
    best: f64,
    top: f64,
    hours: f64,
    moon: f64,
}

/// One line of the plan: from and to (local "HH:MM"), the object, the
/// exposure and Claude's reason.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub from: String,
    pub to: String,
    pub id: String,
    pub label: String,
    pub secs: f64,
    pub why: String,
}

/// Tonight's dark hours, as Julian dates, and how deep the Sun is then.
pub struct Night {
    pub start: f64,
    pub end: f64,
    pub depth: f64,
    /// The local clock's hours ahead of UTC.
    pub tz: f64,
    /// How much of the Moon is lit, 0 to 1, and when it is up in the
    /// dark, if it is.
    pub moon_lit: f64,
    pub moon_up: Option<(f64, f64)>,
}

fn kind(k: DsoKind) -> &'static str {
    match k {
        DsoKind::Galaxy => "galaxy",
        DsoKind::OpenCluster => "open cluster",
        DsoKind::Globular => "globular cluster",
        DsoKind::Planetary => "planetary nebula",
        DsoKind::Nebula => "nebula",
        DsoKind::ClusterNebula => "cluster in a nebula",
        DsoKind::Supernova => "supernova remnant",
        DsoKind::Dark => "dark nebula",
        DsoKind::StarGroup => "star group",
    }
}

/// A Julian date on the local clock, as "HH:MM".
pub fn clock(jd: f64, tz: f64) -> String {
    let m = ((jd + 0.5 + tz / 24.0).fract() * 1440.0).round() as u32 % 1440;
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// The dark from `jd` on: the first stretch within a day with the Sun
/// 18° below the horizon, or 12° where it never gets that deep (a
/// summer night up north).
fn dark(jd: f64, (lat, lon): (f64, f64)) -> Option<(f64, f64, f64)> {
    let sun = |j: f64| astro::where_is(&astro::sky_jd(j, lat, lon, 0.0), "sun").alt;
    let alts: Vec<(f64, f64)> = (0..=144).map(|i| jd + i as f64 / 144.0).map(|j| (j, sun(j))).collect();
    [18.0, 12.0].into_iter().find_map(|depth| {
        let start = alts.iter().position(|&(_, a)| a < -depth)?;
        let end = alts[start..].iter().position(|&(_, a)| a >= -depth).map_or(alts.len() - 1, |n| start + n);
        Some((alts[start].0, alts[end].0, depth))
    })
}

/// When it is dark tonight, and every object high enough for long
/// enough in that dark.
pub fn tonight(jd: f64, site: (f64, f64), tz: f64) -> Result<(Night, Vec<Cand>), String> {
    let (start, end, depth) = dark(jd, site).ok_or("the Sun stays above 12° below the horizon all night: there is no dark to stack in")?;
    let steps: Vec<astro::Sky> = (0..).map(|i| start + i as f64 * STEP).take_while(|j| *j <= end).map(|j| astro::sky_jd(j, site.0, site.1, 0.0)).collect();
    let mid = &steps[steps.len() / 2];
    let moon = astro::pos(mid, "moon");
    let up: Vec<f64> = steps
        .iter()
        .filter(|s| {
            let m = astro::pos(s, "moon");
            astro::horizon(s, m.ra, m.dec).alt > 0.0
        })
        .map(astro::jd_of)
        .collect();
    let moon_up = up.first().zip(up.last()).map(|(a, b)| (*a, *b));
    let night = Night { start, end, depth, tz, moon_lit: astro::moon_lit(mid), moon_up };
    let mut out = Vec::new();
    for d in starmap::dsos().iter().filter(|d| d.kind != DsoKind::StarGroup) {
        let (ra, dec) = sky::precess(d.ra, d.dec, astro::jd_of(mid));
        let (mut best, mut top, mut n) = (start, -90.0, 0);
        for s in &steps {
            let alt = astro::horizon(s, ra, dec).alt;
            if alt > top {
                (best, top) = (astro::jd_of(s), alt);
            }
            if alt >= HIGH {
                n += 1;
            }
        }
        let hours = n as f64 * STEP * 24.0;
        if hours >= HOURS {
            let label = d.label();
            let moon = astro::separation(ra, dec, moon.ra, moon.dec);
            out.push(Cand { id: d.id, label, kind: kind(d.kind), mag: d.mag, size: (d.major, d.minor), best, top, hours, moon });
        }
    }
    Ok((night, out))
}

/// The input for Claude: the night, the gear and the objects.
pub fn describe(night: &Night, cands: &[Cand], site: (f64, f64), gear: &str) -> String {
    let c = |j: f64| clock(j, night.tz);
    let mut s = format!("Site: latitude {:.1}, longitude {:.1}.\n", site.0, site.1);
    s.push_str(&format!("Dark tonight: {} to {} local time (the Sun {:.0}° or more below the horizon).\n", c(night.start), c(night.end), night.depth));
    s.push_str(&format!("Moon: {}.\n", moon_text(night)));
    s.push_str(&format!("Gear: {gear}\n\n"));
    s.push_str(&format!("Objects above {HIGH:.0}° for an hour or more of the dark (ID, name, kind, magnitude, size in arcminutes, \
        highest at, how high, hours above {HIGH:.0}°, degrees from the Moon):\n"));
    for d in cands {
        let mag = d.mag.map(|m| format!("{m:.1}")).unwrap_or_else(|| "-".into());
        s.push_str(&format!(
            "{} | {} | {} | {mag} | {:.0}×{:.0} | {} | {:.0}° | {:.1} h | {:.0}°\n",
            d.id, d.label, d.kind, d.size.0, d.size.1, c(d.best), d.top, d.hours, d.moon
        ));
    }
    s
}

/// The Moon tonight: "55% lit, up from 00:40 to dawn" or "down all
/// through the dark".
pub fn moon_text(n: &Night) -> String {
    let Some((a, b)) = n.moon_up else { return "down all through the dark".to_string() };
    let from = if a < n.start + STEP / 2.0 { "dusk".to_string() } else { clock(a, n.tz) };
    let to = if b + STEP > n.end { "dawn".to_string() } else { clock(b, n.tz) };
    format!("{:.0}% lit, up from {from} to {to}", n.moon_lit * 100.0)
}

/// Letters and digits only, in lower case.
fn key(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Read Claude's answer: one step per line that has the four parts and
/// an object from the list. Anything else is left out.
pub fn parse(text: &str, cands: &[Cand]) -> Result<Vec<Step>, String> {
    let steps: Vec<Step> = text
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.trim().trim_matches('`').split('|').map(str::trim).collect();
            if f.len() < 4 {
                return None;
            }
            let (from, to) = f[0].split_once(['-', '–'])?;
            let d = cands.iter().find(|d| key(d.id) == key(f[1]))?;
            let secs = f[2].trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<f64>().ok().filter(|s| *s > 0.0)?;
            Some(Step { from: from.trim().into(), to: to.trim().into(), id: d.id.into(), label: d.label.clone(), secs, why: f[3..].join(" ") })
        })
        .collect();
    if steps.is_empty() {
        let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("nothing");
        return Err(format!("Claude's plan did not read: {}", first.chars().take(80).collect::<String>()));
    }
    Ok(steps)
}

/// The local clock's hours ahead of UTC, from `date`: "+0100" is 1.
fn local_tz() -> f64 {
    let out = std::process::Command::new("date").arg("+%z").output().ok();
    let t = out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let (sign, hm) = match t.split_at_checked(1) {
        Some(("-", hm)) => (-1.0, hm),
        Some((_, hm)) => (1.0, hm),
        None => return 0.0,
    };
    let n: f64 = hm.parse().unwrap_or(0.0);
    sign * ((n / 100.0).floor() + (n % 100.0) / 60.0)
}

/// Ask `claude -p`, with `input` on its standard input.
fn claude(prompt: &str, input: &str) -> Result<String, String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    // A one-off answer: no session kept, no tools, no hooks.
    let mut child = Command::new("claude")
        .args(["-p", "--no-session-persistence", "--tools", "", "--setting-sources", ""])
        .arg(prompt)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => "claude is not on the PATH".to_string(),
            _ => format!("claude did not start: {e}"),
        })?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(input.as_bytes()).map_err(|e| format!("claude did not take the night: {e}"))?;
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("claude: {}", err.lines().next().unwrap_or("it stopped").chars().take(80).collect::<String>()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Plan tonight: work out the dark and the objects, ask Claude, read
/// its answer. Gives a heading line and the steps. Takes Claude some
/// seconds, so it runs in a thread.
pub fn make(site: (f64, f64), gear: &str) -> Result<(String, Vec<Step>), String> {
    let tz = local_tz();
    let (night, cands) = tonight(sky::now_jd(), site, tz)?;
    if cands.is_empty() {
        return Err("nothing in the Messier and Caldwell lists stands high in the dark tonight".into());
    }
    let answer = claude(PROMPT, &describe(&night, &cands, site, gear))?;
    let steps = parse(&answer, &cands)?;
    let head = format!("Dark {} to {} (the Sun {:.0}° down) · Moon {}", clock(night.start, tz), clock(night.end, tz), night.depth, moon_text(&night));
    Ok((head, steps))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-01 12:00 UTC, in Oslo.
    const JD: f64 = 2461376.0;
    const OSLO: (f64, f64) = (59.9, 10.75);

    #[test]
    fn a_winter_night_in_oslo_is_long_and_has_andromeda() {
        let (n, cands) = tonight(JD, OSLO, 1.0).unwrap();
        assert_eq!(n.depth, 18.0);
        let hours = (n.end - n.start) * 24.0;
        assert!((12.0..15.0).contains(&hours), "{hours} hours of dark");
        // Dark starts in the late afternoon, local time.
        assert!(("17:00".."19:00").contains(&clock(n.start, 1.0).as_str()), "{}", clock(n.start, 1.0));
        let m31 = cands.iter().find(|c| c.id == "M31").expect("M31 is up");
        assert!(m31.top > 70.0 && m31.hours > 6.0, "{} {}", m31.top, m31.hours);
        // The far south never gets high in Oslo: Omega Centauri.
        assert!(!cands.iter().any(|c| c.id == "C80"));
        // The waning Moon rises after midnight, when orbit says it does.
        let (rise, _) = n.moon_up.expect("the Moon rises");
        let t = astro::moon_times(2026, 12, 2, OSLO.0, OSLO.1, 1.0);
        let mins = |t: &str| t[..2].parse::<i32>().unwrap() * 60 + t[3..5].parse::<i32>().unwrap();
        assert!((mins(&clock(rise, 1.0)) - mins(&t.rise)).abs() <= 15, "{} against {}", clock(rise, 1.0), t.rise);
        assert!(moon_text(&n).ends_with("to dawn"), "{}", moon_text(&n));
    }

    #[test]
    fn a_summer_night_has_less_dark_or_none() {
        // 2026-06-21 12:00 UTC. In London the Sun gets 12° down, not 18°.
        let (n, _) = tonight(2461213.0, (51.5, 0.0), 1.0).unwrap();
        assert_eq!(n.depth, 12.0);
        // In Oslo it never gets 12° down.
        assert!(tonight(2461213.0, OSLO, 2.0).is_err());
    }

    #[test]
    fn the_answer_reads_into_steps() {
        let (_, cands) = tonight(JD, OSLO, 1.0).unwrap();
        let text = "Here is the plan:\n\
            18:00-20:00 | M31 | 10 | high early, fills the field\n\
            20:00–22:30 | m 42 | 5 s | bright core, short frames\n\
            22:30-23:00 | X99 | 10 | not on the list\n\
            nonsense";
        let steps = parse(text, &cands).unwrap();
        assert_eq!(steps.len(), 2);
        assert_eq!((steps[0].from.as_str(), steps[0].to.as_str(), steps[0].secs), ("18:00", "20:00", 10.0));
        assert_eq!((steps[1].id.as_str(), steps[1].secs), ("M42", 5.0));
        assert!(steps[1].label.contains("Orion"));
        assert!(parse("I cannot plan that.", &cands).is_err());
    }
}
