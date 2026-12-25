//! The app's library on disk: routes (imported, recorded, way back), saved map areas and
//! settings, as JSON files written atomically.

use crate::geo::{BBox, TPt};
use crate::gpx::Wpt;
use crate::track::{difficulty, profile, shape, stats, steepest, Shape, Stats};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Route {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub desc: String,
    /// gpx, recorded
    pub source: String,
    pub pts: Vec<TPt>,
    #[serde(default)]
    pub wpts: Vec<Wpt>,
    pub created_ms: i64,
}

/// What lists and cards show about a route, without its points.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteMeta {
    pub id: String,
    pub name: String,
    pub source: String,
    pub created_ms: i64,
    pub stats: Stats,
    pub shape: Shape,
    pub difficulty: String,
    pub bbox: Option<BBox>,
    pub start: Option<TPt>,
    pub points: usize,
    pub wpts: usize,
}

impl Route {
    pub fn meta(&self) -> RouteMeta {
        let s = stats(&self.pts);
        let prof = profile(&self.pts, 200);
        let sh = shape(&self.pts);
        RouteMeta {
            id: self.id.clone(),
            name: self.name.clone(),
            source: self.source.clone(),
            created_ms: self.created_ms,
            difficulty: difficulty(s.distance, s.gain, steepest(&prof, 400.0)).to_string(),
            stats: s,
            shape: sh,
            bbox: BBox::of(&self.pts),
            start: self.pts.first().copied(),
            points: self.pts.len(),
            wpts: self.wpts.len(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pack {
    pub id: String,
    pub name: String,
    pub bbox: BBox,
    pub zmax: u8,
    /// hiking (map, terrain shading and contours) or basic (map only)
    pub kind: String,
    pub tiles: u64,
    pub bytes: u64,
    pub created_ms: i64,
    pub updated_ms: i64,
    /// map data version (the OpenFreeMap build it came from)
    #[serde(default)]
    pub version: String,
    /// downloading, ready, partial
    pub status: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// your pace against the standard estimate (1.0 = standard; 1.2 = 20% slower)
    pub pace: f64,
    pub imperial: bool,
    pub view: Option<(f64, f64, f64)>,
    pub onboarded: bool,
    pub hikes_learned: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { pace: 1.0, imperial: false, view: None, onboarded: false, hikes_learned: 0 }
    }
}

/// A hike being recorded, saved as it goes so it survives the app being closed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    pub started_ms: i64,
    pub pts: Vec<TPt>,
    pub spots: Vec<Wpt>,
    /// the route being followed, if any
    pub route_id: Option<String>,
}

pub struct Library {
    pub dir: PathBuf,
}

pub fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

impl Library {
    pub fn new(dir: PathBuf) -> Library {
        let _ = std::fs::create_dir_all(dir.join("routes"));
        Library { dir }
    }

    fn route_path(&self, id: &str) -> PathBuf {
        self.dir.join("routes").join(format!("{id}.json"))
    }

    pub fn routes(&self) -> Vec<RouteMeta> {
        let mut out: Vec<RouteMeta> = std::fs::read_dir(self.dir.join("routes"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| read_json::<Route>(&e.path()))
            .map(|r| r.meta())
            .collect();
        out.sort_by(|a, b| b.created_ms.cmp(&a.created_ms));
        out
    }

    pub fn route(&self, id: &str) -> Result<Route, String> {
        if !safe_id(id) {
            return Err("That route couldn't be found.".into());
        }
        read_json(&self.route_path(id)).ok_or_else(|| "That route couldn't be found.".to_string())
    }

    pub fn save_route(&self, r: &Route) -> Result<(), String> {
        if !safe_id(&r.id) {
            return Err("bad id".into());
        }
        write_atomic(&self.route_path(&r.id), &serde_json::to_vec(r).map_err(|e| e.to_string())?)
    }

    pub fn delete_route(&self, id: &str) -> Result<(), String> {
        if !safe_id(id) {
            return Err("bad id".into());
        }
        let _ = std::fs::remove_file(self.route_path(id));
        Ok(())
    }

    pub fn packs(&self) -> Vec<Pack> {
        read_json(&self.dir.join("packs.json")).unwrap_or_default()
    }
    pub fn save_packs(&self, p: &[Pack]) -> Result<(), String> {
        write_atomic(&self.dir.join("packs.json"), &serde_json::to_vec(p).map_err(|e| e.to_string())?)
    }
    pub fn pack_db_path(&self, id: &str) -> PathBuf {
        self.dir.join("maps").join(format!("{id}.db"))
    }

    pub fn settings(&self) -> Settings {
        read_json(&self.dir.join("settings.json")).unwrap_or_default()
    }
    pub fn save_settings(&self, s: &Settings) -> Result<(), String> {
        write_atomic(&self.dir.join("settings.json"), &serde_json::to_vec(s).map_err(|e| e.to_string())?)
    }

    pub fn recording(&self) -> Option<Recording> {
        read_json(&self.dir.join("recording.json"))
    }
    pub fn save_recording(&self, r: Option<&Recording>) -> Result<(), String> {
        let p = self.dir.join("recording.json");
        match r {
            Some(r) => write_atomic(&p, &serde_json::to_vec(r).map_err(|e| e.to_string())?),
            None => {
                let _ = std::fs::remove_file(p);
                Ok(())
            }
        }
    }
}

/// Drops GPS points that add nothing: duplicates, jumps faster than 50 km/h, and points
/// closer than `min_m` to the previous kept point.
pub fn clean_track(pts: &[TPt], min_m: f64) -> Vec<TPt> {
    let mut out: Vec<TPt> = Vec::with_capacity(pts.len());
    for p in pts.iter().filter(|p| p.valid()) {
        if let Some(last) = out.last() {
            let d = crate::geo::dist(last, p);
            if d < min_m {
                continue;
            }
            if let (Some(ta), Some(tb)) = (last.t, p.t) {
                let dt = (tb - ta) as f64 / 1000.0;
                if dt <= 0.0 || d / dt > 14.0 {
                    continue;
                }
            }
        }
        out.push(*p);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_round_trip() {
        let dir = std::env::temp_dir().join(format!("tk-lib-{}", std::process::id()));
        let lib = Library::new(dir.clone());
        let r = Route { id: "r1".into(), name: "Kestrel".into(), desc: String::new(), source: "gpx".into(),
            pts: (0..30).map(|i| TPt::with_ele(54.0 + 0.001 * i as f64, -3.0, 100.0 + 8.0 * i as f64)).collect(), wpts: vec![], created_ms: 5 };
        lib.save_route(&r).unwrap();
        assert_eq!(lib.route("r1").unwrap(), r);
        assert!(lib.route("../x").is_err());
        let m = lib.routes();
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].shape, Shape::OneWay);
        assert!(m[0].stats.gain > 200.0);
        let mut s = lib.settings();
        assert_eq!(s.pace, 1.0);
        s.pace = 1.2;
        lib.save_settings(&s).unwrap();
        assert_eq!(lib.settings().pace, 1.2);
        lib.save_recording(Some(&Recording { started_ms: 1, ..Default::default() })).unwrap();
        assert_eq!(lib.recording().unwrap().started_ms, 1);
        lib.save_recording(None).unwrap();
        assert!(lib.recording().is_none());
        lib.delete_route("r1").unwrap();
        assert!(lib.routes().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn cleans_tracks() {
        let mut v = vec![TPt { lat: 54.0, lon: -3.0, ele: None, t: Some(0) }];
        v.push(TPt { lat: 54.00001, lon: -3.0, ele: None, t: Some(1000) }); // 1 m: dropped
        v.push(TPt { lat: 54.001, lon: -3.0, ele: None, t: Some(60_000) }); // 111 m in a minute: kept
        v.push(TPt { lat: 54.1, lon: -3.0, ele: None, t: Some(61_000) }); // 11 km in a second: dropped
        v.push(TPt { lat: 54.002, lon: -3.0, ele: None, t: Some(120_000) });
        assert_eq!(clean_track(&v, 3.0).len(), 3);
    }
}
