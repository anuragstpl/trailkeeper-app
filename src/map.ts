/// <reference types="geojson" />
// The map: MapLibre with the hiking style, tiles from the app's `tk` protocol (saved areas
// first, then the online cache, then OpenFreeMap), terrain contours drawn on the phone, and
// the overlays: the route, the walked track, waypoints and you.
import * as maplibregl from "maplibre-gl";
import type { GeoJSONSource, LngLatBoundsLike } from "maplibre-gl";
import "maplibre-gl/dist/maplibre-gl.css";
// MapLibre's worker, bundled with what it imports (its default lookup can't find it in an app)
import workerUrl from "maplibre-gl/dist/maplibre-gl-worker.mjs?worker&url";
import mlcontour from "maplibre-contour";
import { C, hikingStyle } from "./style";
import { inApp, platform, tileBase } from "./native";

export type Pt = { lat: number; lon: number; ele?: number | null; t?: number | null };
export type W = { lat: number; lon: number; name: string; kind: string; note?: string };

export let map: maplibregl.Map;
let me: maplibregl.Marker | null = null;
let meEl: HTMLElement;
let ready = false;
const whenReady: (() => void)[] = [];
export const layerOpts = { contours: true, shading: true };
let contoursUrl: string | null = null;
let demUrl = "tk://d/{z}/{x}/{y}";

const empty = (): GeoJSON.FeatureCollection => ({ type: "FeatureCollection", features: [] });

function line(pts: Pt[]): GeoJSON.Feature {
  return { type: "Feature", properties: {}, geometry: { type: "LineString", coordinates: pts.map((p) => [p.lon, p.lat]) } };
}

export function onReady(f: () => void): void {
  if (ready) f();
  else whenReady.push(f);
}

export function initMap(center: [number, number], zoom: number): void {
  maplibregl.setWorkerUrl(workerUrl);
  const base = tileBase();
  maplibregl.addProtocol("tk", async (params, abort) => {
    if (!base) throw new Error("offline preview");
    const path = params.url.slice("tk://".length);
    const r = await fetch(`${base}/${path}`, { signal: abort.signal });
    if (r.status === 204) return { data: new ArrayBuffer(0) };
    if (!r.ok) {
      if (path.startsWith("v/")) return { data: new ArrayBuffer(0) };
      throw new Error(`tile ${r.status}`);
    }
    return { data: await r.arrayBuffer() };
  });
  if (base) {
    const dem = new mlcontour.DemSource({
      url: `${base}/d/{z}/{x}/{y}`,
      encoding: "terrarium",
      maxzoom: 12,
      minzoom: 5,
      // outside a saved area with no connection, fall back to the coarser terrain that is saved
      sparse: true,
      // custom URL schemes can only be fetched from the page itself on iOS
      worker: platform === "android",
      cacheSize: 60,
      timeoutMs: 20_000,
    });
    dem.setupMaplibre(maplibregl);
    demUrl = dem.sharedDemProtocolUrl;
    contoursUrl = dem.contourProtocolUrl({
      thresholds: { 10: [200, 1000], 11: [100, 500], 12: [50, 250], 13: [20, 100], 14: [20, 100], 15: [10, 50] },
      elevationKey: "ele",
      levelKey: "level",
      contourLayer: "contours",
      overzoom: 1,
    });
  }
  map = new maplibregl.Map({
    container: "map",
    style: hikingStyle(location.origin, contoursUrl, demUrl, layerOpts),
    center,
    zoom,
    maxZoom: 17.5,
    attributionControl: { compact: true },
    pitchWithRotate: false,
    dragRotate: true,
    touchPitch: false,
    fadeDuration: 150,
    cancelPendingTileRequestsWhileZooming: true,
  });
  map.touchZoomRotate.enableRotation();
  map.on("load", () => {
    // keep the credits to the small (i) button until tapped
    document.querySelector(".maplibregl-ctrl-attrib")?.classList.remove("maplibregl-compact-show");
    addOverlays();
    ready = true;
    whenReady.splice(0).forEach((f) => f());
  });
  map.on("error", (e) => {
    const m = String((e as unknown as { error?: Error }).error?.message ?? "");
    if (!/tile|offline preview|Failed to fetch|AbortError|404/.test(m)) console.warn("map", m);
  });
  meEl = document.createElement("div");
  meEl.className = "me";
  meEl.innerHTML = `<i class="cone"></i><i class="dot"></i>`;
  injectMarkerCss();
}

function injectMarkerCss(): void {
  const s = document.createElement("style");
  s.textContent = `
  .me { width: 64px; height: 64px; position: relative; pointer-events: none; }
  .me .dot { position: absolute; left: 22px; top: 22px; width: 20px; height: 20px; border-radius: 50%; background: ${C.me}; border: 3px solid #fff; box-shadow: 0 1px 5px rgba(0,0,0,.35); }
  .me .cone { position: absolute; left: 12px; top: -6px; width: 40px; height: 44px; background: radial-gradient(ellipse at 50% 100%, rgba(44,116,179,.55), rgba(44,116,179,0) 70%); clip-path: polygon(50% 100%, 0 0, 100% 0); display: none; }
  .me.has-heading .cone { display: block; }
  .me.stale .dot { background: #8a9aa7; }
  .wpt-pin { width: 28px; height: 28px; border-radius: 50%; background: #fff; border: 2px solid ${C.ink}; display: grid; place-items: center; font-size: 13px; box-shadow: 0 1px 4px rgba(0,0,0,.3); }`;
  document.head.appendChild(s);
}

function addOverlays(): void {
  for (const id of ["route", "route-done", "track", "accuracy", "wpts", "goal"]) map.addSource(id, { type: "geojson", data: empty() });
  map.addLayer({ id: "accuracy-fill", type: "fill", source: "accuracy", paint: { "fill-color": C.me, "fill-opacity": 0.12 } });
  map.addLayer({ id: "route-case", type: "line", source: "route", layout: { "line-cap": "round", "line-join": "round" }, paint: { "line-color": "#ffffff", "line-width": ["interpolate", ["linear"], ["zoom"], 8, 4, 15, 8] } });
  map.addLayer({ id: "route-line", type: "line", source: "route", layout: { "line-join": "round" }, paint: { "line-color": C.route, "line-width": ["interpolate", ["linear"], ["zoom"], 8, 2.5, 15, 4.5], "line-dasharray": [1.6, 1] } });
  map.addLayer({ id: "route-done-case", type: "line", source: "route-done", layout: { "line-cap": "round", "line-join": "round" }, paint: { "line-color": "#ffffff", "line-width": ["interpolate", ["linear"], ["zoom"], 8, 4, 15, 8] } });
  map.addLayer({ id: "route-done", type: "line", source: "route-done", layout: { "line-cap": "round", "line-join": "round" }, paint: { "line-color": C.route, "line-width": ["interpolate", ["linear"], ["zoom"], 8, 2.5, 15, 4.5], "line-opacity": 0.45 } });
  map.addLayer({ id: "track-case", type: "line", source: "track", layout: { "line-cap": "round", "line-join": "round" }, paint: { "line-color": "#ffffff", "line-width": ["interpolate", ["linear"], ["zoom"], 8, 4, 15, 8] } });
  map.addLayer({ id: "track-line", type: "line", source: "track", layout: { "line-cap": "round", "line-join": "round" }, paint: { "line-color": C.walked, "line-width": ["interpolate", ["linear"], ["zoom"], 8, 2.5, 15, 4.5] } });
  map.addLayer({
    id: "goal", type: "circle", source: "goal",
    paint: { "circle-radius": 7, "circle-color": ["match", ["get", "kind"], "start", "#14281f", C.route], "circle-stroke-color": "#ffffff", "circle-stroke-width": 2.5 },
  });
  map.addLayer({
    id: "wpts-dot", type: "circle", source: "wpts",
    paint: {
      "circle-radius": 9,
      "circle-color": "#ffffff",
      "circle-stroke-width": 2.5,
      "circle-stroke-color": ["match", ["get", "kind"], "water", "#2c74b3", "peak", C.route, "flag", C.route, "danger", "#b3261e", "hut", "#8a3b12", "camp", "#1f6b45", "view", "#14281f", "#14281f"],
    },
  });
  map.addLayer({
    id: "wpts-label", type: "symbol", source: "wpts", minzoom: 11,
    layout: { "text-field": ["get", "name"], "text-font": ["Archivo SemiBold"], "text-size": 12, "text-anchor": "left", "text-offset": [1.1, 0], "text-optional": true },
    paint: { "text-color": C.ink, "text-halo-color": "#ffffff", "text-halo-width": 1.6 },
  });
}

export function setRoute(pts: Pt[] | null, done: Pt[] | null = null): void {
  onReady(() => {
    (map.getSource("route") as GeoJSONSource).setData(pts && pts.length > 1 ? { type: "FeatureCollection", features: [line(pts)] } : empty());
    (map.getSource("route-done") as GeoJSONSource).setData(done && done.length > 1 ? { type: "FeatureCollection", features: [line(done)] } : empty());
    const ends: GeoJSON.Feature[] = [];
    if (pts && pts.length > 1) {
      ends.push({ type: "Feature", properties: { kind: "start" }, geometry: { type: "Point", coordinates: [pts[0].lon, pts[0].lat] } });
    }
    (map.getSource("goal") as GeoJSONSource).setData({ type: "FeatureCollection", features: ends });
  });
}

export function setGoal(p: Pt | null, start: Pt | null): void {
  onReady(() => {
    const f: GeoJSON.Feature[] = [];
    if (start) f.push({ type: "Feature", properties: { kind: "start" }, geometry: { type: "Point", coordinates: [start.lon, start.lat] } });
    if (p) f.push({ type: "Feature", properties: { kind: "goal" }, geometry: { type: "Point", coordinates: [p.lon, p.lat] } });
    (map.getSource("goal") as GeoJSONSource).setData({ type: "FeatureCollection", features: f });
  });
}

export function setTrack(pts: Pt[]): void {
  onReady(() => (map.getSource("track") as GeoJSONSource).setData(pts.length > 1 ? { type: "FeatureCollection", features: [line(pts)] } : empty()));
}

export function setWpts(ws: W[]): void {
  onReady(() =>
    (map.getSource("wpts") as GeoJSONSource).setData({
      type: "FeatureCollection",
      features: ws.map((w) => ({ type: "Feature", properties: { name: w.name, kind: w.kind }, geometry: { type: "Point", coordinates: [w.lon, w.lat] } })),
    }),
  );
}

function circle(lat: number, lon: number, m: number): GeoJSON.Feature {
  const pts: number[][] = [];
  const dLat = m / 111_320;
  const dLon = m / (111_320 * Math.cos((lat * Math.PI) / 180));
  for (let i = 0; i <= 40; i++) {
    const a = (i / 40) * Math.PI * 2;
    pts.push([lon + dLon * Math.cos(a), lat + dLat * Math.sin(a)]);
  }
  return { type: "Feature", properties: {}, geometry: { type: "Polygon", coordinates: [pts] } };
}

export function setMe(lat: number, lon: number, accuracy: number, stale: boolean): void {
  onReady(() => {
    if (!me) me = new maplibregl.Marker({ element: meEl, rotationAlignment: "map", pitchAlignment: "map" }).setLngLat([lon, lat]).addTo(map);
    else me.setLngLat([lon, lat]);
    meEl.classList.toggle("stale", stale);
    (map.getSource("accuracy") as GeoJSONSource).setData(accuracy > 8 && accuracy < 2000 ? { type: "FeatureCollection", features: [circle(lat, lon, accuracy)] } : empty());
  });
}

export function setHeading(deg: number | null): void {
  if (!me) return;
  meEl.classList.toggle("has-heading", deg !== null);
  if (deg !== null) me.setRotation(deg);
}

export function fitPoints(pts: { lat: number; lon: number }[], padding: maplibregl.PaddingOptions, animate = true): void {
  if (!pts.length) return;
  let [w, s, e, n] = [180, 90, -180, -90];
  for (const p of pts) {
    w = Math.min(w, p.lon);
    e = Math.max(e, p.lon);
    s = Math.min(s, p.lat);
    n = Math.max(n, p.lat);
  }
  const b: LngLatBoundsLike = [
    [w, s],
    [e, n],
  ];
  onReady(() => map.fitBounds(b, { padding, maxZoom: 15.5, duration: animate ? 600 : 0 }));
}

export function restyle(): void {
  if (!map) return;
  const keep = ["route", "route-done", "track", "accuracy", "wpts", "goal"].map((id) => [id, (map.getSource(id) as GeoJSONSource | undefined)?.serialize?.()]);
  map.setStyle(hikingStyle(location.origin, contoursUrl, demUrl, layerOpts), {
    transformStyle: (prev, next) => {
      if (!prev) return next;
      const sources = { ...next.sources };
      const layers = [...next.layers];
      for (const [id] of keep) if (prev.sources[id as string]) sources[id as string] = prev.sources[id as string];
      for (const l of prev.layers) if (["accuracy-fill", "route-case", "route-line", "route-done-case", "route-done", "track-case", "track-line", "goal", "wpts-dot", "wpts-label"].includes(l.id)) layers.push(l);
      return { ...next, sources, layers };
    },
  });
}

/** True when tiles can't load in this preview (a plain browser). */
export const previewOnly = !inApp;
