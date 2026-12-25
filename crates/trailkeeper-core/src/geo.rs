//! Positions on the earth, distances and bearings, and web-mercator map tiles.

use serde::{Deserialize, Serialize};

pub const EARTH_R: f64 = 6_371_008.8;

/// A point on a track or route. `ele` in metres, `t` in milliseconds since 1970.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TPt {
    pub lat: f64,
    pub lon: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ele: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub t: Option<i64>,
}

impl TPt {
    pub fn new(lat: f64, lon: f64) -> Self {
        TPt { lat, lon, ele: None, t: None }
    }
    pub fn with_ele(lat: f64, lon: f64, ele: f64) -> Self {
        TPt { lat, lon, ele: Some(ele), t: None }
    }
    pub fn valid(&self) -> bool {
        self.lat.is_finite() && self.lon.is_finite() && self.lat.abs() <= 90.0 && self.lon.abs() <= 180.0
    }
}

/// Great-circle distance in metres.
pub fn dist(a: &TPt, b: &TPt) -> f64 {
    let (la1, la2) = (a.lat.to_radians(), b.lat.to_radians());
    let dla = la2 - la1;
    let dlo = (b.lon - a.lon).to_radians();
    let h = (dla / 2.0).sin().powi(2) + la1.cos() * la2.cos() * (dlo / 2.0).sin().powi(2);
    2.0 * EARTH_R * h.sqrt().min(1.0).asin()
}

/// Initial bearing from a to b, degrees clockwise from north (0..360).
pub fn bearing(a: &TPt, b: &TPt) -> f64 {
    let (la1, la2) = (a.lat.to_radians(), b.lat.to_radians());
    let dlo = (b.lon - a.lon).to_radians();
    let y = dlo.sin() * la2.cos();
    let x = la1.cos() * la2.sin() - la1.sin() * la2.cos() * dlo.cos();
    (y.atan2(x).to_degrees() + 360.0) % 360.0
}

/// Local flat projection around a reference latitude: metres east and north of `o`.
pub fn local_xy(o: &TPt, p: &TPt) -> (f64, f64) {
    let k = o.lat.to_radians().cos();
    ((p.lon - o.lon).to_radians() * EARTH_R * k, (p.lat - o.lat).to_radians() * EARTH_R)
}

/// The nearest point to `p` on segment a–b: (fraction along 0..1, distance in metres).
pub fn to_segment(p: &TPt, a: &TPt, b: &TPt) -> (f64, f64) {
    let (bx, by) = local_xy(a, b);
    let (px, py) = local_xy(a, p);
    let len2 = bx * bx + by * by;
    let t = if len2 < 1e-9 { 0.0 } else { ((px * bx + py * by) / len2).clamp(0.0, 1.0) };
    let (dx, dy) = (px - t * bx, py - t * by);
    (t, (dx * dx + dy * dy).sqrt())
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BBox {
    pub west: f64,
    pub south: f64,
    pub east: f64,
    pub north: f64,
}

impl BBox {
    pub fn of(points: &[TPt]) -> Option<BBox> {
        let mut it = points.iter().filter(|p| p.valid());
        let f = it.next()?;
        let mut b = BBox { west: f.lon, east: f.lon, south: f.lat, north: f.lat };
        for p in it {
            b.west = b.west.min(p.lon);
            b.east = b.east.max(p.lon);
            b.south = b.south.min(p.lat);
            b.north = b.north.max(p.lat);
        }
        Some(b)
    }
    /// Grows the box by `m` metres on every side.
    pub fn pad(&self, m: f64) -> BBox {
        let dlat = (m / EARTH_R).to_degrees();
        let mid = ((self.south + self.north) / 2.0).to_radians().cos().max(0.01);
        let dlon = dlat / mid;
        BBox {
            west: (self.west - dlon).max(-180.0),
            east: (self.east + dlon).min(180.0),
            south: (self.south - dlat).max(-85.0),
            north: (self.north + dlat).min(85.0),
        }
    }
    pub fn area_km2(&self) -> f64 {
        let w = dist(&TPt::new((self.south + self.north) / 2.0, self.west), &TPt::new((self.south + self.north) / 2.0, self.east));
        let h = dist(&TPt::new(self.south, self.west), &TPt::new(self.north, self.west));
        w * h / 1e6
    }
    pub fn valid(&self) -> bool {
        [self.west, self.south, self.east, self.north].iter().all(|v| v.is_finite())
            && self.west < self.east
            && self.south < self.north
            && self.south >= -85.06
            && self.north <= 85.06
            && self.west >= -180.0
            && self.east <= 180.0
    }
}

/// Web-mercator tile column for a longitude at zoom z.
pub fn lon_to_x(lon: f64, z: u8) -> u32 {
    let n = (1u64 << z) as f64;
    (((lon + 180.0) / 360.0 * n).floor().max(0.0) as u64).min((1u64 << z) - 1) as u32
}

/// Web-mercator tile row for a latitude at zoom z.
pub fn lat_to_y(lat: f64, z: u8) -> u32 {
    let n = (1u64 << z) as f64;
    let r = lat.clamp(-85.0511, 85.0511).to_radians();
    let y = (1.0 - (r.tan() + 1.0 / r.cos()).ln() / std::f64::consts::PI) / 2.0 * n;
    ((y.floor().max(0.0)) as u64).min((1u64 << z) - 1) as u32
}

/// The north-west corner of a tile.
pub fn tile_corner(z: u8, x: u32, y: u32) -> TPt {
    let n = (1u64 << z) as f64;
    let lon = x as f64 / n * 360.0 - 180.0;
    let lat = (std::f64::consts::PI * (1.0 - 2.0 * y as f64 / n)).sinh().atan().to_degrees();
    TPt::new(lat, lon)
}

/// Tile column and row ranges (inclusive) covering a box at zoom z.
pub fn tile_range(b: &BBox, z: u8) -> (u32, u32, u32, u32) {
    (lon_to_x(b.west, z), lon_to_x(b.east, z), lat_to_y(b.north, z), lat_to_y(b.south, z))
}

/// Every tile (z, x, y) covering a box, from zmin to zmax.
pub fn tiles(b: &BBox, zmin: u8, zmax: u8) -> Vec<(u8, u32, u32)> {
    let mut out = Vec::new();
    for z in zmin..=zmax {
        let (x0, x1, y0, y1) = tile_range(b, z);
        for x in x0..=x1 {
            for y in y0..=y1 {
                out.push((z, x, y));
            }
        }
    }
    out
}

pub fn tile_count(b: &BBox, zmin: u8, zmax: u8) -> u64 {
    (zmin..=zmax)
        .map(|z| {
            let (x0, x1, y0, y1) = tile_range(b, z);
            (x1 - x0 + 1) as u64 * (y1 - y0 + 1) as u64
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_and_tiles() {
        // London to Paris is about 344 km
        let d = dist(&TPt::new(51.5074, -0.1278), &TPt::new(48.8566, 2.3522));
        assert!((d - 343_560.0).abs() < 1500.0, "{d}");
        let b = bearing(&TPt::new(0.0, 0.0), &TPt::new(1.0, 0.0));
        assert!(b.abs() < 1e-6);
        // the tile containing central London at z10 is 511/340
        assert_eq!((lon_to_x(-0.1278, 10), lat_to_y(51.5074, 10)), (511, 340));
        let c = tile_corner(10, 511, 340);
        assert!(c.lat > 51.5074 && c.lon < -0.1278);
        let bx = BBox { west: -3.2, south: 54.4, east: -3.0, north: 54.5 };
        assert_eq!(tile_count(&bx, 0, 3), 4);
        assert_eq!(tiles(&bx, 0, 14).len() as u64, tile_count(&bx, 0, 14));
        assert!((bx.area_km2() - 143.0).abs() < 5.0, "{}", bx.area_km2());
        let (t, d) = to_segment(&TPt::new(0.001, 0.0005), &TPt::new(0.0, 0.0), &TPt::new(0.0, 0.001));
        assert!((t - 0.5).abs() < 1e-3 && (d - 111.2).abs() < 1.0, "{t} {d}");
    }
}
