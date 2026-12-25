//! Statistics of a track or route: distance, climb, highest point, time moving, the
//! elevation profile, its shape (loop, out and back, one way), difficulty and time at a pace.

use crate::geo::{dist, TPt};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    /// metres
    pub distance: f64,
    pub gain: f64,
    pub loss: f64,
    pub highest: Option<f64>,
    pub lowest: Option<f64>,
    /// ms between the first and last timed point
    pub elapsed_ms: Option<i64>,
    /// ms spent moving (faster than a slow shuffle)
    pub moving_ms: Option<i64>,
    pub has_ele: bool,
}

/// Cumulative distance (m) at each point.
pub fn cumulative(pts: &[TPt]) -> Vec<f64> {
    let mut out = Vec::with_capacity(pts.len());
    let mut d = 0.0;
    for (i, p) in pts.iter().enumerate() {
        if i > 0 {
            d += dist(&pts[i - 1], p);
        }
        out.push(d);
    }
    out
}

/// Elevations with gaps filled by interpolation along distance (None if none at all).
pub fn filled_ele(pts: &[TPt], cum: &[f64]) -> Option<Vec<f64>> {
    let known: Vec<usize> = (0..pts.len()).filter(|&i| pts[i].ele.is_some()).collect();
    if known.is_empty() {
        return None;
    }
    let mut out = vec![0.0; pts.len()];
    for i in 0..pts.len() {
        out[i] = match pts[i].ele {
            Some(e) => e,
            None => {
                let after = known.iter().position(|&k| k > i);
                match after {
                    Some(0) => pts[known[0]].ele.unwrap(),
                    None => pts[*known.last().unwrap()].ele.unwrap(),
                    Some(j) => {
                        let (a, b) = (known[j - 1], known[j]);
                        let (ea, eb) = (pts[a].ele.unwrap(), pts[b].ele.unwrap());
                        let span = cum[b] - cum[a];
                        if span <= 0.0 { ea } else { ea + (eb - ea) * (cum[i] - cum[a]) / span }
                    }
                }
            }
        };
    }
    Some(out)
}

/// Climb and descent, ignoring wobbles smaller than `threshold` metres (GPS and DEM noise).
pub fn gain_loss(ele: &[f64], threshold: f64) -> (f64, f64) {
    let mut gain = 0.0;
    let mut loss = 0.0;
    let Some(&first) = ele.first() else { return (0.0, 0.0) };
    let mut pivot = first;
    for &e in &ele[1..] {
        if e - pivot >= threshold {
            gain += e - pivot;
            pivot = e;
        } else if pivot - e >= threshold {
            loss += pivot - e;
            pivot = e;
        }
    }
    (gain, loss)
}

/// Climb still ahead from each point to the end (same threshold rule, run backwards).
pub fn gain_to_end(ele: &[f64], threshold: f64) -> Vec<f64> {
    // cumulative gain from the start with the hysteresis rule, then remaining = total - so far
    let mut so_far = vec![0.0; ele.len()];
    if ele.is_empty() {
        return so_far;
    }
    let mut pivot = ele[0];
    let mut g = 0.0;
    for i in 1..ele.len() {
        let e = ele[i];
        if e - pivot >= threshold {
            g += e - pivot;
            pivot = e;
        } else if pivot - e >= threshold {
            pivot = e;
        }
        so_far[i] = g;
    }
    let total = g;
    so_far.iter().map(|s| (total - s).max(0.0)).collect()
}

pub fn stats(pts: &[TPt]) -> Stats {
    let cum = cumulative(pts);
    let mut s = Stats { distance: *cum.last().unwrap_or(&0.0), ..Default::default() };
    if let Some(ele) = filled_ele(pts, &cum) {
        let timed = pts.iter().filter(|p| p.t.is_some()).count() > pts.len() / 2;
        let (g, l) = gain_loss(&smooth(&ele, &cum, 60.0), if timed { 3.0 } else { 2.0 });
        s.gain = g;
        s.loss = l;
        s.highest = ele.iter().copied().fold(None, |m: Option<f64>, e| Some(m.map_or(e, |m| m.max(e))));
        s.lowest = ele.iter().copied().fold(None, |m: Option<f64>, e| Some(m.map_or(e, |m| m.min(e))));
        s.has_ele = true;
    }
    let times: Vec<(usize, i64)> = pts.iter().enumerate().filter_map(|(i, p)| p.t.map(|t| (i, t))).collect();
    if times.len() >= 2 {
        s.elapsed_ms = Some(times.last().unwrap().1 - times[0].1);
        let mut moving = 0i64;
        for w in times.windows(2) {
            let ((i, ta), (j, tb)) = (w[0], w[1]);
            let dt = tb - ta;
            if dt <= 0 || dt > 10 * 60_000 {
                continue;
            }
            let d = cum[j] - cum[i];
            if d / (dt as f64 / 1000.0) > 0.4 {
                moving += dt;
            }
        }
        s.moving_ms = Some(moving);
    }
    s
}

/// Moving average of elevation over `window` metres of distance.
pub fn smooth(ele: &[f64], cum: &[f64], window: f64) -> Vec<f64> {
    let n = ele.len();
    let mut out = Vec::with_capacity(n);
    let (mut lo, mut hi) = (0usize, 0usize);
    let mut sum = 0.0;
    for i in 0..n {
        while hi < n && cum[hi] <= cum[i] + window / 2.0 {
            sum += ele[hi];
            hi += 1;
        }
        while cum[lo] < cum[i] - window / 2.0 {
            sum -= ele[lo];
            lo += 1;
        }
        out.push(sum / (hi - lo) as f64);
    }
    out
}

/// The elevation profile resampled to `n` evenly spaced points: (distance m, elevation m).
pub fn profile(pts: &[TPt], n: usize) -> Vec<(f64, f64)> {
    let cum = cumulative(pts);
    let Some(ele) = filled_ele(pts, &cum) else { return Vec::new() };
    let total = *cum.last().unwrap_or(&0.0);
    if pts.len() < 2 || total <= 0.0 || n < 2 {
        return Vec::new();
    }
    let ele = smooth(&ele, &cum, 30.0);
    let mut out = Vec::with_capacity(n);
    let mut j = 0;
    for k in 0..n {
        let d = total * k as f64 / (n - 1) as f64;
        while j + 1 < cum.len() - 1 && cum[j + 1] < d {
            j += 1;
        }
        let (a, b) = (cum[j], cum[(j + 1).min(cum.len() - 1)]);
        let f = if b > a { ((d - a) / (b - a)).clamp(0.0, 1.0) } else { 0.0 };
        out.push((d, ele[j] + (ele[(j + 1).min(ele.len() - 1)] - ele[j]) * f));
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Shape {
    Loop,
    OutAndBack,
    OneWay,
}

/// Loop (ends where it started on a different path), out and back (comes back the way
/// it went), or one way.
pub fn shape(pts: &[TPt]) -> Shape {
    if pts.len() < 4 {
        return Shape::OneWay;
    }
    let cum = cumulative(pts);
    let total = *cum.last().unwrap();
    let close = dist(&pts[0], pts.last().unwrap()) < (150.0f64).max(total * 0.03);
    if !close {
        return Shape::OneWay;
    }
    // out and back: points on the way out lie near points on the way back
    let at = |d: f64| -> TPt {
        let i = cum.partition_point(|&c| c < d).clamp(1, pts.len() - 1);
        let (a, b) = (&pts[i - 1], &pts[i]);
        let span = cum[i] - cum[i - 1];
        let f = if span > 0.0 { ((d - cum[i - 1]) / span).clamp(0.0, 1.0) } else { 0.0 };
        TPt::new(a.lat + (b.lat - a.lat) * f, a.lon + (b.lon - a.lon) * f)
    };
    let mut near = 0;
    let samples = 12;
    for k in 1..samples {
        let d = total * 0.5 * k as f64 / samples as f64;
        if dist(&at(d), &at(total - d)) < 80.0 {
            near += 1;
        }
    }
    if near * 3 >= (samples - 1) * 2 {
        Shape::OutAndBack
    } else {
        Shape::Loop
    }
}

/// Easy, moderate or hard from effort ("km-effort": 1 km plus 1 km for every 100 m of climb)
/// and the steepest kilometre.
pub fn difficulty(distance: f64, gain: f64, steepest: f64) -> &'static str {
    let effort = distance / 1000.0 + gain / 100.0;
    if effort >= 22.0 || steepest >= 0.25 {
        "hard"
    } else if effort >= 11.0 || steepest >= 0.14 {
        "moderate"
    } else {
        "easy"
    }
}

/// Steepest average gradient over any `span` metres of the profile.
pub fn steepest(profile: &[(f64, f64)], span: f64) -> f64 {
    let mut best: f64 = 0.0;
    let mut j = 0;
    for i in 0..profile.len() {
        while j < profile.len() && profile[j].0 - profile[i].0 < span {
            j += 1;
        }
        if j >= profile.len() {
            break;
        }
        let run = profile[j].0 - profile[i].0;
        if run > 0.0 {
            best = best.max((profile[j].1 - profile[i].1).abs() / run);
        }
    }
    best
}

/// Walking speed in km/h on a gradient (Tobler's hiking function), for trails.
pub fn tobler_kmh(gradient: f64) -> f64 {
    6.0 * (-3.5 * (gradient + 0.05).abs()).exp()
}

/// Time in ms to walk a route from distance `from` to `to` along it, at `factor` times the
/// standard pace (1.0 = Tobler; above 1 is slower). Uses the profile when there is one.
pub fn time_ms(profile: &[(f64, f64)], total: f64, from: f64, to: f64, factor: f64) -> i64 {
    let (from, to) = (from.max(0.0), to.min(total));
    if to <= from {
        return 0;
    }
    let mut hours = 0.0;
    if profile.len() < 2 {
        hours = (to - from) / 1000.0 / tobler_kmh(0.0);
    } else {
        for w in profile.windows(2) {
            let (a, b) = (w[0], w[1]);
            let (s, e) = (a.0.max(from), b.0.min(to));
            if e <= s || b.0 <= a.0 {
                continue;
            }
            let g = (b.1 - a.1) / (b.0 - a.0);
            hours += (e - s) / 1000.0 / tobler_kmh(g);
        }
    }
    (hours * factor * 3_600_000.0).round() as i64
}

/// Fewer points with the same shape (Douglas–Peucker, `tol` metres), for drawing.
pub fn simplify(pts: &[TPt], tol: f64) -> Vec<TPt> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let mut far = (0usize, 0.0f64);
        for i in a + 1..b {
            let (_, d) = crate::geo::to_segment(&pts[i], &pts[a], &pts[b]);
            if d > far.1 {
                far = (i, d);
            }
        }
        if far.1 > tol {
            keep[far.0] = true;
            stack.push((a, far.0));
            stack.push((far.0, b));
        }
    }
    pts.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

/// For each waypoint: (distance along the route to its nearest point, distance off the route).
pub fn along(pts: &[TPt], wpts: &[crate::gpx::Wpt]) -> Vec<(f64, f64)> {
    let cum = cumulative(pts);
    wpts.iter()
        .map(|w| {
            let p = TPt::new(w.lat, w.lon);
            let mut best = (0.0, f64::MAX);
            for i in 0..pts.len().saturating_sub(1) {
                let (t, d) = crate::geo::to_segment(&p, &pts[i], &pts[i + 1]);
                if d < best.1 {
                    best = (cum[i] + t * (cum[i + 1] - cum[i]), d);
                }
            }
            if pts.len() == 1 {
                best = (0.0, dist(&p, &pts[0]));
            }
            best
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(n: usize, step_lat: f64, climb: f64) -> Vec<TPt> {
        (0..n).map(|i| TPt { lat: 54.0 + step_lat * i as f64, lon: -3.0, ele: Some(100.0 + climb * i as f64), t: Some(i as i64 * 60_000) }).collect()
    }

    #[test]
    fn statistics() {
        // 101 points ~111 m apart, climbing 5 m each: 11.1 km and 500 m up
        let pts = line(101, 0.001, 5.0);
        let s = stats(&pts);
        assert!((s.distance - 11_120.0).abs() < 30.0, "{}", s.distance);
        assert!((s.gain - 500.0).abs() < 40.0, "{}", s.gain);
        assert!(s.loss < 1.0);
        assert_eq!(s.highest, Some(600.0));
        assert_eq!(s.elapsed_ms, Some(100 * 60_000));
        assert_eq!(s.moving_ms, Some(100 * 60_000));
        // wobbles under the threshold are not climb
        let (g, l) = gain_loss(&[100.0, 101.0, 100.0, 101.5, 100.0, 110.0], 3.0);
        assert_eq!((g, l), (10.0, 0.0));
        let left = gain_to_end(&[0.0, 10.0, 5.0, 20.0], 3.0);
        assert_eq!(left, vec![25.0, 15.0, 15.0, 0.0]);
        let p = profile(&pts, 11);
        assert_eq!(p.len(), 11);
        assert!((p[10].0 - s.distance).abs() < 1e-6);
        assert!(p[10].1 > p[0].1);
        // Tobler: 5 km/h on the flat, faster slightly downhill, slower uphill
        assert!((tobler_kmh(0.0) - 5.04).abs() < 0.01);
        assert!(tobler_kmh(-0.05) > tobler_kmh(0.0) && tobler_kmh(0.2) < 3.0);
        let hour = tobler_kmh(0.0) * 1000.0;
        let flat: Vec<(f64, f64)> = vec![(0.0, 0.0), (hour, 0.0)];
        assert_eq!(time_ms(&flat, hour, 0.0, hour, 1.0), 3_600_000);
        assert_eq!(time_ms(&flat, hour, 0.0, hour, 1.5), 5_400_000);
        assert_eq!(difficulty(5000.0, 100.0, 0.05), "easy");
        assert_eq!(difficulty(14800.0, 1056.0, 0.2), "hard");
    }

    #[test]
    fn simplifies() {
        let pts: Vec<TPt> = (0..100).map(|i| TPt::new(54.0 + 0.0001 * i as f64, -3.0)).collect();
        assert_eq!(simplify(&pts, 2.0).len(), 2);
        let w = crate::gpx::Wpt { lat: 54.005, lon: -2.9999, ele: None, name: String::new(), note: String::new(), kind: String::new(), t: None };
        let a = along(&pts, &[w]);
        assert!((a[0].0 - 556.0).abs() < 5.0 && a[0].1 < 10.0, "{:?}", a);
    }

    #[test]
    fn shapes() {
        let mut out = line(20, 0.001, 0.0);
        let back: Vec<TPt> = out.iter().rev().skip(1).copied().collect();
        out.extend(back);
        assert_eq!(shape(&out), Shape::OutAndBack);
        // a square loop of ~2 km sides
        let mut sq = Vec::new();
        for i in 0..20 { sq.push(TPt::new(54.0 + 0.001 * i as f64, -3.0)); }
        for i in 0..20 { sq.push(TPt::new(54.02, -3.0 + 0.0017 * i as f64)); }
        for i in 0..20 { sq.push(TPt::new(54.02 - 0.001 * i as f64, -2.966)); }
        for i in 0..21 { sq.push(TPt::new(54.0, -2.966 - 0.0017 * i as f64)); }
        assert_eq!(shape(&sq), Shape::Loop);
        assert_eq!(shape(&line(20, 0.001, 0.0)), Shape::OneWay);
    }
}
