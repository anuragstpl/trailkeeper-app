// A stand-in for the Rust commands when the screens run in a plain browser (design work and
// screen tests on a computer). There are no map tiles here; routes, panels and sheets work.
/* eslint-disable @typescript-eslint/no-explicit-any */

type P = { lat: number; lon: number; ele?: number | null; t?: number | null };

function hav(a: P, b: P): number {
  const R = 6371008.8;
  const la1 = (a.lat * Math.PI) / 180;
  const la2 = (b.lat * Math.PI) / 180;
  const h = Math.sin((la2 - la1) / 2) ** 2 + Math.cos(la1) * Math.cos(la2) * Math.sin(((b.lon - a.lon) * Math.PI) / 360) ** 2;
  return 2 * R * Math.asin(Math.min(1, Math.sqrt(h)));
}

/** A switchback climb and back down the same way. */
function sampleRoute(): P[] {
  const up: P[] = [];
  let lat = 54.4402;
  let lon = -3.0731;
  for (let i = 0; i <= 120; i++) {
    const f = i / 120;
    lat += 0.00028 + 0.00012 * Math.sin(i / 5);
    lon += 0.00035 * Math.sin(i / 7) + 0.00012;
    const ele = 1803 + 1056 * (f < 0.15 ? f * 0.4 : 0.06 + (f - 0.15) * 1.1) - 40 * Math.sin(f * 9);
    up.push({ lat, lon, ele: Math.min(2859, ele) });
  }
  const back = up.slice(0, -1).reverse().map((p) => ({ ...p, lon: p.lon + 0.00003 }));
  return [...up, ...back];
}

function stats(pts: P[]) {
  let d = 0;
  let gain = 0;
  let loss = 0;
  let pivot = pts[0]?.ele ?? 0;
  for (let i = 1; i < pts.length; i++) {
    d += hav(pts[i - 1], pts[i]);
    const e = pts[i].ele ?? pivot;
    if (e - pivot >= 3) {
      gain += e - pivot;
      pivot = e;
    } else if (pivot - e >= 3) {
      loss += pivot - e;
      pivot = e;
    }
  }
  const eles = pts.map((p) => p.ele).filter((e): e is number => e != null);
  const times = pts.map((p) => p.t).filter((t): t is number => t != null);
  return {
    distance: d,
    gain,
    loss,
    highest: eles.length ? Math.max(...eles) : null,
    lowest: eles.length ? Math.min(...eles) : null,
    elapsedMs: times.length > 1 ? times[times.length - 1] - times[0] : null,
    movingMs: times.length > 1 ? (times[times.length - 1] - times[0]) * 0.86 : null,
    hasEle: eles.length > 0,
  };
}

function profile(pts: P[], n = 200): [number, number][] {
  const cum = [0];
  for (let i = 1; i < pts.length; i++) cum.push(cum[i - 1] + hav(pts[i - 1], pts[i]));
  const total = cum[cum.length - 1];
  const out: [number, number][] = [];
  let j = 0;
  for (let k = 0; k < n; k++) {
    const d = (total * k) / (n - 1);
    while (j < cum.length - 2 && cum[j + 1] < d) j++;
    out.push([d, pts[j].ele ?? 0]);
  }
  return out;
}

export function mockBackend(): (cmd: string, args?: Record<string, unknown>) => Promise<unknown> {
  const sample = new URLSearchParams(location.search).get("sample");
  const routes: any[] = [];
  const packs: any[] = [];
  const settings: any = { pace: 1.0, imperial: false, view: null, onboarded: true, hikesLearned: 0 };
  let recording: any = null;
  let active: any = null;
  const now = Date.now();
  const mkRoute = (id: string, name: string, source: string, pts: P[], wpts: any[], created: number) => ({ id, name, desc: "", source, pts, wpts, createdMs: created });
  if (sample) {
    const pts = sampleRoute();
    const top = pts[120];
    routes.push(
      mkRoute("r1", "Kestrel Ridge Trail", "gpx", pts, [
        { lat: pts[38].lat + 0.0002, lon: pts[38].lon, name: "Spring", note: "Last water on the way up", kind: "water" },
        { lat: pts[72].lat, lon: pts[72].lon + 0.0002, name: "Viewpoint", note: "Steepest part starts here", kind: "view" },
        { lat: top.lat, lon: top.lon, name: "Kestrel Top", note: "Head back by 16:30 to finish in daylight", kind: "peak" },
      ], now - 86400000 * 2),
      mkRoute("t1", "Morning loop by the lake", "recorded", sampleRoute().slice(0, 60).map((p, i) => ({ ...p, lat: p.lat - 0.02, t: now - 86400000 * 9 + i * 45000 })), [], now - 86400000 * 9),
    );
    packs.push(
      { id: "m1", name: "Kestrel Ridge & valley", bbox: { west: -3.12, south: 54.42, east: -3.0, north: 54.5 }, zmax: 14, kind: "hiking", tiles: 820, bytes: 46e6, createdMs: now, updatedMs: now, version: "x", status: "ready" },
      { id: "m2", name: "Lake District, UK", bbox: { west: -3.4, south: 54.3, east: -2.8, north: 54.7 }, zmax: 14, kind: "hiking", tiles: 2900, bytes: 182e6, createdMs: now - 86400000 * 40, updatedMs: now - 86400000 * 40, version: "x", status: "partial" },
      { id: "m3", name: "Parvati Valley, India", bbox: { west: 77.3, south: 31.9, east: 77.6, north: 32.1 }, zmax: 14, kind: "hiking", tiles: 2100, bytes: 128e6, createdMs: now - 86400000 * 80, updatedMs: now - 86400000 * 80, version: "x", status: "ready" },
    );
  }
  const meta = (r: any) => {
    const s = stats(r.pts);
    const a = r.pts[0];
    const b = r.pts[r.pts.length - 1];
    const close = a && b && hav(a, b) < 150;
    const shape = !close ? "one-way" : r.id === "r1" ? "out-and-back" : "loop";
    const effort = s.distance / 1000 + s.gain / 100;
    const lats = r.pts.map((p: P) => p.lat);
    const lons = r.pts.map((p: P) => p.lon);
    return {
      id: r.id, name: r.name, source: r.source, createdMs: r.createdMs, stats: s, shape,
      difficulty: effort >= 22 ? "hard" : effort >= 11 ? "moderate" : "easy",
      bbox: r.pts.length ? { west: Math.min(...lons), east: Math.max(...lons), south: Math.min(...lats), north: Math.max(...lats) } : null,
      start: r.pts[0] ?? null, points: r.pts.length, wpts: r.wpts.length,
    };
  };
  const view = () => ({
    routes: routes.map(meta).sort((a, b) => b.createdMs - a.createdMs),
    packs,
    settings,
    recording,
    storage: { maps: packs.reduce((s, p) => s + p.bytes, 0), cache: 82e6 },
    downloading: false,
    active: active?.id ?? null,
  });
  const get = (id: string) => {
    const r = routes.find((x) => x.id === id);
    if (!r) throw new Error("That route couldn't be found.");
    return r;
  };
  const along = (pts: P[], p: P) => {
    let best = [0, Infinity];
    let acc = 0;
    for (let i = 0; i < pts.length; i++) {
      if (i) acc += hav(pts[i - 1], pts[i]);
      const d = hav(pts[i], p);
      if (d < best[1]) best = [acc, d];
    }
    return best;
  };
  const courseInfo = (a: any) => {
    const prof = profile(a.pts);
    const total = prof[prof.length - 1][0];
    const topI = prof.reduce((b, p, i) => (p[1] > prof[b][1] ? i : b), 0);
    return { id: a.id, name: a.name, total, goalAlong: a.id === "r1" ? prof[topI][0] : total, goalIsTop: a.id === "r1", pts: a.pts, profile: prof };
  };
  return async (cmd, a: any = {}) => {
    switch (cmd) {
      case "state":
        return view();
      case "route": {
        const r = get(a.id);
        return { meta: meta(r), desc: r.desc, pts: r.pts, profile: profile(r.pts), wpts: r.wpts.map((w: any) => { const [d, off] = along(r.pts, w); return { ...w, along: d, off }; }).sort((x: any, y: any) => x.along - y.along) };
      }
      case "import_gpx": {
        const doc = new DOMParser().parseFromString(a.text, "application/xml");
        const pts = [...doc.querySelectorAll("trkpt, rtept")].map((n) => ({ lat: +n.getAttribute("lat")!, lon: +n.getAttribute("lon")!, ele: n.querySelector("ele") ? +n.querySelector("ele")!.textContent! : null }));
        if (pts.length < 2) throw new Error("This GPX file has no route to follow.");
        const r = mkRoute(`r${routes.length + 2}`, doc.querySelector("trk > name, rte > name, metadata > name")?.textContent || "Imported route", "gpx", pts, [], Date.now());
        routes.push(r);
        return meta(r);
      }
      case "fill_heights":
        return meta(get(a.id));
      case "rename_route": {
        const r = get(a.id);
        r.name = a.name;
        return meta(r);
      }
      case "delete_route":
        routes.splice(routes.findIndex((r) => r.id === a.id), 1);
        return view();
      case "export_gpx":
        return "/tmp/route.gpx";
      case "course_start": {
        const r = get(a.id);
        active = { id: r.id, name: r.name, pts: r.pts };
        return courseInfo(active);
      }
      case "course_way_back":
        active = { id: "wayback", name: "Way back to the start", pts: [...a.pts].reverse() };
        return courseInfo(active);
      case "course_current":
        return active ? courseInfo(active) : null;
      case "course_stop":
        active = null;
        return null;
      case "course_progress": {
        const sunset = new Date();
        sunset.setHours(17, 48, 0, 0);
        if (!active) return { progress: null, sunrise: null, sunset: sunset.getTime() };
        const info = courseInfo(active);
        const [d, off] = along(active.pts, a);
        const past = info.goalIsTop && d > info.goalAlong + 30;
        const target = past ? info.total : info.goalAlong;
        const climb = info.profile.filter((p) => p[0] >= d && p[0] <= target).reduce((s, p, i, arr) => s + (i ? Math.max(0, p[1] - arr[i - 1][1]) : 0), 0);
        const eta = ((target - d) / 1000 / 3.1) * 3600000 * settings.pace;
        return { progress: { along: d, off, onRoute: off < 50, toGoal: Math.max(0, target - d), climbLeft: climb, etaMs: eta, goalIsTop: info.goalIsTop && !past, pastGoal: past, toEnd: info.total - d, endEtaMs: ((info.total - d) / 1000 / 3.6) * 3600000 }, sunrise: null, sunset: sunset.getTime() };
      }
      case "rec_save":
        recording = a.rec;
        return null;
      case "rec_finish": {
        const r = mkRoute(`t${routes.length + 2}`, a.name || "My hike", "recorded", a.rec.pts, a.rec.spots, a.rec.startedMs);
        routes.push(r);
        recording = null;
        return meta(r);
      }
      case "set_settings":
        Object.assign(settings, Object.fromEntries(Object.entries(a.patch).filter(([, v]) => v != null)));
        return settings;
      case "pack_estimate": {
        const b = a.bbox;
        const km2 = Math.abs((b.east - b.west) * 111 * Math.cos((((b.north + b.south) / 2) * Math.PI) / 180) * (b.north - b.south) * 111);
        const tiles = Math.round(km2 * 0.9 + 40);
        return { km2, tiles, demTiles: 30, bytes: tiles * 15000 + (a.kind === "hiking" ? 30 * 95000 : 0), tooBig: tiles > 3000 };
      }
      case "pack_download": {
        const p = { id: `m${packs.length + 2}`, name: a.name, bbox: a.bbox, zmax: 14, kind: a.kind, tiles: 400, bytes: 22e6, createdMs: Date.now(), updatedMs: Date.now(), version: "x", status: "ready" };
        packs.unshift(p);
        return p;
      }
      case "pack_cancel":
        return null;
      case "pack_delete":
        packs.splice(packs.findIndex((p) => p.id === a.id), 1);
        return view();
      case "pack_rename": {
        const p = packs.find((x) => x.id === a.id);
        if (p) p.name = a.name;
        return view();
      }
      case "clear_cache":
        return view();
      default:
        throw new Error(`unknown command ${cmd}`);
    }
  };
}
