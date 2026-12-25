//! Reading and writing GPX 1.0/1.1: tracks, routes and waypoints.

use crate::geo::TPt;
use quick_xml::events::Event;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};

/// A named point: a spring, a viewpoint, a spot marked on the way.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wpt {
    pub lat: f64,
    pub lon: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ele: Option<f64>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub note: String,
    /// water, view, peak, hut, camp, danger, flag, spot
    #[serde(default)]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub t: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gpx {
    pub name: String,
    pub desc: String,
    /// Every track segment and route, joined in file order.
    pub segments: Vec<Vec<TPt>>,
    pub wpts: Vec<Wpt>,
}

impl Gpx {
    /// All points of all segments, in order.
    pub fn points(&self) -> Vec<TPt> {
        self.segments.iter().flatten().copied().collect()
    }
}

#[derive(PartialEq, Clone, Copy)]
enum In {
    None,
    Trkpt,
    Rtept,
    Wpt,
}

fn local(name: &[u8]) -> &[u8] {
    match name.iter().rposition(|&c| c == b':') {
        Some(i) => &name[i + 1..],
        None => name,
    }
}

/// Reads a GPX file. Points outside the earth's range are dropped; a file with no
/// points or waypoints at all is an error.
pub fn parse(xml: &str) -> Result<Gpx, String> {
    let mut r = Reader::from_str(xml);
    r.config_mut().trim_text(true);
    let mut g = Gpx::default();
    let mut cur: Vec<TPt> = Vec::new();
    let mut pt = TPt::new(f64::NAN, f64::NAN);
    let mut w = Wpt { lat: 0.0, lon: 0.0, ele: None, name: String::new(), note: String::new(), kind: String::new(), t: None };
    let mut state = In::None;
    let mut path: Vec<Vec<u8>> = Vec::new();
    let mut text = String::new();
    let mut saw_gpx = false;
    loop {
        match r.read_event() {
            Err(e) => return Err(format!("This isn't a GPX file that can be read ({e})")),
            Ok(Event::Eof) => break,
            Ok(ev @ (Event::Start(_) | Event::Empty(_))) => {
                let empty = matches!(ev, Event::Empty(_));
                let e = match &ev {
                    Event::Start(e) | Event::Empty(e) => e,
                    _ => unreachable!(),
                };
                let name = local(e.name().as_ref()).to_vec();
                if name == b"gpx" {
                    saw_gpx = true;
                }
                let attr = |k: &[u8]| -> Option<f64> {
                    e.attributes().flatten().find(|a| local(a.key.as_ref()) == k).and_then(|a| {
                        std::str::from_utf8(&a.value).ok().and_then(|s| s.trim().parse::<f64>().ok())
                    })
                };
                match name.as_slice() {
                    b"trkpt" | b"rtept" => {
                        pt = TPt::new(attr(b"lat").unwrap_or(f64::NAN), attr(b"lon").unwrap_or(f64::NAN));
                        state = if name == b"trkpt" { In::Trkpt } else { In::Rtept };
                        if empty {
                            if pt.valid() {
                                cur.push(pt);
                            }
                            state = In::None;
                        }
                    }
                    b"wpt" => {
                        w = Wpt { lat: attr(b"lat").unwrap_or(f64::NAN), lon: attr(b"lon").unwrap_or(f64::NAN), ele: None, name: String::new(), note: String::new(), kind: String::new(), t: None };
                        state = In::Wpt;
                        if empty {
                            if TPt::new(w.lat, w.lon).valid() {
                                g.wpts.push(w.clone());
                            }
                            state = In::None;
                        }
                    }
                    _ => {}
                }
                if !empty {
                    path.push(name);
                }
                text.clear();
            }
            Ok(Event::Text(t)) => {
                if let Ok(s) = t.unescape() {
                    text.push_str(&s);
                }
            }
            Ok(Event::CData(t)) => text.push_str(&String::from_utf8_lossy(&t)),
            Ok(Event::End(e)) => {
                let name = local(e.name().as_ref()).to_vec();
                path.pop();
                let parent = path.last().map(|p| p.as_slice());
                let v = text.trim();
                match (state, name.as_slice()) {
                    (In::Trkpt | In::Rtept, b"ele") => pt.ele = v.parse().ok().filter(|e: &f64| e.is_finite()),
                    (In::Trkpt | In::Rtept, b"time") => pt.t = parse_time(v),
                    (In::Trkpt | In::Rtept, b"trkpt" | b"rtept") => {
                        if pt.valid() {
                            cur.push(pt);
                        }
                        state = In::None;
                    }
                    (In::Wpt, b"ele") => w.ele = v.parse().ok().filter(|e: &f64| e.is_finite()),
                    (In::Wpt, b"time") => w.t = parse_time(v),
                    (In::Wpt, b"name") => w.name = clip(v, 80),
                    (In::Wpt, b"desc") | (In::Wpt, b"cmt") => {
                        if w.note.is_empty() {
                            w.note = clip(v, 300)
                        }
                    }
                    (In::Wpt, b"sym") | (In::Wpt, b"type") => {
                        if w.kind.is_empty() {
                            w.kind = kind_of(v).to_string()
                        }
                    }
                    (In::Wpt, b"wpt") => {
                        if TPt::new(w.lat, w.lon).valid() {
                            if w.kind.is_empty() {
                                w.kind = kind_of(&w.name).to_string();
                            }
                            g.wpts.push(w.clone());
                        }
                        state = In::None;
                    }
                    (In::None, b"trkseg") | (In::None, b"rte") => {
                        if !cur.is_empty() {
                            g.segments.push(std::mem::take(&mut cur));
                        }
                    }
                    (In::None, b"trk") => {
                        if !cur.is_empty() {
                            g.segments.push(std::mem::take(&mut cur));
                        }
                    }
                    (In::None, b"name") => {
                        if g.name.is_empty() && matches!(parent, Some(b"trk") | Some(b"rte") | Some(b"metadata") | Some(b"gpx")) {
                            g.name = clip(v, 80);
                        }
                    }
                    (In::None, b"desc") => {
                        if g.desc.is_empty() && matches!(parent, Some(b"trk") | Some(b"rte") | Some(b"metadata") | Some(b"gpx")) {
                            g.desc = clip(v, 500);
                        }
                    }
                    _ => {}
                }
                text.clear();
            }
            _ => {}
        }
    }
    if !cur.is_empty() {
        g.segments.push(cur);
    }
    if !saw_gpx {
        return Err("This isn't a GPX file".into());
    }
    if g.segments.iter().all(|s| s.is_empty()) && g.wpts.is_empty() {
        return Err("This GPX file has no track, route or waypoints".into());
    }
    Ok(g)
}

fn clip(s: &str, n: usize) -> String {
    s.chars().filter(|c| !c.is_control() || *c == '\n').take(n).collect()
}

/// A waypoint kind from a GPX symbol or name.
pub fn kind_of(s: &str) -> &'static str {
    let s = s.to_lowercase();
    let has = |w: &[&str]| w.iter().any(|k| s.contains(k));
    if has(&["water", "spring", "drinking", "fountain", "well", "stream"]) {
        "water"
    } else if has(&["summit", "peak", "top", "mountain"]) {
        "peak"
    } else if has(&["view", "scenic", "lookout", "vista"]) {
        "view"
    } else if has(&["hut", "shelter", "lodge", "refuge", "cabin", "bothy"]) {
        "hut"
    } else if has(&["camp", "tent"]) {
        "camp"
    } else if has(&["danger", "caution", "warning", "hazard"]) {
        "danger"
    } else if has(&["parking", "car", "trailhead", "start"]) {
        "start"
    } else {
        "flag"
    }
}

/// ISO 8601 date and time ("2024-06-01T07:12:30Z", "+02:00" offsets, fractions) in ms.
pub fn parse_time(s: &str) -> Option<i64> {
    let s = s.trim();
    let b = s.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let num = |a: usize, n: usize| -> Option<i64> { s.get(a..a + n)?.parse().ok() };
    let (y, mo, d) = (num(0, 4)?, num(5, 2)?, num(8, 2)?);
    let (h, mi, se) = (num(11, 2)?, num(14, 2)?, num(17, 2)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let mut i = 19;
    let mut ms = 0i64;
    if b.get(i) == Some(&b'.') {
        i += 1;
        let st = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let frac = &s[st..i];
        let f = format!("{:0<3}", &frac[..frac.len().min(3)]);
        ms = f.parse().unwrap_or(0);
    }
    let off = match b.get(i) {
        None | Some(b'Z') | Some(b'z') => 0,
        Some(b'+') | Some(b'-') => {
            let sign = if b[i] == b'-' { -1 } else { 1 };
            let oh: i64 = s.get(i + 1..i + 3)?.parse().ok()?;
            let om: i64 = s.get(i + 4..i + 6).and_then(|v| v.parse().ok()).or_else(|| s.get(i + 3..i + 5).and_then(|v| v.parse().ok())).unwrap_or(0);
            sign * (oh * 3600 + om * 60)
        }
        _ => return None,
    };
    let days = days_from_civil(y, mo, d);
    Some(((days * 86400 + h * 3600 + mi * 60 + se) - off) * 1000 + ms)
}

pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn format_time(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let (y, m, d) = civil_from_days(secs.div_euclid(86400));
    let r = secs.rem_euclid(86400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", r / 3600, r % 3600 / 60, r % 60)
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Writes a GPX 1.1 file with one track (or route, when no point has a time) and waypoints.
pub fn write(name: &str, desc: &str, pts: &[TPt], wpts: &[Wpt]) -> String {
    let mut o = String::with_capacity(pts.len() * 90 + 400);
    o.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<gpx version=\"1.1\" creator=\"Trailkeeper\" xmlns=\"http://www.topografix.com/GPX/1/1\">\n");
    o.push_str(&format!("  <metadata><name>{}</name></metadata>\n", esc(name)));
    for w in wpts {
        o.push_str(&format!("  <wpt lat=\"{:.6}\" lon=\"{:.6}\">", w.lat, w.lon));
        if let Some(e) = w.ele {
            o.push_str(&format!("<ele>{e:.1}</ele>"));
        }
        if let Some(t) = w.t {
            o.push_str(&format!("<time>{}</time>", format_time(t)));
        }
        o.push_str(&format!("<name>{}</name>", esc(&w.name)));
        if !w.note.is_empty() {
            o.push_str(&format!("<desc>{}</desc>", esc(&w.note)));
        }
        if !w.kind.is_empty() {
            o.push_str(&format!("<type>{}</type>", esc(&w.kind)));
        }
        o.push_str("</wpt>\n");
    }
    let timed = pts.iter().any(|p| p.t.is_some());
    let (outer, seg, tag) = if timed { ("trk", Some("trkseg"), "trkpt") } else { ("rte", None, "rtept") };
    o.push_str(&format!("  <{outer}><name>{}</name>", esc(name)));
    if !desc.is_empty() {
        o.push_str(&format!("<desc>{}</desc>", esc(desc)));
    }
    o.push('\n');
    if let Some(s) = seg {
        o.push_str(&format!("    <{s}>\n"));
    }
    for p in pts {
        o.push_str(&format!("      <{tag} lat=\"{:.6}\" lon=\"{:.6}\">", p.lat, p.lon));
        if let Some(e) = p.ele {
            o.push_str(&format!("<ele>{e:.1}</ele>"));
        }
        if let Some(t) = p.t {
            o.push_str(&format!("<time>{}</time>", format_time(t)));
        }
        o.push_str(&format!("</{tag}>\n"));
    }
    if let Some(s) = seg {
        o.push_str(&format!("    </{s}>\n"));
    }
    o.push_str(&format!("  </{outer}>\n</gpx>\n"));
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0"?>
<gpx version="1.1" creator="x" xmlns="http://www.topografix.com/GPX/1/1">
 <metadata><name>Ignored &amp; later</name></metadata>
 <wpt lat="54.45" lon="-3.01"><ele>420</ele><name>Spring</name><desc>Last water</desc></wpt>
 <wpt lat="54.46" lon="-3.02"><name>View</name><sym>Scenic Area</sym></wpt>
 <trk><name>Kestrel Ridge</name><trkseg>
  <trkpt lat="54.44" lon="-3.00"><ele>300.5</ele><time>2024-06-01T07:00:00Z</time></trkpt>
  <trkpt lat="54.441" lon="-3.001"><ele>310</ele><time>2024-06-01T07:01:00.500+01:00</time></trkpt>
  <trkpt lat="999" lon="0"/>
 </trkseg><trkseg><trkpt lat="54.442" lon="-3.002"/></trkseg></trk>
</gpx>"#;

    #[test]
    fn reads_and_writes() {
        let g = parse(SAMPLE).unwrap();
        assert_eq!(g.name, "Ignored & later");
        assert_eq!(g.segments.len(), 2);
        assert_eq!(g.points().len(), 3);
        assert_eq!(g.points()[0].ele, Some(300.5));
        assert_eq!(g.points()[0].t, Some(1717225200000));
        assert_eq!(g.points()[1].t, Some(1717225200000 + 60_500 - 3_600_000));
        assert_eq!(g.wpts.len(), 2);
        assert_eq!((g.wpts[0].kind.as_str(), g.wpts[0].note.as_str()), ("water", "Last water"));
        assert_eq!(g.wpts[1].kind, "view");
        let out = write("A <b>", "", &g.points(), &g.wpts);
        let back = parse(&out).unwrap();
        assert_eq!(back.points().len(), 3);
        assert_eq!(back.name, "A <b>");
        assert_eq!(back.points()[0].t, g.points()[0].t);
        assert!(parse("<html></html>").is_err());
        assert!(parse("<gpx></gpx>").is_err());
        assert_eq!(format_time(0), "1970-01-01T00:00:00Z");
        assert_eq!(parse_time("2026-12-25T10:00:00+05:30"), Some(parse_time("2026-12-25T04:30:00Z").unwrap()));
    }
}
