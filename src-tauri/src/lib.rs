//! Trailkeeper: the app's commands, the `tk` tile protocol the map reads from, and the
//! downloader for offline map areas.
//!
//! Map tiles come from OpenFreeMap (vector, OpenMapTiles schema) and terrain from the AWS
//! open terrain tiles (Terrarium PNG). Saved areas are SQLite files the protocol reads
//! first; tiles seen online go to a size-capped cache. Downloads follow OpenFreeMap's
//! offline rules: at most 3,000 tiles and 50 MB each, 4 requests at a time, our own
//! User-Agent.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::http::{header, Response, StatusCode};
use tauri::{AppHandle, Emitter, Manager, State};
use trailkeeper_core::follow::Progress;
use trailkeeper_core::geo::{tiles as tiles_in, tile_count, BBox, TPt};
use trailkeeper_core::store::{clean_track, safe_id, Library, Pack, Recording, Route, RouteMeta, Settings};
use trailkeeper_core::tiles::{DemTile, TileDb, DEM, VECTOR};
use trailkeeper_core::track::{along, profile, simplify};
use trailkeeper_core::{gpx, learn_pace, sun, Course, Wpt};

const UA: &str = concat!("Trailkeeper/", env!("CARGO_PKG_VERSION"), " (Android/iOS hiking app; +https://anuragstpl.github.io/trailkeeper/)");
const OFM_TILEJSON: &str = "https://tiles.openfreemap.org/planet";
const DEM_URL: &str = "https://s3.amazonaws.com/elevation-tiles-prod/terrarium/{z}/{x}/{y}.png";
const MAX_DOWNLOAD_TILES: u64 = 3000;
const MAX_DOWNLOAD_BYTES: u64 = 50 * 1024 * 1024;
const VECTOR_ZMAX: u8 = 14;
const DEM_ZMIN: u8 = 5;
const DEM_ZMAX: u8 = 12;
const CACHE_MAX: u64 = 300 * 1024 * 1024;

type Res<T> = Result<T, String>;

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn new_id(prefix: &str) -> String {
    let n = now_ms() as u64;
    format!("{prefix}{:x}{:04x}", n, n.wrapping_mul(2654435761) >> 48)
}

struct Tiles {
    packs: Vec<(String, TileDb)>,
    cache: Option<TileDb>,
    inserts: u32,
}

struct Active {
    id: String,
    name: String,
    course: Course,
    last: Option<f64>,
}

struct App {
    lib: Library,
    cache_dir: PathBuf,
    tiles: Mutex<Tiles>,
    vector_url: Mutex<Option<(String, i64)>>,
    active: Mutex<Option<Active>>,
    job: Mutex<Option<Arc<AtomicBool>>>,
    agent: ureq::Agent,
    online_failures: AtomicU64,
}

impl App {
    fn open_packs(&self) {
        let mut t = self.tiles.lock().unwrap();
        let ids: Vec<String> = self.lib.packs().into_iter().map(|p| p.id).collect();
        t.packs.retain(|(id, _)| ids.contains(id));
        for id in ids {
            if !t.packs.iter().any(|(i, _)| *i == id) {
                if let Ok(db) = TileDb::open(&self.lib.pack_db_path(&id)) {
                    t.packs.push((id, db));
                }
            }
        }
    }

    /// The current OpenFreeMap tile URL template (looked up once a day when online).
    fn vector_template(&self) -> Option<String> {
        if let Some((u, at)) = self.vector_url.lock().unwrap().clone() {
            if now_ms() - at < 24 * 3600 * 1000 {
                return Some(u);
            }
        }
        let fetched = (|| -> Option<String> {
            let r = self.agent.get(OFM_TILEJSON).call().ok()?;
            let v: serde_json::Value = r.into_json().ok()?;
            v.get("tiles")?.get(0)?.as_str().map(|s| s.to_string())
        })();
        match fetched {
            Some(u) => {
                *self.vector_url.lock().unwrap() = Some((u.clone(), now_ms()));
                Some(u)
            }
            None => self.vector_url.lock().unwrap().as_ref().map(|(u, _)| u.clone()),
        }
    }

    fn fetch(&self, url: &str) -> Res<Vec<u8>> {
        let r = self.agent.get(url).set("Accept-Encoding", "gzip").call().map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("status {code}"),
            other => other.to_string(),
        })?;
        let mut out = Vec::new();
        r.into_reader().take(8 * 1024 * 1024).read_to_end(&mut out).map_err(|e| e.to_string())?;
        Ok(out)
    }

    fn tile_url(&self, layer: i64, z: u8, x: u32, y: u32) -> Option<String> {
        let t = if layer == VECTOR { self.vector_template()? } else { DEM_URL.to_string() };
        Some(t.replace("{z}", &z.to_string()).replace("{x}", &x.to_string()).replace("{y}", &y.to_string()))
    }

    fn find_tile(&self, layer: i64, z: u8, x: u32, y: u32) -> Option<Vec<u8>> {
        let t = self.tiles.lock().unwrap();
        for (_, db) in &t.packs {
            if let Some(d) = db.get(layer, z, x, y) {
                return Some(d);
            }
        }
        if let Some(c) = &t.cache {
            if let Some(d) = c.get(layer, z, x, y) {
                c.touch(layer, z, x, y, now_ms());
                return Some(d);
            }
        }
        None
    }

    fn cache_tile(&self, layer: i64, z: u8, x: u32, y: u32, data: &[u8]) {
        let mut t = self.tiles.lock().unwrap();
        if let Some(c) = &t.cache {
            let _ = c.put(layer, z, x, y, data, now_ms());
        }
        t.inserts += 1;
        if t.inserts % 400 == 0 {
            if let Some(c) = &t.cache {
                c.trim(CACHE_MAX);
            }
        }
    }

    /// Fills missing heights from terrain tiles already on the phone (no download).
    fn heights_from_dem(&self, pts: &mut [TPt], replace: bool) -> bool {
        let mut grids: HashMap<(u32, u32), Option<DemTile>> = HashMap::new();
        let z = DEM_ZMAX;
        let mut any = false;
        for p in pts.iter_mut() {
            if p.ele.is_some() && !replace {
                continue;
            }
            let (_, x, y) = trailkeeper_core::tiles::dem_tile_for(p, z);
            let g = grids.entry((x, y)).or_insert_with(|| self.find_tile(DEM, z, x, y).and_then(|b| DemTile::decode(&b)));
            if let Some(g) = g {
                if let Some(h) = g.sample(z, x, y, p) {
                    p.ele = Some(h);
                    any = true;
                }
            }
        }
        any
    }
}

fn gunzip(data: Vec<u8>) -> Vec<u8> {
    if data.len() > 2 && data[0] == 0x1f && data[1] == 0x8b {
        let mut out = Vec::with_capacity(data.len() * 3);
        if flate2::read::GzDecoder::new(&data[..]).read_to_end(&mut out).is_ok() {
            return out;
        }
    }
    data
}

// ---- The tile protocol: tk://localhost/{v|d}/{z}/{x}/{y} --------------------------------------

fn serve_tile(app: &App, path: &str) -> Response<Vec<u8>> {
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    let reply = |status: StatusCode, ctype: &str, body: Vec<u8>| {
        Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, ctype)
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .header(header::CACHE_CONTROL, "no-store")
            .body(body)
            .unwrap()
    };
    if parts.len() != 4 {
        return reply(StatusCode::NOT_FOUND, "text/plain", Vec::new());
    }
    let layer = match parts[0] {
        "v" => VECTOR,
        "d" => DEM,
        _ => return reply(StatusCode::NOT_FOUND, "text/plain", Vec::new()),
    };
    let (Ok(z), Ok(x), Ok(y)) = (parts[1].parse::<u8>(), parts[2].parse::<u32>(), parts[3].trim_end_matches(".png").trim_end_matches(".pbf").parse::<u32>()) else {
        return reply(StatusCode::NOT_FOUND, "text/plain", Vec::new());
    };
    if z > 20 || x >= (1u32 << z.min(31)) || y >= (1u32 << z.min(31)) {
        return reply(StatusCode::NOT_FOUND, "text/plain", Vec::new());
    }
    let ctype = if layer == VECTOR { "application/x-protobuf" } else { "image/png" };
    if let Some(d) = app.find_tile(layer, z, x, y) {
        return reply(StatusCode::OK, ctype, if layer == VECTOR { gunzip(d) } else { d });
    }
    let max_z = if layer == VECTOR { VECTOR_ZMAX } else { DEM_ZMAX };
    if z > max_z {
        return reply(StatusCode::NO_CONTENT, ctype, Vec::new());
    }
    // not on the phone: fetch it if there is a connection (and remember it for later)
    if app.online_failures.load(Ordering::Relaxed) > 6 && now_ms() % 20_000 > 2_000 {
        return reply(StatusCode::NOT_FOUND, ctype, Vec::new());
    }
    match app.tile_url(layer, z, x, y).map(|u| app.fetch(&u)) {
        Some(Ok(d)) => {
            app.online_failures.store(0, Ordering::Relaxed);
            app.cache_tile(layer, z, x, y, &d);
            reply(StatusCode::OK, ctype, if layer == VECTOR { gunzip(d) } else { d })
        }
        Some(Err(e)) if e.starts_with("status 404") || e.starts_with("status 204") => reply(StatusCode::NO_CONTENT, ctype, Vec::new()),
        _ => {
            app.online_failures.fetch_add(1, Ordering::Relaxed);
            reply(StatusCode::NOT_FOUND, ctype, Vec::new())
        }
    }
}

// ---- Views ----------------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Storage {
    maps: u64,
    cache: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct View {
    routes: Vec<RouteMeta>,
    packs: Vec<Pack>,
    settings: Settings,
    recording: Option<Recording>,
    storage: Storage,
    downloading: bool,
    active: Option<String>,
}

fn view(app: &App) -> View {
    let packs = app.lib.packs();
    let cache = app.tiles.lock().unwrap().cache.as_ref().map(|c| c.size().1).unwrap_or(0);
    View {
        routes: app.lib.routes(),
        storage: Storage { maps: packs.iter().map(|p| p.bytes).sum(), cache },
        packs,
        settings: app.lib.settings(),
        recording: app.lib.recording(),
        downloading: app.job.lock().unwrap().is_some(),
        active: app.active.lock().unwrap().as_ref().map(|a| a.id.clone()),
    }
}

#[tauri::command]
fn state(app: State<App>) -> View {
    view(&app)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WptAlong {
    #[serde(flatten)]
    wpt: Wpt,
    along: f64,
    off: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RouteView {
    meta: RouteMeta,
    desc: String,
    pts: Vec<TPt>,
    profile: Vec<(f64, f64)>,
    wpts: Vec<WptAlong>,
}

fn route_view(r: &Route) -> RouteView {
    let meta = r.meta();
    let al = along(&r.pts, &r.wpts);
    let mut wpts: Vec<WptAlong> = r.wpts.iter().cloned().zip(al).map(|(wpt, (along, off))| WptAlong { wpt, along, off }).collect();
    wpts.sort_by(|a, b| a.along.partial_cmp(&b.along).unwrap_or(std::cmp::Ordering::Equal));
    RouteView { desc: r.desc.clone(), pts: simplify(&r.pts, 3.0), profile: profile(&r.pts, 200), wpts, meta }
}

#[tauri::command]
fn route(app: State<App>, id: String) -> Res<RouteView> {
    Ok(route_view(&app.lib.route(&id)?))
}

#[tauri::command]
fn import_gpx(app: State<App>, text: String, file_name: Option<String>) -> Res<RouteMeta> {
    if text.len() > 40 * 1024 * 1024 {
        return Err("That file is too big to be a route.".into());
    }
    let g = gpx::parse(&text)?;
    let mut pts: Vec<TPt> = g.points();
    if pts.len() > 50_000 {
        let step = pts.len() / 50_000 + 1;
        pts = pts.into_iter().step_by(step).collect();
    }
    if pts.len() < 2 && g.wpts.is_empty() {
        return Err("This GPX file has no route to follow.".into());
    }
    if pts.iter().all(|p| p.ele.is_none()) {
        app.heights_from_dem(&mut pts, false);
    }
    let fallback = file_name.as_deref().map(|f| f.trim_end_matches(".gpx").trim_end_matches(".GPX").replace(['_', '-'], " ")).unwrap_or_else(|| "Imported route".into());
    let name: String = if g.name.trim().is_empty() { fallback } else { g.name.trim().to_string() };
    let r = Route { id: new_id("r"), name: name.chars().take(80).collect(), desc: g.desc, source: "gpx".into(), pts, wpts: g.wpts, created_ms: now_ms() };
    app.lib.save_route(&r)?;
    Ok(r.meta())
}

#[tauri::command]
fn rename_route(app: State<App>, id: String, name: String) -> Res<RouteMeta> {
    let mut r = app.lib.route(&id)?;
    let n = name.trim();
    if !n.is_empty() {
        r.name = n.chars().take(80).collect();
    }
    app.lib.save_route(&r)?;
    Ok(r.meta())
}

#[tauri::command]
fn delete_route(app: State<App>, id: String) -> Res<View> {
    app.lib.delete_route(&id)?;
    let mut a = app.active.lock().unwrap();
    if a.as_ref().is_some_and(|x| x.id == id) {
        *a = None;
    }
    drop(a);
    Ok(view(&app))
}

fn file_stem(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if s.is_empty() { "route".into() } else { s.chars().take(40).collect() }
}

#[tauri::command]
fn export_gpx(app: State<App>, id: String) -> Res<String> {
    let r = app.lib.route(&id)?;
    let d = app.cache_dir.join("share");
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let path = d.join(format!("{}.gpx", file_stem(&r.name)));
    std::fs::write(&path, gpx::write(&r.name, &r.desc, &r.pts, &r.wpts)).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

// ---- Following a route ------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CourseInfo {
    id: String,
    name: String,
    total: f64,
    goal_along: f64,
    goal_is_top: bool,
    pts: Vec<TPt>,
    profile: Vec<(f64, f64)>,
}

fn course_info(a: &Active) -> CourseInfo {
    let c = &a.course;
    CourseInfo {
        id: a.id.clone(),
        name: a.name.clone(),
        total: c.total,
        goal_along: c.cum.get(c.goal).copied().unwrap_or(c.total),
        goal_is_top: c.goal_is_top,
        pts: simplify(&c.pts, 3.0),
        profile: c.profile.iter().step_by((c.profile.len() / 200).max(1)).copied().collect(),
    }
}

#[tauri::command]
fn course_start(app: State<App>, id: String) -> Res<CourseInfo> {
    let r = app.lib.route(&id)?;
    if r.pts.len() < 2 {
        return Err("This route has no line to follow.".into());
    }
    let a = Active { id: r.id.clone(), name: r.name.clone(), course: Course::new(r.pts.clone()), last: None };
    let info = course_info(&a);
    *app.active.lock().unwrap() = Some(a);
    Ok(info)
}

/// Back to the start along the way you came (the recorded points, reversed).
#[tauri::command]
fn course_way_back(app: State<App>, pts: Vec<TPt>) -> Res<CourseInfo> {
    let mut pts = clean_track(&pts, 3.0);
    if pts.len() < 2 {
        return Err("There isn't a recorded path to go back along yet.".into());
    }
    pts.reverse();
    let a = Active { id: "wayback".into(), name: "Way back to the start".into(), course: Course::new(pts), last: None };
    let info = course_info(&a);
    *app.active.lock().unwrap() = Some(a);
    Ok(info)
}

#[tauri::command]
fn course_current(app: State<App>) -> Option<CourseInfo> {
    app.active.lock().unwrap().as_ref().map(course_info)
}

#[tauri::command]
fn course_stop(app: State<App>) {
    *app.active.lock().unwrap() = None;
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Live {
    progress: Option<Progress>,
    sunrise: Option<i64>,
    sunset: Option<i64>,
}

#[tauri::command]
fn course_progress(app: State<App>, lat: f64, lon: f64, accuracy: f64, now: i64) -> Live {
    let p = TPt::new(lat, lon);
    let pace = app.lib.settings().pace;
    let progress = app.active.lock().unwrap().as_mut().map(|a| {
        let g = a.course.progress(&p, a.last, accuracy, pace);
        if g.on_route {
            a.last = Some(g.along);
        }
        g
    });
    let (sunrise, sunset) = match sun::rise_set(now, lat, lon) {
        Some((r, s)) => (Some(r), Some(s)),
        None => (None, None),
    };
    Live { progress, sunrise, sunset }
}

#[tauri::command]
fn sun_times(lat: f64, lon: f64, now: i64) -> Option<(i64, i64)> {
    sun::rise_set(now, lat, lon)
}

// ---- Recording a hike -------------------------------------------------------------------------

#[tauri::command]
fn rec_save(app: State<App>, rec: Option<Recording>) -> Res<()> {
    app.lib.save_recording(rec.as_ref())
}

#[tauri::command]
fn rec_finish(app: State<App>, name: String, rec: Recording) -> Res<RouteMeta> {
    let mut pts = clean_track(&rec.pts, 3.0);
    if pts.len() < 2 {
        app.lib.save_recording(None)?;
        return Err("Not enough of a track was recorded to save.".into());
    }
    // terrain heights are steadier than GPS heights for climb; GPS fills the gaps
    let gps: Vec<Option<f64>> = pts.iter().map(|p| p.ele).collect();
    if !app.heights_from_dem(&mut pts, true) {
        for (p, e) in pts.iter_mut().zip(gps) {
            p.ele = e;
        }
    }
    let n = name.trim();
    let started = rec.started_ms;
    let r = Route {
        id: new_id("t"),
        name: if n.is_empty() { "My hike".into() } else { n.chars().take(80).collect() },
        desc: String::new(),
        source: "recorded".into(),
        pts,
        wpts: rec.spots,
        created_ms: if started > 0 { started } else { now_ms() },
    };
    app.lib.save_route(&r)?;
    app.lib.save_recording(None)?;
    // learn the walker's pace from hikes of 20 minutes or more
    let m = r.meta();
    if let Some(moving) = m.stats.moving_ms {
        if moving >= 20 * 60_000 && m.stats.distance >= 1500.0 {
            let mut s = app.lib.settings();
            s.pace = learn_pace(s.pace, &r.pts, moving);
            s.hikes_learned += 1;
            let _ = app.lib.save_settings(&s);
        }
    }
    Ok(m)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SettingsPatch {
    imperial: Option<bool>,
    view: Option<(f64, f64, f64)>,
    onboarded: Option<bool>,
    pace: Option<f64>,
}

#[tauri::command]
fn set_settings(app: State<App>, patch: SettingsPatch) -> Res<Settings> {
    let mut s = app.lib.settings();
    if let Some(v) = patch.imperial {
        s.imperial = v;
    }
    if let Some(v) = patch.view {
        if v.0.is_finite() && v.1.is_finite() && v.2.is_finite() {
            s.view = Some(v);
        }
    }
    if let Some(v) = patch.onboarded {
        s.onboarded = v;
    }
    if let Some(v) = patch.pace {
        if v.is_finite() {
            s.pace = v.clamp(0.6, 2.0);
        }
    }
    app.lib.save_settings(&s)?;
    Ok(s)
}

// ---- Offline map areas --------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Estimate {
    km2: f64,
    tiles: u64,
    dem_tiles: u64,
    bytes: u64,
    too_big: bool,
}

fn estimate_for(b: &BBox, kind: &str) -> Estimate {
    let tiles = tile_count(b, 0, VECTOR_ZMAX);
    let dem = if kind == "hiking" { tile_count(b, DEM_ZMIN, DEM_ZMAX) } else { 0 };
    // vector tiles average ~15 KB in hill country; terrain tiles ~95 KB
    let bytes = tiles * 15_000 + dem * 95_000;
    Estimate { km2: b.area_km2(), tiles, dem_tiles: dem, bytes, too_big: tiles > MAX_DOWNLOAD_TILES || tiles * 15_000 > MAX_DOWNLOAD_BYTES }
}

#[tauri::command]
fn pack_estimate(bbox: BBox, kind: String) -> Res<Estimate> {
    if !bbox.valid() {
        return Err("Choose an area on the map.".into());
    }
    Ok(estimate_for(&bbox, &kind))
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct PackEvent {
    id: String,
    done: u64,
    total: u64,
    bytes: u64,
    status: String,
    message: String,
}

#[tauri::command]
fn pack_download(handle: AppHandle, app: State<App>, bbox: BBox, name: String, kind: String, id: Option<String>) -> Res<Pack> {
    if !bbox.valid() {
        return Err("Choose an area on the map.".into());
    }
    let est = estimate_for(&bbox, &kind);
    if est.too_big {
        return Err("That area is too big for one download. Make the box smaller, or save it as two areas.".into());
    }
    let mut job = app.job.lock().unwrap();
    if job.is_some() {
        return Err("Another map is downloading. Wait for it to finish first.".into());
    }
    let template = app.vector_template().ok_or("No connection: connect to Wi-Fi or data to download maps.")?;
    let version = template.split('/').rev().nth(3).unwrap_or("").to_string();
    let mut packs = app.lib.packs();
    let id = match id {
        Some(i) if safe_id(&i) && packs.iter().any(|p| p.id == i) => i,
        _ => new_id("m"),
    };
    let now = now_ms();
    let pack = Pack {
        id: id.clone(),
        name: { let n = name.trim(); if n.is_empty() { "Saved area".into() } else { n.chars().take(60).collect() } },
        bbox,
        zmax: VECTOR_ZMAX,
        kind: if kind == "basic" { "basic".into() } else { "hiking".into() },
        tiles: 0,
        bytes: 0,
        created_ms: packs.iter().find(|p| p.id == id).map(|p| p.created_ms).unwrap_or(now),
        updated_ms: now,
        version,
        status: "downloading".into(),
    };
    packs.retain(|p| p.id != id);
    packs.insert(0, pack.clone());
    app.lib.save_packs(&packs)?;
    let cancel = Arc::new(AtomicBool::new(false));
    *job = Some(cancel.clone());
    drop(job);
    let db_path = app.lib.pack_db_path(&id);
    let handle2 = handle.clone();
    std::thread::spawn(move || {
        let app = handle2.state::<App>();
        let result = download(&app, &handle2, &pack, &db_path, &template, &cancel);
        let mut packs = app.lib.packs();
        let (status, message) = match &result {
            Ok(()) => ("ready", String::new()),
            Err(e) if cancel.load(Ordering::Relaxed) => ("cancelled", e.clone()),
            Err(e) => ("partial", e.clone()),
        };
        let size = TileDb::open(&db_path).map(|d| d.size()).unwrap_or((0, 0));
        if status == "cancelled" && pack.created_ms == pack.updated_ms {
            packs.retain(|p| p.id != pack.id);
            app.tiles.lock().unwrap().packs.retain(|(i, _)| *i != pack.id);
            let _ = std::fs::remove_file(&db_path);
            for ext in ["db-wal", "db-shm"] {
                let _ = std::fs::remove_file(db_path.with_extension(ext));
            }
        } else if let Some(p) = packs.iter_mut().find(|p| p.id == pack.id) {
            p.status = if status == "cancelled" { "partial".into() } else { status.into() };
            p.tiles = size.0;
            p.bytes = size.1;
        }
        let _ = app.lib.save_packs(&packs);
        app.open_packs();
        *app.job.lock().unwrap() = None;
        let _ = handle2.emit("pack", PackEvent { id: pack.id.clone(), done: size.0, total: size.0, bytes: size.1, status: status.into(), message });
    });
    Ok(pack_for(&app, &id))
}

fn pack_for(app: &App, id: &str) -> Pack {
    app.lib.packs().into_iter().find(|p| p.id == id).expect("pack just saved")
}

fn download(app: &App, handle: &AppHandle, pack: &Pack, db_path: &std::path::Path, template: &str, cancel: &AtomicBool) -> Res<()> {
    let db = TileDb::open(db_path)?;
    let mut work: Vec<(i64, u8, u32, u32)> = tiles_in(&pack.bbox, 0, VECTOR_ZMAX).into_iter().map(|(z, x, y)| (VECTOR, z, x, y)).collect();
    if pack.kind == "hiking" {
        work.extend(tiles_in(&pack.bbox, DEM_ZMIN, DEM_ZMAX).into_iter().map(|(z, x, y)| (DEM, z, x, y)));
    }
    let fresh_version = db.meta("version").as_deref() != Some(pack.version.as_str());
    if !fresh_version {
        work.retain(|&(l, z, x, y)| !db.has(l, z, x, y));
    }
    db.set_meta("version", &pack.version);
    drop(db);
    let total = work.len() as u64;
    let queue = Arc::new(Mutex::new(work));
    let done = Arc::new(AtomicU64::new(0));
    let vbytes = Arc::new(AtomicU64::new(0));
    let failures = Arc::new(AtomicU64::new(0));
    let results: Arc<Mutex<Vec<(i64, u8, u32, u32, Vec<u8>)>>> = Arc::new(Mutex::new(Vec::new()));
    let template = template.to_string();
    let stop_reason: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    std::thread::scope(|s| {
        for _ in 0..4 {
            let (queue, done, vbytes, failures, results, stop_reason) = (queue.clone(), done.clone(), vbytes.clone(), failures.clone(), results.clone(), stop_reason.clone());
            let template = template.clone();
            s.spawn(move || loop {
                if cancel.load(Ordering::Relaxed) || stop_reason.lock().unwrap().is_some() {
                    return;
                }
                let Some((l, z, x, y)) = queue.lock().unwrap().pop() else { return };
                let url = if l == VECTOR { template.clone() } else { DEM_URL.to_string() }
                    .replace("{z}", &z.to_string())
                    .replace("{x}", &x.to_string())
                    .replace("{y}", &y.to_string());
                let mut tries = 0;
                loop {
                    match app.fetch(&url) {
                        Ok(d) => {
                            if l == VECTOR && vbytes.fetch_add(d.len() as u64, Ordering::Relaxed) + d.len() as u64 > MAX_DOWNLOAD_BYTES {
                                *stop_reason.lock().unwrap() = Some("This area has more map data than one download allows (50 MB). Save a smaller area for the rest.".into());
                            }
                            results.lock().unwrap().push((l, z, x, y, d));
                            break;
                        }
                        Err(e) if e.starts_with("status 404") || e.starts_with("status 204") => break,
                        Err(_) if tries < 2 => {
                            tries += 1;
                            std::thread::sleep(Duration::from_millis(800 * tries));
                        }
                        Err(_) => {
                            failures.fetch_add(1, Ordering::Relaxed);
                            break;
                        }
                    }
                }
                done.fetch_add(1, Ordering::Relaxed);
            });
        }
        // the writer: saves tiles in batches and reports progress
        let db = TileDb::open(db_path);
        let mut last_emit = 0i64;
        loop {
            std::thread::sleep(Duration::from_millis(250));
            let batch: Vec<_> = std::mem::take(&mut *results.lock().unwrap());
            if let Ok(db) = &db {
                db.begin();
                for (l, z, x, y, d) in &batch {
                    let _ = db.put(*l, *z, *x, *y, d, 0);
                }
                db.commit();
            }
            let d = done.load(Ordering::Relaxed);
            let finished = d >= total || cancel.load(Ordering::Relaxed) || stop_reason.lock().unwrap().is_some() || (queue.lock().unwrap().is_empty() && results.lock().unwrap().is_empty() && d >= total);
            if now_ms() - last_emit > 400 || finished {
                last_emit = now_ms();
                let _ = handle.emit("pack", PackEvent { id: pack.id.clone(), done: d, total, bytes: vbytes.load(Ordering::Relaxed), status: "downloading".into(), message: String::new() });
            }
            if finished {
                break;
            }
            if failures.load(Ordering::Relaxed) > 40 && failures.load(Ordering::Relaxed) * 4 > d {
                *stop_reason.lock().unwrap() = Some("The connection dropped. Tap Update to finish this map when you're back online.".into());
            }
        }
    });
    // anything the workers fetched after the writer stopped
    if let Ok(db) = TileDb::open(db_path) {
        let batch: Vec<_> = std::mem::take(&mut *results.lock().unwrap());
        db.begin();
        for (l, z, x, y, d) in &batch {
            let _ = db.put(*l, *z, *x, *y, d, 0);
        }
        db.commit();
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Download stopped.".into());
    }
    if let Some(r) = stop_reason.lock().unwrap().clone() {
        return Err(r);
    }
    let f = failures.load(Ordering::Relaxed);
    if f > 0 {
        return Err(format!("{f} map pieces didn't download. Tap Update to try them again."));
    }
    Ok(())
}

#[tauri::command]
fn pack_cancel(app: State<App>) {
    if let Some(c) = app.job.lock().unwrap().as_ref() {
        c.store(true, Ordering::Relaxed);
    }
}

#[tauri::command]
fn pack_delete(app: State<App>, id: String) -> Res<View> {
    if !safe_id(&id) {
        return Err("bad id".into());
    }
    if app.job.lock().unwrap().is_some() && app.lib.packs().iter().any(|p| p.id == id && p.status == "downloading") {
        return Err("Stop the download first.".into());
    }
    let mut packs = app.lib.packs();
    packs.retain(|p| p.id != id);
    app.lib.save_packs(&packs)?;
    app.tiles.lock().unwrap().packs.retain(|(i, _)| *i != id);
    let p = app.lib.pack_db_path(&id);
    let _ = std::fs::remove_file(&p);
    for ext in ["db-wal", "db-shm"] {
        let _ = std::fs::remove_file(p.with_extension(ext));
    }
    Ok(view(&app))
}

#[tauri::command]
fn pack_rename(app: State<App>, id: String, name: String) -> Res<View> {
    let mut packs = app.lib.packs();
    if let Some(p) = packs.iter_mut().find(|p| p.id == id) {
        let n = name.trim();
        if !n.is_empty() {
            p.name = n.chars().take(60).collect();
        }
    }
    app.lib.save_packs(&packs)?;
    Ok(view(&app))
}

#[tauri::command]
fn clear_cache(app: State<App>) -> Res<View> {
    if let Some(c) = &app.tiles.lock().unwrap().cache {
        c.trim(0);
    }
    Ok(view(&app))
}

/// Heights along a route from terrain tiles on the phone (after its map area is saved).
#[tauri::command]
fn fill_heights(app: State<App>, id: String) -> Res<RouteMeta> {
    let mut r = app.lib.route(&id)?;
    if app.heights_from_dem(&mut r.pts, false) {
        app.lib.save_route(&r)?;
    }
    Ok(r.meta())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_mobilekit::init())
        .register_asynchronous_uri_scheme_protocol("tk", |ctx, request, responder| {
            let handle = ctx.app_handle().clone();
            let path = request.uri().path().to_string();
            std::thread::spawn(move || {
                let app = handle.state::<App>();
                responder.respond(serve_tile(&app, &path));
            });
        })
        .setup(|app| {
            let p = app.path();
            let data = p.app_data_dir().unwrap_or_else(|_| std::env::temp_dir().join("trailkeeper"));
            let cache_dir = p.app_cache_dir().unwrap_or_else(|_| data.join("cache"));
            let _ = std::fs::create_dir_all(&cache_dir);
            let lib = Library::new(data.clone());
            let cache = TileDb::open(&cache_dir.join("tiles.db")).ok();
            let agent = ureq::AgentBuilder::new()
                .user_agent(UA)
                .timeout_connect(Duration::from_secs(8))
                .timeout(Duration::from_secs(25))
                .max_idle_connections_per_host(6)
                .build();
            let state = App {
                lib,
                cache_dir,
                tiles: Mutex::new(Tiles { packs: Vec::new(), cache, inserts: 0 }),
                vector_url: Mutex::new(None),
                active: Mutex::new(None),
                job: Mutex::new(None),
                agent,
                online_failures: AtomicU64::new(0),
            };
            // a download cut short by the app closing is left as a partial map
            let mut packs = state.lib.packs();
            let mut changed = false;
            for p in packs.iter_mut().filter(|p| p.status == "downloading") {
                p.status = "partial".into();
                changed = true;
            }
            if changed {
                let _ = state.lib.save_packs(&packs);
            }
            state.open_packs();
            if let Some(c) = &state.tiles.lock().unwrap().cache {
                c.trim(CACHE_MAX);
            }
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            state,
            route,
            import_gpx,
            rename_route,
            delete_route,
            export_gpx,
            course_start,
            course_way_back,
            course_current,
            course_stop,
            course_progress,
            sun_times,
            rec_save,
            rec_finish,
            set_settings,
            pack_estimate,
            pack_download,
            pack_cancel,
            pack_delete,
            pack_rename,
            clear_cache,
            fill_heights
        ])
        .run(tauri::generate_context!())
        .expect("error while running Trailkeeper");
}
