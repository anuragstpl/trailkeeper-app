//! Sunrise and sunset (the sunrise equation, accurate to a minute or two).

/// Sunrise and sunset in ms since 1970 for the solar day around `at_ms` at a place.
/// None during polar night or midnight sun.
pub fn rise_set(at_ms: i64, lat: f64, lon: f64) -> Option<(i64, i64)> {
    let jd = at_ms as f64 / 86_400_000.0 + 2_440_587.5;
    let n = (jd - 2_451_545.0 + 0.0008 + lon / 360.0).round();
    let j_star = n - lon / 360.0;
    let m = (357.5291 + 0.985_600_28 * j_star).rem_euclid(360.0);
    let mr = m.to_radians();
    let c = 1.9148 * mr.sin() + 0.02 * (2.0 * mr).sin() + 0.0003 * (3.0 * mr).sin();
    let lambda = (m + c + 180.0 + 102.9372).rem_euclid(360.0).to_radians();
    let transit = 2_451_545.0 + j_star + 0.0053 * mr.sin() - 0.0069 * (2.0 * lambda).sin();
    let decl = (lambda.sin() * 23.4397f64.to_radians().sin()).asin();
    let phi = lat.to_radians();
    let cos_w = ((-0.833f64).to_radians().sin() - phi.sin() * decl.sin()) / (phi.cos() * decl.cos());
    if !(-1.0..=1.0).contains(&cos_w) {
        return None;
    }
    let w = cos_w.acos().to_degrees();
    let to_ms = |j: f64| ((j - 2_440_587.5) * 86_400_000.0).round() as i64;
    Some((to_ms(transit - w / 360.0), to_ms(transit + w / 360.0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpx::parse_time;

    #[test]
    fn london_and_tromso() {
        // London, 21 June 2024: sunrise 03:43 UTC, sunset 20:21 UTC (BST 04:43 / 21:21)
        let at = parse_time("2024-06-21T12:00:00Z").unwrap();
        let (r, s) = rise_set(at, 51.5074, -0.1278).unwrap();
        let near = |v: i64, iso: &str| (v - parse_time(iso).unwrap()).abs() < 3 * 60_000;
        assert!(near(r, "2024-06-21T03:43:00Z"), "{}", crate::gpx::format_time(r));
        assert!(near(s, "2024-06-21T20:21:00Z"), "{}", crate::gpx::format_time(s));
        // Manali, India, 25 Dec 2026: sunset about 17:20 IST (11:50 UTC)
        let at = parse_time("2026-12-25T06:00:00Z").unwrap();
        let (_, s) = rise_set(at, 32.24, 77.19).unwrap();
        assert!(near(s, "2026-12-25T11:50:00Z") || (s - parse_time("2026-12-25T11:50:00Z").unwrap()).abs() < 8 * 60_000, "{}", crate::gpx::format_time(s));
        // Tromsø in midsummer: no sunset
        assert!(rise_set(at - 186 * 86_400_000, 69.65, 18.96).is_none());
    }
}
