import "@fontsource/archivo/400.css";
import "@fontsource/archivo/500.css";
import "@fontsource/archivo/600.css";
import "@fontsource/archivo/700.css";
import "@fontsource/archivo/800.css";
import "./styles.css";
import { listen } from "@tauri-apps/api/event";
import { fitPoints, initMap, layerOpts, map, onReady, restyle, setGoal, setHeading, setMe, setRoute, setTrack, setWpts, type Pt, type W } from "./map";
import { askLocation, askNotifications, call, inApp, kit, locationPermission, onKit, onMobile, platform, setMock, setupChrome, share, type Fix, type Providers, type TrackState } from "./native";
import { askIfDue, noteGoodMoment } from "./review";

const $ = (id: string) => document.getElementById(id) as HTMLElement;
const esc = (s: string) => s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);

// ---- Types from the Rust side -------------------------------------------------------------------

interface Stats {
  distance: number;
  gain: number;
  loss: number;
  highest: number | null;
  lowest: number | null;
  elapsedMs: number | null;
  movingMs: number | null;
  hasEle: boolean;
}
interface BBox {
  west: number;
  south: number;
  east: number;
  north: number;
}
interface RouteMeta {
  id: string;
  name: string;
  source: string;
  createdMs: number;
  stats: Stats;
  shape: "loop" | "out-and-back" | "one-way";
  difficulty: "easy" | "moderate" | "hard";
  bbox: BBox | null;
  start: Pt | null;
  points: number;
  wpts: number;
}
interface Pack {
  id: string;
  name: string;
  bbox: BBox;
  zmax: number;
  kind: string;
  tiles: number;
  bytes: number;
  createdMs: number;
  updatedMs: number;
  version: string;
  status: string;
}
interface Settings {
  pace: number;
  imperial: boolean;
  view: [number, number, number] | null;
  onboarded: boolean;
  hikesLearned: number;
}
interface Recording {
  startedMs: number;
  pts: Pt[];
  spots: W[];
  routeId: string | null;
}
interface View {
  routes: RouteMeta[];
  packs: Pack[];
  settings: Settings;
  recording: Recording | null;
  storage: { maps: number; cache: number };
  downloading: boolean;
  active: string | null;
}
interface WptAlong extends W {
  along: number;
  off: number;
}
interface RouteView {
  meta: RouteMeta;
  desc: string;
  pts: Pt[];
  profile: [number, number][];
  wpts: WptAlong[];
}
interface CourseInfo {
  id: string;
  name: string;
  total: number;
  goalAlong: number;
  goalIsTop: boolean;
  pts: Pt[];
  profile: [number, number][];
}
interface Progress {
  along: number;
  off: number;
  onRoute: boolean;
  toGoal: number;
  climbLeft: number;
  etaMs: number;
  goalIsTop: boolean;
  pastGoal: boolean;
  toEnd: number;
  endEtaMs: number;
}
interface Live {
  progress: Progress | null;
  sunrise: number | null;
  sunset: number | null;
}
interface Estimate {
  km2: number;
  tiles: number;
  demTiles: number;
  bytes: number;
  tooBig: boolean;
}
interface PackEvent {
  id: string;
  done: number;
  total: number;
  bytes: number;
  status: string;
  message: string;
}

// ---- State ----------------------------------------------------------------------------------------

let V: View;
type Screen = "map" | "routes" | "route" | "maps";
let screen: Screen = "map";
let fix: Fix | null = null;
let heading: number | null = null;
let follow: 0 | 1 | 2 = 0; // 0 free, 1 follow, 2 follow and turn with the compass
let rec: Recording | null = null;
let recDistance = 0;
let course: CourseInfo | null = null;
let live: Live | null = null;
let detail: RouteView | null = null;
let packKind: "hiking" | "basic" = "hiking";
let estimate: Estimate | null = null;
let dl: PackEvent | null = null;
let providers: Providers | null = null;
let lastSaved = 0;
let fetchingPoints = false;

// ---- Formatting -----------------------------------------------------------------------------------

const imperial = () => V?.settings.imperial ?? false;

function dist(m: number, unitHtml = false): string {
  const [v, u] = imperial() ? [m / 1609.344, "mi"] : [m / 1000, "km"];
  const s = v < 10 ? v.toFixed(1) : Math.round(v).toLocaleString();
  return unitHtml ? `${s}<small>${u}</small>` : `${s} ${u}`;
}

function height(m: number, unitHtml = false): string {
  const [v, u] = imperial() ? [m * 3.28084, "ft"] : [m, "m"];
  const s = Math.round(v).toLocaleString();
  return unitHtml ? `${s}<small>${u}</small>` : `${s} ${u}`;
}

function dur(ms: number): string {
  const min = Math.max(0, Math.round(ms / 60000));
  const h = Math.floor(min / 60);
  return h ? `${h}h ${String(min % 60).padStart(2, "0")}` : `${min} min`;
}

function clock(ms: number): string {
  return new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

function bytes(n: number): string {
  if (n < 1e6) return `${Math.max(1, Math.round(n / 1e3))} KB`;
  if (n < 1e9) return `${Math.round(n / 1e6)} MB`;
  return `${(n / 1e9).toFixed(1)} GB`;
}

function day(ms: number): string {
  const d = new Date(ms);
  const t = new Date();
  if (d.toDateString() === t.toDateString()) return "today";
  const y = new Date(t.getTime() - 86400000);
  if (d.toDateString() === y.toDateString()) return "yesterday";
  return d.toLocaleDateString([], { day: "numeric", month: "short", ...(d.getFullYear() !== t.getFullYear() ? { year: "numeric" } : {}) });
}

const SHAPE: Record<string, string> = { loop: "Loop", "out-and-back": "Out and back", "one-way": "One way" };
const DIFF: Record<string, string> = { easy: "Easy", moderate: "Moderate", hard: "Hard" };
const KINDS: [string, string, string][] = [
  ["water", "Water", "💧"],
  ["view", "Viewpoint", "👁"],
  ["camp", "Camp", "⛺"],
  ["hut", "Shelter", "🏠"],
  ["danger", "Careful", "⚠"],
  ["flag", "Other", "📍"],
];
const kindIcon = (k: string) => KINDS.find((x) => x[0] === k)?.[2] ?? (k === "peak" ? "▲" : k === "start" ? "●" : "📍");

// ---- Small UI pieces --------------------------------------------------------------------------------

let toastTimer = 0;
function toast(text: string, ms = 2600): void {
  const t = $("toast");
  t.textContent = text;
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => (t.hidden = true), ms);
}

const err = (e: unknown) => toast(String(e).replace(/^Error: /, ""), 4000);

function openSheet(html: string): HTMLElement {
  const s = $("sheet");
  s.innerHTML = html;
  s.hidden = false;
  $("scrim").hidden = false;
  return s;
}

function closeSheet(): void {
  $("sheet").hidden = true;
  $("scrim").hidden = true;
}

function confirmSheet(title: string, text: string, yes: string, danger: boolean, onYes: () => void): void {
  openSheet(`<h3>${title}</h3><p class="sub">${text}</p><div class="sheet-actions"><button id="c-no" class="ghost-btn">Cancel</button><button id="c-yes" class="solid-btn${danger ? " danger" : ""}">${yes}</button></div>`);
  $("c-no").onclick = closeSheet;
  $("c-yes").onclick = () => {
    closeSheet();
    onYes();
  };
}

function profileSvg(profile: [number, number][], w: number, h: number, opts: { at?: number; marks?: number[]; dark?: boolean; walkedColor?: string } = {}): string {
  if (profile.length < 2) return "";
  const total = profile[profile.length - 1][0] || 1;
  let lo = Math.min(...profile.map((p) => p[1]));
  let hi = Math.max(...profile.map((p) => p[1]));
  if (hi - lo < 30) {
    hi += 15;
    lo -= 15;
  }
  const pad = 4;
  const X = (d: number) => (d / total) * w;
  const Y = (e: number) => pad + (1 - (e - lo) / (hi - lo)) * (h - pad * 2);
  const path = profile.map((p, i) => `${i ? "L" : "M"}${X(p[0]).toFixed(1)},${Y(p[1]).toFixed(1)}`).join("");
  const area = `${path}L${w},${h}L0,${h}Z`;
  const stroke = opts.dark ? "#ffffff" : "#d9481c";
  const fill = opts.dark ? "rgba(255,255,255,0.12)" : "rgba(31,107,69,0.13)";
  let o = `<path d="${area}" fill="${fill}"/><path d="${path}" fill="none" stroke="${stroke}" stroke-width="2" vector-effect="non-scaling-stroke" stroke-linejoin="round"${opts.dark ? ' stroke-dasharray="4 3" stroke-opacity="0.7"' : ""}/>`;
  if (opts.at !== undefined) {
    const cut = profile.filter((p) => p[0] <= opts.at!);
    if (cut.length > 1) {
      const walked = cut.map((p, i) => `${i ? "L" : "M"}${X(p[0]).toFixed(1)},${Y(p[1]).toFixed(1)}`).join("");
      o += `<path d="${walked}" fill="none" stroke="${opts.walkedColor ?? "#a77bff"}" stroke-width="2.5" vector-effect="non-scaling-stroke"/>`;
    }
    const i = Math.max(0, profile.findIndex((p) => p[0] >= opts.at!));
    const e = profile[i]?.[1] ?? profile[0][1];
    o += `<line x1="${X(opts.at)}" y1="0" x2="${X(opts.at)}" y2="${h}" stroke="${opts.dark ? "#ffffff" : "#14281f"}" stroke-opacity="0.35" stroke-width="1" vector-effect="non-scaling-stroke"/><circle cx="${X(opts.at)}" cy="${Y(e)}" r="4.5" fill="#2c74b3" stroke="#fff" stroke-width="2" vector-effect="non-scaling-stroke"/>`;
  }
  for (const m of opts.marks ?? []) {
    const i = Math.max(0, profile.findIndex((p) => p[0] >= m));
    o += `<circle cx="${X(m)}" cy="${Y(profile[i][1])}" r="4" fill="#fff" stroke="#14281f" stroke-width="2" vector-effect="non-scaling-stroke"/>`;
  }
  return o;
}

// ---- Screens -----------------------------------------------------------------------------------------

function mapPadding(): { top: number; bottom: number; left: number; right: number } {
  const appH = $("app").clientHeight;
  const top = 70 + (parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--top")) || 0);
  if (screen === "route" || screen === "maps") {
    const page = screen === "route" ? $("route-page") : $("maps-page");
    return { top, bottom: page.offsetHeight + 20, left: 40, right: 40 };
  }
  return { top, bottom: $("panel").offsetHeight + 16, left: 40, right: 60 };
  void appH;
}

function show(s: Screen): void {
  screen = s;
  $("scr-map").hidden = s !== "map";
  $("scr-routes").hidden = s !== "routes";
  $("scr-route").hidden = s !== "route";
  $("scr-maps").hidden = s !== "maps";
  $("box").hidden = s !== "maps";
  document.documentElement.style.setProperty("--map-bottom", `${s === "map" ? $("panel").offsetHeight : s === "routes" ? 0 : (s === "route" ? $("route-page") : $("maps-page")).offsetHeight}px`);
  if (s === "map") {
    drawOverlays();
    renderPanel();
  }
  if (s === "maps") requestAnimationFrame(() => placeBox());
}

async function refresh(): Promise<void> {
  V = await call<View>("state");
  $("routes-count").textContent = V.routes.length ? `${V.routes.length} saved` : "Import GPX or record";
  const ready = V.packs.filter((p) => p.status === "ready").length;
  $("maps-count").textContent = V.packs.length ? `${V.packs.length} on this phone${ready < V.packs.length ? "" : ""}` : "Save an area";
  if (screen === "routes") renderRoutes();
  if (screen === "maps") renderMaps();
  updateNetChip();
}

// ---- The map screen and its panel ------------------------------------------------------------------

function drawOverlays(): void {
  if (course) {
    const at = live?.progress?.along ?? 0;
    setRoute(course.pts, null);
    void at;
    const goal = course.pts.length ? pointAlong(course, course.goalAlong) : null;
    setGoal(goal, course.pts[0] ?? null);
  } else if (screen === "route" && detail) {
    setRoute(detail.pts);
    setGoal(detail.pts[detail.pts.length - 1] ?? null, detail.pts[0] ?? null);
  } else {
    setRoute(null);
    setGoal(null, null);
  }
  setTrack(rec ? rec.pts : []);
  const ws: W[] = [];
  if (rec) ws.push(...rec.spots);
  if (screen === "route" && detail) ws.push(...detail.wpts);
  else if (course && courseWpts.length) ws.push(...courseWpts);
  setWpts(ws);
}

let courseWpts: W[] = [];

function pointAlong(c: CourseInfo, d: number): Pt | null {
  let acc = 0;
  for (let i = 1; i < c.pts.length; i++) {
    const a = c.pts[i - 1];
    const b = c.pts[i];
    const seg = haversine(a, b);
    if (acc + seg >= d) {
      const f = seg ? (d - acc) / seg : 0;
      return { lat: a.lat + (b.lat - a.lat) * f, lon: a.lon + (b.lon - a.lon) * f };
    }
    acc += seg;
  }
  return c.pts[c.pts.length - 1] ?? null;
}

function haversine(a: Pt, b: Pt): number {
  const R = 6371008.8;
  const la1 = (a.lat * Math.PI) / 180;
  const la2 = (b.lat * Math.PI) / 180;
  const dla = la2 - la1;
  const dlo = ((b.lon - a.lon) * Math.PI) / 180;
  const h = Math.sin(dla / 2) ** 2 + Math.cos(la1) * Math.cos(la2) * Math.sin(dlo / 2) ** 2;
  return 2 * R * Math.asin(Math.min(1, Math.sqrt(h)));
}

function recStats(): { gain: number; movingMs: number } {
  if (!rec || rec.pts.length < 2) return { gain: 0, movingMs: 0 };
  let gain = 0;
  let pivot: number | null = null;
  let moving = 0;
  for (let i = 0; i < rec.pts.length; i++) {
    const e = rec.pts[i].ele;
    if (e != null) {
      if (pivot === null) pivot = e;
      else if (e - pivot >= 4) {
        gain += e - pivot;
        pivot = e;
      } else if (pivot - e >= 4) pivot = e;
    }
    if (i) {
      const dt = (rec.pts[i].t ?? 0) - (rec.pts[i - 1].t ?? 0);
      if (dt > 0 && dt < 600000 && haversine(rec.pts[i - 1], rec.pts[i]) / (dt / 1000) > 0.3) moving += dt;
    }
  }
  return { gain, movingMs: moving };
}

function renderPanel(): void {
  const isLive = !!rec || !!course;
  $("panel-idle").hidden = isLive;
  $("panel-live").hidden = !isLive;
  $("panel").classList.toggle("live", isLive);
  if (!isLive) {
    $("idle-title").textContent = "Trailkeeper";
    const inPack = fix ? V.packs.some((p) => p.status !== "downloading" && inBox(p.bbox, fix!)) : false;
    $("idle-sub").textContent = fix ? (inPack ? "This area's map is saved for offline use" : "Save this area before you lose signal") : "Offline maps and GPS for the trail";
    setMapBottom();
    return;
  }
  const g = live?.progress;
  $("live-name").textContent = course ? course.name : V.recording?.routeId ? "Recording" : "Recording your hike";
  const chip = $("live-chip");
  if (course && g) {
    chip.className = `status ${g.onRoute ? "ok" : "off"}`;
    $("live-chip-t").textContent = g.onRoute ? (course.id === "wayback" ? "On your path" : "On route") : `Off route · ${dist(g.off).replace(" km", " km")}`.replace(/(\d+\.\d) km/, (m, v) => (parseFloat(v) < 1 ? `${Math.round(parseFloat(v) * 1000)} m` : m));
  } else if (course) {
    chip.className = "status wait";
    $("live-chip-t").textContent = fix ? "Finding the route…" : "Waiting for GPS…";
  } else {
    chip.className = "status rec";
    $("live-chip-t").textContent = "Recording";
  }
  const st = recStats();
  if (course && g) {
    const toTop = g.goalIsTop && !g.pastGoal;
    $("ls-a").innerHTML = dist(toTop ? g.toGoal : g.toEnd, true);
    $("ls-a-l").textContent = toTop ? "to the top" : course.id === "wayback" ? "to the start" : "to the end";
    $("ls-b").innerHTML = height(g.climbLeft, true);
    $("ls-b-l").textContent = "climb left";
    $("ls-c").textContent = dur(toTop ? g.etaMs : g.endEtaMs);
    $("ls-c-l").textContent = "at your pace";
  } else {
    $("ls-a").innerHTML = dist(recDistance, true);
    $("ls-a-l").textContent = "walked";
    $("ls-b").innerHTML = height(st.gain, true);
    $("ls-b-l").textContent = "climbed";
    $("ls-c").textContent = rec ? dur(st.movingMs) : "–";
    $("ls-c-l").textContent = "moving";
  }
  // daylight
  const sun = $("live-sun");
  const sunset = live?.sunset;
  const now = Date.now();
  if (sunset && sunset > now && sunset - now < 5 * 3600000) {
    sun.hidden = false;
    let t = `Sunset ${clock(sunset)}`;
    let warn = false;
    if (course && g) {
      const toTop = g.goalIsTop && !g.pastGoal;
      const arrive = now + (toTop ? g.etaMs : g.endEtaMs);
      const finish = now + g.endEtaMs;
      if (finish > sunset) {
        warn = true;
        t += toTop ? ` · at this pace you'd finish after dark` : ` · you'd finish after dark at this pace`;
      } else t += ` · you'll reach ${toTop ? "the top" : course.id === "wayback" ? "the start" : "the end"} around ${clock(arrive)}`;
    } else t += ` · ${dur(sunset - now)} of daylight left`;
    $("live-sun-t").textContent = t;
    sun.classList.toggle("warn", warn);
  } else sun.hidden = true;
  // profile
  const svg = $("live-profile");
  if (course && course.profile.length > 1) {
    svg.hidden = false;
    svg.innerHTML = profileSvg(course.profile, 340, 56, { at: g?.along ?? 0, dark: true });
  } else svg.hidden = true;
  $("btn-stop-t").textContent = rec ? `Stop · ${dist(recDistance)}` : "Stop";
  $("btn-back-t").textContent = course?.id === "wayback" ? "Cancel way back" : "Way back";
  setMapBottom();
}

function setMapBottom(): void {
  if (screen === "map") document.documentElement.style.setProperty("--map-bottom", `${$("panel").offsetHeight}px`);
}

function inBox(b: BBox, p: { lat: number; lon: number }): boolean {
  return p.lat >= b.south && p.lat <= b.north && p.lon >= b.west && p.lon <= b.east;
}

function updateNetChip(): void {
  const online = navigator.onLine;
  const c = map?.getCenter?.();
  const here = fix ?? (c ? { lat: c.lat, lon: c.lng } : null);
  const saved = here ? V?.packs.some((p) => p.status !== "downloading" && inBox(p.bbox, here)) : false;
  $("chip-net-t").textContent = online ? (saved ? "Online · map saved" : "Online") : saved ? "No signal · map saved" : "No signal · map not saved here";
  $("chip-net").classList.toggle("dark", true);
}

function updateGpsChip(): void {
  const c = $("chip-gps");
  if (!fix && !providers) {
    c.hidden = true;
    return;
  }
  c.hidden = false;
  const dot = c.querySelector(".dot") as HTMLElement;
  if (providers && !providers.gps && !fix) {
    $("chip-gps-t").textContent = "Location is off";
    dot.className = "dot off";
    return;
  }
  if (!fix) {
    $("chip-gps-t").textContent = "Finding GPS…";
    dot.className = "dot weak";
    return;
  }
  const a = fix.accuracy;
  $("chip-gps-t").textContent = fix.stale ? "GPS: last known" : `GPS ±${a < 1000 ? Math.round(imperial() ? a * 3.28 : a) : "1000+"} ${imperial() ? "ft" : "m"}`;
  dot.className = `dot${fix.stale || a > 50 ? " weak" : ""}`;
}

// ---- Location ----------------------------------------------------------------------------------------

async function onFix(f: Fix): Promise<void> {
  const first = !fix;
  fix = f;
  setMe(f.lat, f.lon, f.accuracy, !!f.stale);
  updateGpsChip();
  if (first && !course && screen === "map" && !V.settings.view) {
    onReady(() => map.jumpTo({ center: [f.lon, f.lat], zoom: 14 }));
  }
  if (follow) onReady(() => map.easeTo({ center: [f.lon, f.lat], duration: 600, padding: mapPadding() }));
  if (rec && typeof f.count === "number" && f.count > rec.pts.length) void pullPoints();
  if (course || rec) {
    try {
      live = await call<Live>("course_progress", { lat: f.lat, lon: f.lon, accuracy: f.accuracy, now: Date.now() });
    } catch {
      /* not essential */
    }
    if (screen === "map") renderPanel();
  } else if (screen === "map" && first) renderPanel();
}

async function pullPoints(): Promise<void> {
  if (!rec || fetchingPoints) return;
  fetchingPoints = true;
  try {
    const s = await kit<TrackState>("track_points", { since: rec.pts.length });
    for (const p of s.points ?? []) rec.pts.push({ lat: p[0], lon: p[1], ele: p[2], t: p[3] });
    recDistance = s.distance;
    setTrack(rec.pts);
    if (Date.now() - lastSaved > 30000) {
      lastSaved = Date.now();
      void call("rec_save", { rec });
    }
  } catch {
    /* next fix tries again */
  } finally {
    fetchingPoints = false;
  }
}

async function startLocation(): Promise<boolean> {
  if (!onMobile) return true;
  let p = await locationPermission();
  if (p !== "granted") return false;
  try {
    providers = await kit<Providers>("location_start");
    updateGpsChip();
  } catch {
    return false;
  }
  void p;
  return true;
}

function locationSheet(then?: () => void): void {
  const sh = openSheet(`<div class="perm"><h3>See where you are on the trail</h3>
    <p class="sub">Trailkeeper uses your phone's GPS, which works without any signal. Your location stays on this phone.</p>
    <ul><li>Your position and direction on the map</li><li>Distance, climb and time left on a route</li><li>Record your hike, even with the screen off</li></ul></div>
    <div class="sheet-actions"><button id="perm-no" class="ghost-btn">Not now</button><button id="perm-yes" class="solid-btn">Allow location</button></div>`);
  void sh;
  $("perm-no").onclick = () => {
    closeSheet();
    void call("set_settings", { patch: { onboarded: true } });
  };
  $("perm-yes").onclick = async () => {
    closeSheet();
    void call("set_settings", { patch: { onboarded: true } });
    const r = await askLocation();
    if (r === "granted") {
      await startLocation();
      then?.();
    } else {
      openSheet(`<h3>Location is turned off for Trailkeeper</h3><p class="sub">To see where you are, allow location for Trailkeeper in your phone's settings.</p><div class="sheet-actions"><button id="ls-close" class="ghost-btn">Close</button><button id="ls-open" class="solid-btn">Open settings</button></div>`);
      $("ls-close").onclick = closeSheet;
      $("ls-open").onclick = () => {
        closeSheet();
        void kit("open_settings").catch(() => {});
      };
    }
  };
}

async function needLocation(then: () => void): Promise<void> {
  if (!onMobile) return then();
  if ((await locationPermission()) === "granted") {
    await startLocation();
    then();
  } else locationSheet(then);
}

function cycleFollow(): void {
  if (!fix) {
    void needLocation(() => {
      follow = 1;
      paintFollow();
    });
    toast("Finding you…");
    return;
  }
  follow = ((follow + 1) % 3) as 0 | 1 | 2;
  if (follow === 2 && heading === null) follow = 0;
  paintFollow();
  if (follow) map.easeTo({ center: [fix.lon, fix.lat], zoom: Math.max(map.getZoom(), 14.5), bearing: follow === 2 && heading !== null ? heading : map.getBearing(), duration: 600, padding: mapPadding() });
  if (follow === 0) map.easeTo({ bearing: 0, duration: 400 });
}

function paintFollow(): void {
  $("btn-locate").classList.toggle("follow", follow === 1);
  $("btn-locate").classList.toggle("heading", follow === 2);
  $("btn-locate").setAttribute("aria-label", follow === 0 ? "Show where I am" : follow === 1 ? "Turn the map with the compass" : "Stop following");
}

// ---- Recording and navigation ------------------------------------------------------------------------

async function startRecording(title: string, routeId: string | null): Promise<void> {
  if (rec) return;
  await askNotifications();
  try {
    const s = onMobile ? await kit<TrackState>("track_start", { title, resume: false }) : { startedMs: Date.now(), distance: 0 };
    rec = { startedMs: s.startedMs, pts: [], spots: [], routeId };
    recDistance = 0;
    lastSaved = 0;
    await call("rec_save", { rec });
    follow = follow || 1;
    paintFollow();
    if (fix) void onFix(fix);
    renderPanel();
  } catch (e) {
    if (String(e).includes("permission")) locationSheet(() => void startRecording(title, routeId));
    else err(e);
  }
}

async function startCourse(id: string): Promise<void> {
  try {
    course = await call<CourseInfo>("course_start", { id });
    const r = await call<RouteView>("route", { id });
    courseWpts = r.wpts;
    live = null;
    show("map");
    fitPoints(course.pts, mapPadding());
    await needLocation(async () => {
      if (!rec) await startRecording(course!.name, id);
      follow = 1;
      paintFollow();
    });
    renderPanel();
    drawOverlays();
  } catch (e) {
    err(e);
  }
}

async function stopCourse(): Promise<void> {
  await call("course_stop");
  course = null;
  courseWpts = [];
  live = null;
  drawOverlays();
  renderPanel();
}

function stopSheet(): void {
  if (!rec) {
    void stopCourse();
    return;
  }
  const st = recStats();
  const base = course && course.id !== "wayback" ? course.name : `Hike on ${new Date(rec.startedMs).toLocaleDateString([], { day: "numeric", month: "short" })}`;
  openSheet(`<h3>Finish this hike?</h3><p class="sub">Save it to Routes to see the full stats, follow it again or share it as GPX.</p>
    <div class="save-stats"><div><b>${dist(recDistance)}</b><small>walked</small></div><div><b>${height(st.gain)}</b><small>climbed</small></div><div><b>${dur(st.movingMs)}</b><small>moving</small></div></div>
    <label class="field">Name<input id="fin-name" maxlength="80" value="${esc(base)}" /></label>
    <div class="sheet-actions"><button id="fin-discard" class="ghost-btn flex0">Discard</button><button id="fin-keep" class="ghost-btn">Keep going</button><button id="fin-save" class="solid-btn orange">Save</button></div>`);
  $("fin-keep").onclick = closeSheet;
  $("fin-discard").onclick = () =>
    confirmSheet("Discard this hike?", "The recorded track and marked spots will be deleted.", "Discard", true, async () => {
      await finishRecording(null);
    });
  $("fin-save").onclick = async () => {
    const name = ($("fin-name") as HTMLInputElement).value;
    closeSheet();
    await finishRecording(name);
  };
}

async function finishRecording(name: string | null): Promise<void> {
  if (!rec) return;
  try {
    if (onMobile) {
      const s = await kit<TrackState>("track_stop");
      if (s.points) rec.pts = s.points.map((p) => ({ lat: p[0], lon: p[1], ele: p[2], t: p[3] }));
    }
    const done = rec;
    rec = null;
    recDistance = 0;
    if (course) await stopCourse();
    if (name === null) {
      await call("rec_save", { rec: null });
      toast("Hike discarded");
      await refresh();
      renderPanel();
      drawOverlays();
      return;
    }
    const meta = await call<RouteMeta>("rec_finish", { name, rec: done });
    await refresh();
    renderPanel();
    noteGoodMoment();
    toast("Saved to Routes");
    await openRoute(meta.id);
    askIfDue(2);
  } catch (e) {
    err(e);
    await refresh();
    renderPanel();
    drawOverlays();
  }
}

function spotSheet(): void {
  if (!rec || !fix) {
    toast(fix ? "Start recording to mark spots" : "Waiting for GPS…");
    return;
  }
  let kind = "water";
  const here = { ...fix };
  const sh = openSheet(`<h3>Mark this spot</h3><p class="sub">Saved with your hike, at your position now (±${Math.round(here.accuracy)} m).</p>
    <div class="kinds" role="radiogroup" aria-label="What is here">${KINDS.map(([k, l, i]) => `<button role="radio" id="spot-${k}" data-kind="${k}" aria-checked="${k === kind}"><span>${i}</span>${l}</button>`).join("")}</div>
    <label class="field">Note (optional)<input id="spot-note" maxlength="120" placeholder="Spring on the left of the path" /></label>
    <div class="sheet-actions"><button id="spot-cancel" class="ghost-btn">Cancel</button><button id="spot-save" class="solid-btn">Mark spot</button></div>`);
  sh.querySelectorAll<HTMLButtonElement>("[data-kind]").forEach((b) =>
    b.addEventListener("click", () => {
      kind = b.dataset.kind!;
      sh.querySelectorAll("[data-kind]").forEach((x) => x.setAttribute("aria-checked", String(x === b)));
    }),
  );
  $("spot-cancel").onclick = closeSheet;
  $("spot-save").onclick = () => {
    const note = ($("spot-note") as HTMLInputElement).value.trim();
    const label = KINDS.find((k) => k[0] === kind)![1];
    rec!.spots.push({ lat: here.lat, lon: here.lon, name: note || label, kind, note, ...(here.alt != null ? { ele: here.alt } : {}), t: Date.now() } as W);
    void call("rec_save", { rec });
    closeSheet();
    drawOverlays();
    toast(`${label} marked`);
  };
}

async function wayBack(): Promise<void> {
  if (course?.id === "wayback") {
    await stopCourse();
    return;
  }
  if (!rec || rec.pts.length < 2) {
    toast("Your path back appears once you've walked a little way");
    return;
  }
  confirmSheet("Head back the way you came?", "Trailkeeper guides you back to where you started recording, along your own path.", "Way back", false, async () => {
    try {
      course = await call<CourseInfo>("course_way_back", { pts: rec!.pts });
      courseWpts = rec!.spots;
      live = null;
      if (fix) void onFix(fix);
      drawOverlays();
      renderPanel();
    } catch (e) {
      err(e);
    }
  });
}

// ---- Routes ----------------------------------------------------------------------------------------

function thumb(meta: RouteMeta): string {
  return `<svg width="68" height="68" viewBox="0 0 68 68" aria-hidden="true"><path d="M10 54 L24 30 L32 40 L42 22 L58 54Z" fill="#c5d8b4"/><path d="M12 52 C22 40 26 46 32 36 S46 26 54 16" fill="none" stroke="${meta.source === "recorded" ? "#7b3fe4" : "#d9481c"}" stroke-width="3" stroke-linecap="round" ${meta.source === "recorded" ? "" : 'stroke-dasharray="5 3"'}/></svg>`;
}

function renderRoutes(): void {
  const el = $("route-list");
  if (!V.routes.length) {
    el.innerHTML = `<div class="empty"><svg width="72" height="72" viewBox="0 0 68 68" aria-hidden="true"><path d="M6 58 L24 26 L34 40 L44 20 L64 58Z" fill="#c5d8b4"/><path d="M10 56 C22 40 26 48 32 36 S46 26 56 14" fill="none" stroke="#d9481c" stroke-width="3" stroke-dasharray="5 3" stroke-linecap="round"/></svg>
      <h2>No routes yet</h2><p>Import a GPX file from a guidebook, website or friend, or record your own hike from the map.</p>
      <button id="empty-import" class="big-btn dark">Import a GPX file</button></div>`;
    return;
  }
  el.innerHTML = V.routes
    .map((r) => {
      const s = r.stats;
      const bits = [dist(s.distance), s.hasEle ? `${height(s.gain)} climb` : null, r.source === "recorded" && s.movingMs ? dur(s.movingMs) : null].filter(Boolean).join(" · ");
      return `<button class="route-card" data-route="${r.id}"><span class="thumb">${thumb(r)}</span><span class="info"><b>${esc(r.name)}</b><small>${bits}</small><small><span class="tag ${r.difficulty}">${DIFF[r.difficulty]}</span>${r.source === "recorded" ? `Recorded ${day(r.createdMs)}` : `Imported ${day(r.createdMs)}`}</small></span></button>`;
    })
    .join("");
}

async function openRoute(id: string): Promise<void> {
  try {
    detail = await call<RouteView>("route", { id });
  } catch (e) {
    err(e);
    return;
  }
  const m = detail.meta;
  const s = m.stats;
  const settings = V.settings;
  const goalWpt = detail.wpts.filter((w) => w.off < 150);
  // time at your pace: to the top for out-and-back, else the whole route
  const prof = detail.profile;
  const est = prof.length > 1 ? estimateMs(prof, settings.pace) : flatMs(s.distance, settings.pace);
  const topIdx = prof.length ? prof.reduce((b, p, i) => (p[1] > prof[b][1] ? i : b), 0) : 0;
  const outBack = m.shape === "out-and-back";
  const oneWay = outBack ? m.stats.distance / 2 : m.stats.distance;
  const toTopMs = outBack && prof.length ? estimateMs(prof.slice(0, topIdx + 1), settings.pace) : est;
  const saved = m.bbox ? V.packs.some((p) => p.status === "ready" && p.bbox.west <= m.bbox!.west && p.bbox.east >= m.bbox!.east && p.bbox.south <= m.bbox!.south && p.bbox.north >= m.bbox!.north) : false;
  $("route-saved").hidden = !saved;
  if (saved && !s.hasEle && !filled.has(m.id)) {
    filled.add(m.id);
    void call<RouteMeta>("fill_heights", { id: m.id })
      .then((nm) => {
        if (nm.stats.hasEle && screen === "route" && detail?.meta.id === m.id) void refresh().then(() => openRoute(m.id));
      })
      .catch(() => {});
  }
  const climb = outBack ? climbTo(prof, topIdx) : s.gain;
  $("route-body").innerHTML = `<h1 class="rt-title">${esc(m.name)}</h1>
    <div><span class="tag ${m.difficulty}">${DIFF[m.difficulty]}</span><span class="tag">${SHAPE[m.shape]}</span><span class="tag">${m.source === "recorded" ? `Recorded ${day(m.createdMs)}` : "Imported GPX"}</span></div>
    <div class="stats4">
      <div><b>${dist(oneWay)}</b><small>${outBack ? "one way" : m.shape === "loop" ? "loop" : "total"}</small></div>
      <div><b>${s.hasEle ? height(climb).replace(/ (m|ft)$/, "&nbsp;$1") : "–"}</b><small>climb</small></div>
      <div><b>${m.source === "recorded" && s.movingMs ? dur(s.movingMs) : dur(outBack ? toTopMs : est)}</b><small>${m.source === "recorded" && s.movingMs ? "moving" : outBack ? "to the top" : "at your pace"}</small></div>
      <div><b>${s.highest != null ? height(s.highest).replace(/ (m|ft)$/, "&nbsp;$1") : "–"}</b><small>highest</small></div>
    </div>
    ${prof.length > 1 ? `<div class="card"><h3>Elevation</h3><svg class="profile-svg" viewBox="0 0 320 130" preserveAspectRatio="none">${profileSvg(prof, 320, 118, { marks: goalWpt.map((w) => w.along) })}</svg><div style="display:flex;justify-content:space-between;color:var(--muted);font-size:11px;margin-top:4px"><span>0</span><span>${dist(s.distance / 2)}</span><span>${dist(s.distance)}</span></div></div>` : `<div class="card"><h3>Elevation</h3><p class="sub" style="margin:0">No heights in this file. Save its area as an offline map and the heights fill in from the terrain.</p></div>`}
    ${detail.wpts.length ? `<div class="card wpt-list">${detail.wpts.map((w) => `<div class="wpt"><span class="ic ${w.kind}">${kindIcon(w.kind)}</span><div><b>${esc(w.name || "Waypoint")}${w.off < 150 ? ` · ${dist(w.along)}` : ""}</b><small>${esc(w.note || (w.off >= 150 ? `${dist(w.off)} off the route` : SHAPE[m.shape] ?? ""))}</small></div></div>`).join("")}</div>` : ""}
    ${detail.desc ? `<div class="card"><h3>About</h3><p class="sub" style="margin:0;white-space:pre-wrap">${esc(detail.desc)}</p></div>` : ""}
    ${!saved && m.bbox ? `<button id="route-save-area" class="list-btn" style="border:0">Save this area for offline use<small>›</small></button>` : ""}`;
  $("route-go").innerHTML = `<svg width="18" height="18" viewBox="0 0 24 24" aria-hidden="true"><path d="M3 11l18-8-8 18-2-8z" fill="currentColor"/></svg>${course?.id === m.id ? "Navigating" : "Start navigation"}`;
  show("route");
  requestAnimationFrame(() => {
    drawOverlays();
    fitPoints(detail!.pts, mapPadding());
  });
}

// Tobler's hiking function on flat ground (about 5 km/h), scaled by the hiker's pace
function flatMs(distance: number, pace: number): number {
  return (distance / 1000 / (6 * Math.exp(-3.5 * 0.05))) * pace * 3600000;
}

function estimateMs(prof: [number, number][], pace: number): number {
  let h = 0;
  for (let i = 1; i < prof.length; i++) {
    const run = prof[i][0] - prof[i - 1][0];
    if (run <= 0) continue;
    const g = (prof[i][1] - prof[i - 1][1]) / run;
    h += run / 1000 / (6 * Math.exp(-3.5 * Math.abs(g + 0.05)));
  }
  if (prof.length < 2) return 0;
  return h * pace * 3600000;
}

function climbTo(prof: [number, number][], idx: number): number {
  let g = 0;
  let pivot = prof[0]?.[1] ?? 0;
  for (let i = 1; i <= idx; i++) {
    const e = prof[i][1];
    if (e - pivot >= 2) {
      g += e - pivot;
      pivot = e;
    } else if (pivot - e >= 2) pivot = e;
  }
  return g;
}

function routeMenu(): void {
  if (!detail) return;
  const m = detail.meta;
  openSheet(`<h3>${esc(m.name)}</h3><p class="sub">${dist(m.stats.distance)}${m.stats.hasEle ? ` · ${height(m.stats.gain)} climb` : ""}</p>
    <button class="list-btn" id="rm-share">Share as GPX</button>
    <button class="list-btn" id="rm-rename">Rename</button>
    ${m.bbox ? `<button class="list-btn" id="rm-area">Save this area for offline use</button>` : ""}
    <button class="list-btn danger" id="rm-delete">Delete route</button>`);
  $("rm-share").onclick = async () => {
    closeSheet();
    try {
      const path = await call<string>("export_gpx", { id: m.id });
      if (onMobile) await share([path], "application/gpx+xml", m.name);
      else toast("GPX written");
    } catch (e) {
      err(e);
    }
  };
  $("rm-rename").onclick = () => {
    openSheet(`<h3>Rename</h3><label class="field">Name<input id="rn-name" maxlength="80" value="${esc(m.name)}" /></label><div class="sheet-actions"><button id="rn-cancel" class="ghost-btn">Cancel</button><button id="rn-save" class="solid-btn">Save</button></div>`);
    $("rn-cancel").onclick = closeSheet;
    $("rn-save").onclick = async () => {
      await call("rename_route", { id: m.id, name: ($("rn-name") as HTMLInputElement).value });
      closeSheet();
      await refresh();
      await openRoute(m.id);
    };
  };
  $("rm-area")?.addEventListener("click", () => {
    closeSheet();
    void openMaps(m.bbox);
  });
  $("rm-delete").onclick = () =>
    confirmSheet(`Delete "${esc(m.name)}"?`, "The route is removed from this phone. This can't be undone.", "Delete", true, async () => {
      V = await call<View>("delete_route", { id: m.id });
      detail = null;
      show("routes");
      renderRoutes();
      toast("Route deleted");
    });
}

async function importFile(f: File): Promise<void> {
  try {
    if (f.size > 40 * 1024 * 1024) throw new Error("That file is too big to be a route.");
    const text = await f.text();
    await importText(text, f.name);
  } catch (e) {
    err(e);
  }
}

async function importText(text: string, fileName: string | null): Promise<RouteMeta | null> {
  try {
    const meta = await call<RouteMeta>("import_gpx", { text, fileName });
    await refresh();
    toast("Route imported");
    noteGoodMoment(0.5);
    await openRoute(meta.id);
    return meta;
  } catch (e) {
    err(e);
    return null;
  }
}

// ---- Offline maps ------------------------------------------------------------------------------------

let boxPx = { x: 40, y: 120, w: 300, h: 260 };

async function openMaps(focus: BBox | null = null): Promise<void> {
  show("maps");
  renderMaps();
  requestAnimationFrame(() => {
    if (focus) {
      const pad = 0.15;
      const dx = (focus.east - focus.west) * pad;
      const dy = (focus.north - focus.south) * pad;
      fitPoints(
        [
          { lat: focus.south - dy, lon: focus.west - dx },
          { lat: focus.north + dy, lon: focus.east + dx },
        ],
        { ...mapPadding(), top: 100, left: 30, right: 30 },
        false,
      );
    }
    placeBox();
  });
}

function placeBox(): void {
  const app = $("app").getBoundingClientRect();
  const top = 64 + (parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--top")) || 0);
  const bottom = $("maps-page").getBoundingClientRect().top - app.top - 16;
  const h = Math.max(120, bottom - top);
  boxPx = { x: 28, y: top, w: app.width - 56, h };
  paintBox();
  void updateEstimate();
}

function paintBox(): void {
  const b = $("box");
  b.style.left = `${boxPx.x}px`;
  b.style.top = `${boxPx.y}px`;
  b.style.width = `${boxPx.w}px`;
  b.style.height = `${boxPx.h}px`;
}

function boxBounds(): BBox | null {
  if (!map) return null;
  const nw = map.unproject([boxPx.x, boxPx.y]);
  const se = map.unproject([boxPx.x + boxPx.w, boxPx.y + boxPx.h]);
  const sw = map.unproject([boxPx.x, boxPx.y + boxPx.h]);
  const ne = map.unproject([boxPx.x + boxPx.w, boxPx.y]);
  const lats = [nw.lat, se.lat, sw.lat, ne.lat];
  const lons = [nw.lng, se.lng, sw.lng, ne.lng];
  return { west: Math.max(-180, Math.min(...lons)), east: Math.min(180, Math.max(...lons)), south: Math.max(-85, Math.min(...lats)), north: Math.min(85, Math.max(...lats)) };
}

let estSeq = 0;
async function updateEstimate(): Promise<void> {
  const b = boxBounds();
  if (!b) return;
  const seq = ++estSeq;
  try {
    const e = await call<Estimate>("pack_estimate", { bbox: b, kind: packKind });
    if (seq !== estSeq) return;
    estimate = e;
    const km2 = imperial() ? `${Math.round(e.km2 / 2.59).toLocaleString()} sq mi` : `${e.km2 < 10 ? e.km2.toFixed(1) : Math.round(e.km2).toLocaleString()} km²`;
    $("area-size").textContent = e.tooBig ? `${km2} · too big for one download` : `${km2} · about ${bytes(e.bytes)}`;
    $("area-size").classList.toggle("too-big", e.tooBig);
    $("area-what").textContent = e.tooBig ? "Zoom in or drag the corners in, or save it as two areas" : packKind === "hiking" ? "Trails, contours, water, huts and peaks" : "Trails, water, huts and peaks (no contours)";
    ($("btn-download") as HTMLButtonElement).disabled = e.tooBig || V.downloading;
  } catch {
    /* ignore */
  }
}

function renderMaps(): void {
  const total = V.storage.maps + V.storage.cache;
  $("storage-t").textContent = `${bytes(V.storage.maps)} in saved maps${V.storage.cache > 5e6 ? ` · ${bytes(V.storage.cache)} cache` : ""}`;
  void total;
  $("pack-list").innerHTML = V.packs
    .map((p) => {
      const isDl = p.status === "downloading";
      const pct = isDl && dl && dl.id === p.id && dl.total ? Math.round((dl.done / dl.total) * 100) : null;
      const state = isDl ? `<span class="state" style="color:var(--muted)">${pct !== null ? `${pct}%` : "Starting…"}</span>` : p.status === "ready" ? `<span class="state">Ready</span>` : `<span class="state btn" data-update="${p.id}">Finish</span>`;
      const sub = isDl ? "Downloading…" : `${bytes(p.bytes)} · saved ${day(p.updatedMs)}${p.kind === "basic" ? " · basic" : ""}`;
      return `<div class="pack" data-pack="${p.id}" role="button" tabindex="0"><span class="pic"><svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round" aria-hidden="true"><path d="M3 19l6-10 4 6 3-4 5 8z"/></svg></span><span class="info"><b>${esc(p.name)}</b><small>${sub}</small></span>${state}</div>`;
    })
    .join("");
  ($("btn-download") as HTMLButtonElement).disabled = V.downloading || !!estimate?.tooBig;
  $("btn-download-t").textContent = V.downloading ? "Downloading…" : "Download this area · free";
  $("btn-download").innerHTML = V.downloading
    ? `<span id="btn-download-t">Stop download</span>`
    : `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 3v12M7 10l5 5 5-5M5 21h14"/></svg><span id="btn-download-t">Download this area · free</span>`;
  if (V.downloading) ($("btn-download") as HTMLButtonElement).disabled = false;
  $("dl-progress").hidden = !V.downloading;
  if (dl && V.downloading && dl.total) $("dl-bar").style.width = `${Math.round((dl.done / dl.total) * 100)}%`;
  for (const k of ["basic", "hiking"]) $(`kind-${k}`).setAttribute("aria-checked", String(k === packKind));
}

function placeName(): string {
  try {
    const c = map.project(map.getCenter());
    const feats = map.queryRenderedFeatures([
      [c.x - 140, c.y - 140],
      [c.x + 140, c.y + 140],
    ]);
    const byLayer = (id: string) => feats.find((f: { layer: { id: string }; properties?: Record<string, unknown> }) => f.layer.id === id && f.properties?.name)?.properties?.name as string | undefined;
    return byLayer("peak") || byLayer("place") || byLayer("water-name") || "";
  } catch {
    return "";
  }
}

async function downloadArea(): Promise<void> {
  if (V.downloading) {
    await call("pack_cancel");
    return;
  }
  const b = boxBounds();
  if (!b || !estimate || estimate.tooBig) return;
  if (!navigator.onLine) {
    toast("No connection: connect to Wi-Fi or data to download maps", 3500);
    return;
  }
  const suggested = (detail && screen === "maps" && detail.meta.bbox ? detail.meta.name : placeName()) || `Saved area ${V.packs.length + 1}`;
  openSheet(`<h3>Save this area</h3><p class="sub">About ${bytes(estimate.bytes)}. Best on Wi-Fi.</p><label class="field">Name<input id="pk-name" maxlength="60" value="${esc(suggested)}" /></label><div class="sheet-actions"><button id="pk-cancel" class="ghost-btn">Cancel</button><button id="pk-go" class="solid-btn">Download</button></div>`);
  $("pk-cancel").onclick = closeSheet;
  $("pk-go").onclick = async () => {
    const name = ($("pk-name") as HTMLInputElement).value;
    closeSheet();
    try {
      dl = null;
      await call<Pack>("pack_download", { bbox: b, name, kind: packKind, id: null });
      await refresh();
    } catch (e) {
      err(e);
    }
  };
}

function packMenu(id: string): void {
  const p = V.packs.find((x) => x.id === id);
  if (!p) return;
  fitPoints(
    [
      { lat: p.bbox.south, lon: p.bbox.west },
      { lat: p.bbox.north, lon: p.bbox.east },
    ],
    { ...mapPadding(), top: 100 },
  );
  if (p.status === "downloading") return;
  openSheet(`<h3>${esc(p.name)}</h3><p class="sub">${bytes(p.bytes)} · ${p.kind === "basic" ? "basic map" : "hiking map with contours"} · saved ${day(p.updatedMs)}</p>
    <button class="list-btn" id="pm-update">${p.status === "ready" ? "Update to the latest map" : "Finish downloading"}</button>
    <button class="list-btn" id="pm-rename">Rename</button>
    <button class="list-btn danger" id="pm-delete">Delete from this phone</button>`);
  $("pm-update").onclick = () => {
    closeSheet();
    void updatePack(id);
  };
  $("pm-rename").onclick = () => {
    openSheet(`<h3>Rename</h3><label class="field">Name<input id="pr-name" maxlength="60" value="${esc(p.name)}" /></label><div class="sheet-actions"><button id="pr-cancel" class="ghost-btn">Cancel</button><button id="pr-save" class="solid-btn">Save</button></div>`);
    $("pr-cancel").onclick = closeSheet;
    $("pr-save").onclick = async () => {
      V = await call<View>("pack_rename", { id, name: ($("pr-name") as HTMLInputElement).value });
      closeSheet();
      renderMaps();
    };
  };
  $("pm-delete").onclick = () =>
    confirmSheet(`Delete "${esc(p.name)}"?`, `Frees ${bytes(p.bytes)}. You'll need a connection to see this area's map again.`, "Delete", true, async () => {
      try {
        V = await call<View>("pack_delete", { id });
        renderMaps();
        toast("Map deleted");
      } catch (e) {
        err(e);
      }
    });
}

async function updatePack(id: string): Promise<void> {
  const p = V.packs.find((x) => x.id === id);
  if (!p) return;
  if (!navigator.onLine) {
    toast("No connection: connect to Wi-Fi or data to update maps", 3500);
    return;
  }
  try {
    dl = null;
    await call<Pack>("pack_download", { bbox: p.bbox, name: p.name, kind: p.kind, id });
    await refresh();
  } catch (e) {
    err(e);
  }
}

// routes imported without heights get them from the terrain once their area is saved
const filled = new Set<string>();
async function fillHeightsIn(packId: string): Promise<void> {
  const pack = V.packs.find((p) => p.id === packId);
  if (!pack) return;
  const b = pack.bbox;
  let changed = false;
  for (const r of V.routes) {
    if (r.stats.hasEle || !r.bbox) continue;
    if (r.bbox.west < b.west || r.bbox.east > b.east || r.bbox.south < b.south || r.bbox.north > b.north) continue;
    try {
      const nm = await call<RouteMeta>("fill_heights", { id: r.id });
      filled.add(r.id);
      if (nm.stats.hasEle) changed = true;
    } catch {
      /* the route stays without heights */
    }
  }
  if (changed) {
    await refresh();
    if (screen === "route" && detail) void openRoute(detail.meta.id);
  }
}

function onPackEvent(e: PackEvent): void {
  dl = e;
  if (e.status !== "downloading") {
    void refresh().then(() => {
      if (e.status === "ready") {
        void fillHeightsIn(e.id);
        toast("Map saved for offline use");
        noteGoodMoment();
        askIfDue(3);
      } else if (e.status === "partial") toast(e.message || "Part of the map didn't download. Tap Finish to try again.", 5000);
      else if (e.status === "cancelled") toast("Download stopped");
    });
    return;
  }
  if (screen === "maps") {
    $("dl-progress").hidden = false;
    $("dl-bar").style.width = `${e.total ? Math.round((e.done / e.total) * 100) : 0}%`;
    const row = document.querySelector(`[data-pack="${e.id}"] .state`);
    if (row) row.textContent = `${e.total ? Math.round((e.done / e.total) * 100) : 0}%`;
  }
}

// dragging the box's corners
function wireBox(): void {
  let drag: { corner: string; sx: number; sy: number; b: typeof boxPx } | null = null;
  $("box").querySelectorAll<HTMLElement>("[data-corner]").forEach((h) => {
    h.addEventListener("pointerdown", (e) => {
      e.stopPropagation();
      h.setPointerCapture(e.pointerId);
      drag = { corner: h.dataset.corner!, sx: e.clientX, sy: e.clientY, b: { ...boxPx } };
    });
    h.addEventListener("pointermove", (e) => {
      if (!drag) return;
      const dx = e.clientX - drag.sx;
      const dy = e.clientY - drag.sy;
      const b = { ...drag.b };
      const min = 70;
      if (drag.corner.includes("w")) {
        b.x = Math.min(drag.b.x + dx, drag.b.x + drag.b.w - min);
        b.w = drag.b.w - (b.x - drag.b.x);
      } else b.w = Math.max(min, drag.b.w + dx);
      if (drag.corner.includes("n")) {
        b.y = Math.min(drag.b.y + dy, drag.b.y + drag.b.h - min);
        b.h = drag.b.h - (b.y - drag.b.y);
      } else b.h = Math.max(min, drag.b.h + dy);
      boxPx = b;
      paintBox();
    });
    const end = () => {
      if (drag) {
        drag = null;
        void updateEstimate();
      }
    };
    h.addEventListener("pointerup", end);
    h.addEventListener("pointercancel", end);
  });
}

// ---- Settings and layers ------------------------------------------------------------------------------

function settingsSheet(): void {
  const s = V.settings;
  const pace = Math.round((s.pace - 1) * 100);
  const paceText = Math.abs(pace) < 3 ? "Standard pace" : pace > 0 ? `${pace}% slower than standard` : `${-pace}% faster than standard`;
  openSheet(`<h3>Settings</h3>
    <button class="list-btn" id="st-units">Distances in ${s.imperial ? "miles and feet" : "kilometres and metres"}<span class="switch" role="switch" aria-checked="${s.imperial}" aria-label="Use miles and feet"></span></button>
    <button class="list-btn" id="st-pace">Your pace<small>${paceText}${s.hikesLearned ? ` · learned from ${s.hikesLearned} ${s.hikesLearned === 1 ? "hike" : "hikes"}` : ""}</small></button>
    <button class="list-btn" id="st-cache">Map cache<small>${bytes(V.storage.cache)} · Clear</small></button>
    <button class="list-btn" id="st-privacy">Privacy<small>›</small></button>
    <p class="credit">Maps © OpenStreetMap contributors, OpenMapTiles, OpenFreeMap. Terrain from Mapzen and AWS Open Data (SRTM, GMTED, ETOPO and others). Trailkeeper is a navigation aid: carry a paper map and check conditions before you go.</p>`);
  $("st-units").onclick = async () => {
    V.settings = await call<Settings>("set_settings", { patch: { imperial: !s.imperial } });
    closeSheet();
    renderPanel();
    updateGpsChip();
    settingsSheet();
  };
  $("st-pace").onclick = () => {
    let v = s.pace;
    const paint = () => {
      const p = Math.round((v - 1) * 100);
      $("pc-v").textContent = Math.abs(p) < 3 ? "Standard" : p > 0 ? `${p}% slower` : `${-p}% faster`;
    };
    openSheet(`<h3>Your pace</h3><p class="sub">Times on routes use a standard hiking pace (about 5 km/h on the flat, slower uphill) adjusted by this. It learns from the hikes you record.</p>
      <div style="display:flex;align-items:center;justify-content:space-between;gap:12px;margin:6px 0 4px"><button id="pc-minus" class="sq-btn" aria-label="Faster">−</button><b id="pc-v" style="font-size:20px"></b><button id="pc-plus" class="sq-btn" aria-label="Slower">+</button></div>
      <div class="sheet-actions"><button id="pc-cancel" class="ghost-btn">Cancel</button><button id="pc-save" class="solid-btn">Save</button></div>`);
    paint();
    $("pc-minus").onclick = () => {
      v = Math.max(0.6, Math.round((v - 0.05) * 100) / 100);
      paint();
    };
    $("pc-plus").onclick = () => {
      v = Math.min(2, Math.round((v + 0.05) * 100) / 100);
      paint();
    };
    $("pc-cancel").onclick = closeSheet;
    $("pc-save").onclick = async () => {
      V.settings = await call<Settings>("set_settings", { patch: { pace: v } });
      closeSheet();
      renderPanel();
    };
  };
  $("st-cache").onclick = () =>
    confirmSheet("Clear the map cache?", "Removes map pieces kept from browsing online. Saved offline maps stay.", "Clear", false, async () => {
      V = await call<View>("clear_cache");
      toast("Cache cleared");
    });
  $("st-privacy").onclick = () => {
    openSheet(`<h3>Privacy</h3><p class="sub">Trailkeeper has no account and no server. Your location, routes and hikes stay on this phone; GPX files leave it only when you share them.</p><p class="sub">Map pieces are downloaded from OpenFreeMap and terrain from Amazon's open data service, which see your phone's internet address like any website. The banner ad is from Google AdMob.</p><div class="sheet-actions"><button id="pv-close" class="solid-btn">Close</button></div>`);
    $("pv-close").onclick = closeSheet;
  };
}

function layersSheet(): void {
  const row = (id: string, label: string, on: boolean, sub: string) => `<button class="list-btn" id="${id}"><span>${label}<br><small>${sub}</small></span><span class="switch" role="switch" aria-checked="${on}" aria-label="${label}"></span></button>`;
  openSheet(`<h3>Map layers</h3>${row("ly-contours", "Contour lines", layerOpts.contours, "Every 20 m when zoomed in")}${row("ly-shading", "Hill shading", layerOpts.shading, "Shows the shape of the land")}`);
  $("ly-contours").onclick = () => {
    layerOpts.contours = !layerOpts.contours;
    restyle();
    layersSheet();
  };
  $("ly-shading").onclick = () => {
    layerOpts.shading = !layerOpts.shading;
    restyle();
    layersSheet();
  };
}

// ---- Startup ------------------------------------------------------------------------------------------

async function resume(): Promise<void> {
  // a hike being recorded carries on when the app is opened again
  let native: TrackState | null = null;
  if (onMobile) native = await kit<TrackState>("track_status").catch(() => null);
  const saved = V.recording;
  if (native?.recording) {
    const pts = await kit<TrackState>("track_points", { since: 0 });
    rec = { startedMs: native.startedMs, pts: (pts.points ?? []).map((p) => ({ lat: p[0], lon: p[1], ele: p[2], t: p[3] })), spots: saved?.spots ?? [], routeId: saved?.routeId ?? null };
    recDistance = native.distance;
  } else if (saved && saved.pts.length) {
    openSheet(`<h3>Your last hike was cut short</h3><p class="sub">The app was closed while recording. ${dist(trackLen(saved.pts))} were saved.</p><div class="sheet-actions"><button id="cs-discard" class="ghost-btn flex0">Discard</button><button id="cs-save" class="solid-btn">Save it</button></div>`);
    $("cs-discard").onclick = async () => {
      closeSheet();
      await call("rec_save", { rec: null });
    };
    $("cs-save").onclick = async () => {
      closeSheet();
      try {
        const m = await call<RouteMeta>("rec_finish", { name: `Hike on ${new Date(saved.startedMs).toLocaleDateString([], { day: "numeric", month: "short" })}`, rec: saved });
        await refresh();
        await openRoute(m.id);
      } catch (e) {
        err(e);
      }
    };
  } else if (saved) await call("rec_save", { rec: null });
  if (V.active) {
    course = await call<CourseInfo | null>("course_current");
    if (course && course.id !== "wayback") courseWpts = (await call<RouteView>("route", { id: course.id }).catch(() => null))?.wpts ?? [];
  }
}

function trackLen(pts: Pt[]): number {
  let d = 0;
  for (let i = 1; i < pts.length; i++) d += haversine(pts[i - 1], pts[i]);
  return d;
}

function wire(): void {
  $("scrim").onclick = closeSheet;
  $("btn-record").onclick = () => void needLocation(() => void startRecording("", null));
  $("go-routes").onclick = () => {
    show("routes");
    renderRoutes();
  };
  $("go-maps").onclick = () => void openMaps();
  $("routes-back").onclick = () => show("map");
  $("route-back").onclick = () => {
    detail = null;
    show("routes");
    renderRoutes();
    drawOverlays();
  };
  $("maps-back").onclick = () => show(detail ? "route" : "map");
  $("btn-import").onclick = () => ($("gpx-file") as HTMLInputElement).click();
  $("gpx-file").addEventListener("change", (e) => {
    const input = e.target as HTMLInputElement;
    const f = input.files?.[0];
    input.value = "";
    if (f) void importFile(f);
  });
  $("route-go").onclick = () => detail && void startCourse(detail.meta.id);
  $("route-more").onclick = routeMenu;
  $("btn-stop").onclick = stopSheet;
  $("btn-spot").onclick = spotSheet;
  $("btn-back").onclick = () => void wayBack();
  $("btn-locate").onclick = cycleFollow;
  $("btn-north").onclick = () => {
    if (follow === 2) {
      follow = 1;
      paintFollow();
    }
    map.easeTo({ bearing: 0, duration: 400 });
  };
  $("btn-layers").onclick = layersSheet;
  $("btn-settings").onclick = settingsSheet;
  $("btn-download").onclick = () => void downloadArea();
  for (const k of ["basic", "hiking"] as const)
    $(`kind-${k}`).onclick = () => {
      packKind = k;
      renderMaps();
      void updateEstimate();
    };
  document.addEventListener("click", (e) => {
    const t = (e.target as HTMLElement).closest<HTMLElement>("[data-route], [data-pack], [data-update], #empty-import, #route-save-area");
    if (!t) return;
    if (t.dataset.update) {
      e.stopPropagation();
      void updatePack(t.dataset.update);
    } else if (t.dataset.route) void openRoute(t.dataset.route);
    else if (t.dataset.pack) packMenu(t.dataset.pack);
    else if (t.id === "empty-import") ($("gpx-file") as HTMLInputElement).click();
    else if (t.id === "route-save-area" && detail?.meta.bbox) void openMaps(detail.meta.bbox);
  });
  window.addEventListener("online", updateNetChip);
  window.addEventListener("offline", updateNetChip);
  window.addEventListener("resize", () => {
    if (screen === "maps") placeBox();
    setMapBottom();
  });
  // Android back button: close a sheet, then step back through the screens
  history.replaceState({ root: true }, "");
  history.pushState({}, "");
  window.addEventListener("popstate", () => {
    if (!$("sheet").hidden) closeSheet();
    else if (screen === "route") $("route-back").click();
    else if (screen === "routes" || screen === "maps") show(screen === "maps" && detail ? "route" : "map");
    else {
      history.back();
      return;
    }
    history.pushState({}, "");
  });
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) {
      if (rec) void call("rec_save", { rec });
      if (map) {
        const c = map.getCenter();
        void call("set_settings", { patch: { view: [c.lat, c.lng, map.getZoom()] } });
      }
    }
  });
}

function wireMap(): void {
  onReady(() => {
    map.on("dragstart", () => {
      if (follow) {
        follow = 0;
        paintFollow();
      }
    });
    map.on("rotate", () => {
      $("north-needle").style.transform = `rotate(${-map.getBearing()}deg)`;
    });
    map.on("moveend", () => {
      updateNetChip();
      if (screen === "maps") void updateEstimate();
    });
  });
}

async function start(): Promise<void> {
  if (!inApp) {
    const { mockBackend } = await import("./mock");
    setMock(mockBackend());
  }
  V = await call<View>("state");
  const v = V.settings.view;
  initMap(v ? [v[1], v[0]] : [-3.05, 54.45], v ? v[2] : 10.5);
  wire();
  wireMap();
  wireBox();
  await refresh();
  await resume();
  onKit<Fix>("location", (f) => void onFix(f));
  onKit<{ deg: number; trueNorth: boolean }>("heading", (h) => {
    heading = h.deg;
    setHeading(h.deg);
    if (follow === 2) map.easeTo({ bearing: h.deg, duration: 200 });
  });
  onKit<Providers>("providers", (p) => {
    providers = p;
    updateGpsChip();
  });
  onKit<TrackState>("resumed", () => {
    if (rec) void pullPoints();
  });
  if (inApp) void listen<PackEvent>("pack", (e) => onPackEvent(e.payload));
  show("map");
  renderPanel();
  drawOverlays();
  void setupChrome("#f2f4ee", false).then(() => {
    setMapBottom();
    if (screen === "maps") placeBox();
  });
  if (onMobile) {
    if ((await locationPermission()) === "granted") await startLocation();
    else if (!V.settings.onboarded) locationSheet();
  }
}

// Screen tests drive the app through these.
(window as unknown as { __tk: unknown }).__tk = {
  state: () => ({ screen, follow, rec: rec ? { pts: rec.pts.length, spots: rec.spots.length, distance: recDistance } : null, course: course ? { id: course.id, name: course.name } : null, live, fix, packs: V?.packs.length, routes: V?.routes.length }),
  importText: (text: string, name: string) => importText(text, name),
  fix: (lat: number, lon: number, accuracy = 6, alt?: number) => onFix({ lat, lon, accuracy, alt, time: Date.now() }),
  heading: (deg: number) => {
    heading = deg;
    setHeading(deg);
  },
  openRoute: (id: string) => openRoute(id),
  openMaps: () => openMaps(),
  refresh: () => refresh(),
  view: () => V,
  map: () => map,
  platform,
};

void start();
