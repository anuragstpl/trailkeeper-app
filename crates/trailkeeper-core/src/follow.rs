//! Following a route with GPS: where on the route you are, whether you are on it, and what
//! is left (distance, climb, time at your pace) to the goal.

use crate::geo::{dist, to_segment, TPt};
use crate::track::{cumulative, filled_ele, gain_to_end, profile, shape, smooth, time_ms, Shape};
use serde::{Deserialize, Serialize};

/// A route ready to follow.
#[derive(Clone, Debug)]
pub struct Course {
    pub pts: Vec<TPt>,
    pub cum: Vec<f64>,
    pub ele: Option<Vec<f64>>,
    /// climb left from each point to the end
    pub climb_left: Vec<f64>,
    pub profile: Vec<(f64, f64)>,
    pub total: f64,
    /// index of the goal: the highest point of an out-and-back route, otherwise the end
    pub goal: usize,
    pub goal_is_top: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// metres along the route
    pub along: f64,
    /// metres from the route line
    pub off: f64,
    pub on_route: bool,
    /// metres to the goal
    pub to_goal: f64,
    pub climb_left: f64,
    /// ms at your pace to the goal
    pub eta_ms: i64,
    pub goal_is_top: bool,
    /// true once past the goal (on the way back of an out-and-back route)
    pub past_goal: bool,
    /// metres to the end of the route
    pub to_end: f64,
    pub end_eta_ms: i64,
}

impl Course {
    pub fn new(pts: Vec<TPt>) -> Course {
        let cum = cumulative(&pts);
        let total = *cum.last().unwrap_or(&0.0);
        let ele = filled_ele(&pts, &cum).map(|e| smooth(&e, &cum, 40.0));
        let climb_left = ele.as_ref().map(|e| gain_to_end(e, 2.0)).unwrap_or_else(|| vec![0.0; pts.len()]);
        let n = ((total / 25.0) as usize).clamp(2, 2000);
        let prof = profile(&pts, n);
        let (mut goal, mut goal_is_top) = (pts.len().saturating_sub(1), false);
        if let Some(e) = &ele {
            let (i, top) = e.iter().enumerate().fold((0, f64::MIN), |b, (i, &v)| if v > b.1 { (i, v) } else { b });
            match shape(&pts) {
                // out and back: the goal is the top, then the way down
                Shape::OutAndBack if i > 0 && i < pts.len() - 1 => {
                    goal = i;
                    goal_is_top = true;
                }
                // a route that climbs to its end (a path up a mountain): "to the top"
                Shape::OneWay if e.last().is_some_and(|&last| last >= top - 15.0 && last - e[0] >= 150.0) => goal_is_top = true,
                _ => {}
            }
        }
        Course { pts, cum, ele, climb_left, profile: prof, total, goal, goal_is_top }
    }

    /// The nearest place on the route to `p`. With `last` (the previous distance along),
    /// a nearby part of the route ahead is preferred, so an out-and-back route or a path
    /// that crosses itself does not jump to the wrong leg.
    pub fn locate(&self, p: &TPt, last: Option<f64>) -> (f64, f64) {
        if self.pts.len() < 2 {
            return (0.0, self.pts.first().map(|q| dist(p, q)).unwrap_or(f64::MAX));
        }
        let mut best = (0.0, f64::MAX);
        let mut best_near = (0.0, f64::MAX);
        for i in 0..self.pts.len() - 1 {
            let (t, d) = to_segment(p, &self.pts[i], &self.pts[i + 1]);
            let along = self.cum[i] + t * (self.cum[i + 1] - self.cum[i]);
            if d < best.1 {
                best = (along, d);
            }
            if let Some(l) = last {
                if along >= l - 150.0 && along <= l + 1500.0 && d < best_near.1 {
                    best_near = (along, d);
                }
            }
        }
        if best_near.1 < 60.0 && best_near.1 < best.1 + 40.0 {
            best_near
        } else {
            best
        }
    }

    fn climb_at(&self, along: f64) -> f64 {
        let i = self.cum.partition_point(|&c| c <= along).saturating_sub(1).min(self.pts.len().saturating_sub(1));
        self.climb_left.get(i).copied().unwrap_or(0.0)
    }

    pub fn progress(&self, p: &TPt, last: Option<f64>, accuracy: f64, factor: f64) -> Progress {
        let (along, off) = self.locate(p, last);
        let goal_d = self.cum.get(self.goal).copied().unwrap_or(self.total);
        let past_goal = self.goal_is_top && along > goal_d + 30.0;
        let target = if past_goal { self.total } else { goal_d };
        let climb_left = (self.climb_at(along) - if past_goal { 0.0 } else { self.climb_at(target) }).max(0.0);
        let on_route = off <= 50.0f64.max(accuracy * 1.5).min(120.0);
        Progress {
            along,
            off,
            on_route,
            to_goal: (target - along).max(0.0),
            climb_left,
            eta_ms: time_ms(&self.profile, self.total, along, target, factor),
            goal_is_top: self.goal_is_top && !past_goal,
            past_goal,
            to_end: (self.total - along).max(0.0),
            end_eta_ms: time_ms(&self.profile, self.total, along, self.total, factor),
        }
    }
}

/// Pace factor learned from a finished hike: moving time against the standard estimate,
/// blended into the previous factor and kept within sensible bounds.
pub fn learn_pace(previous: f64, pts: &[TPt], moving_ms: i64) -> f64 {
    let c = Course::new(pts.to_vec());
    let est = time_ms(&c.profile, c.total, 0.0, c.total, 1.0);
    if c.total < 1500.0 || est <= 0 || moving_ms <= 0 {
        return previous;
    }
    let observed = (moving_ms as f64 / est as f64).clamp(0.5, 2.5);
    (previous * 0.6 + observed * 0.4).clamp(0.6, 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up_and_back() -> Vec<TPt> {
        let mut v: Vec<TPt> = (0..=40).map(|i| TPt::with_ele(54.0 + 0.0005 * i as f64, -3.0, 200.0 + 10.0 * i as f64)).collect();
        let back: Vec<TPt> = v.iter().rev().skip(1).map(|p| TPt { lon: p.lon + 0.00002, ..*p }).collect();
        v.extend(back);
        v
    }

    #[test]
    fn follows_out_and_back() {
        let c = Course::new(up_and_back());
        assert!(c.goal_is_top);
        assert_eq!(c.goal, 40);
        // a quarter of the way up, a few metres off the path
        let p = TPt::new(54.005, -3.00005);
        let g = c.progress(&p, None, 5.0, 1.0);
        assert!(g.on_route && g.off < 10.0, "{g:?}");
        assert!((g.along - 556.0).abs() < 20.0, "{}", g.along);
        assert!((g.to_goal - 1668.0).abs() < 25.0, "{}", g.to_goal);
        assert!((g.climb_left - 300.0).abs() < 25.0, "{}", g.climb_left);
        assert!(g.eta_ms > 15 * 60_000 && g.eta_ms < 60 * 60_000, "{}", g.eta_ms);
        // the same spot on the way down is matched to the way back when coming from the top
        let down = c.progress(&p, Some(3800.0), 5.0, 1.0);
        assert!(down.along > c.total / 2.0, "{}", down.along);
        assert!(down.past_goal && !down.goal_is_top);
        assert!(down.climb_left < 5.0);
        // far away is off route
        let away = c.progress(&TPt::new(54.005, -2.995), Some(560.0), 5.0, 1.0);
        assert!(!away.on_route);
    }

    #[test]
    fn one_way_up() {
        let pts: Vec<TPt> = (0..=40).map(|i| TPt::with_ele(54.0 + 0.0005 * i as f64, -3.0, 200.0 + 10.0 * i as f64)).collect();
        let c = Course::new(pts);
        assert!(c.goal_is_top && c.goal == 40);
    }

    #[test]
    fn learns_pace() {
        let pts: Vec<TPt> = (0..=50).map(|i| TPt::with_ele(54.0 + 0.0005 * i as f64, -3.0, 100.0)).collect();
        // 2.78 km flat would take ~33 min; taking 66 min nudges the factor up
        let f = learn_pace(1.0, &pts, 66 * 60_000);
        assert!(f > 1.2 && f < 1.5, "{f}");
        assert_eq!(learn_pace(1.0, &pts[..3], 1000), 1.0);
    }
}
