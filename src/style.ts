// The hiking map style: OpenMapTiles vector data (OpenFreeMap), terrain shading and
// contour lines, in Trailkeeper's colours. Text is drawn on the phone (MapLibre's local
// glyphs) with Archivo for Latin letters and the phone's own fonts for other scripts.
import type { StyleSpecification } from "maplibre-gl";

export const C = {
  bg: "#e9eedf",
  wood: "#c9dcb4",
  grass: "#dde8c9",
  farm: "#e8ecd6",
  rock: "#dcd7cb",
  ice: "#f2f6f8",
  sand: "#eee5cb",
  wet: "#d3e3d4",
  park: "#d2e3c0",
  town: "#e5e2da",
  water: "#a8cbe6",
  waterLine: "#7aaedc",
  contour: "#cdbb8f",
  contourMajor: "#a88f5c",
  path: "#a8501f",
  track: "#9a7a4e",
  road: "#ffffff",
  roadCase: "#bcb5a8",
  major: "#fbf3df",
  majorCase: "#c6a96b",
  building: "#d9d2c6",
  ink: "#14281f",
  muted: "#55675b",
  route: "#d9481c",
  walked: "#7b3fe4",
  me: "#2c74b3",
};

const name: any = ["coalesce", ["get", "name"], ["get", "name_en"], ["get", "name:latin"]];

export function hikingStyle(origin: string, contoursUrl: string | null, demUrl: string, opts: { contours: boolean; shading: boolean }): StyleSpecification {
  const fonts = (w: number) => [
    { url: `${origin}/fonts/archivo-latin-${w}-normal.woff2`, "unicode-range": ["U+0000-00FF", "U+0131", "U+0152-0153", "U+02BB-02BC", "U+02C6", "U+02DA", "U+02DC", "U+2000-206F", "U+20AC", "U+2122", "U+2191", "U+2193", "U+2212", "U+2215", "U+FEFF", "U+FFFD"] },
    { url: `${origin}/fonts/archivo-latin-ext-${w}-normal.woff2`, "unicode-range": ["U+0100-02AF", "U+0304", "U+0308", "U+0329", "U+1E00-1E9F", "U+1EF2-1EFF", "U+2020", "U+20A0-20AB", "U+20AD-20C0", "U+2113", "U+2C60-2C7F", "U+A720-A7FF"] },
  ];
  const sources: any = {
    omt: { type: "vector", tiles: ["tk://v/{z}/{x}/{y}"], minzoom: 0, maxzoom: 14, attribution: '<a href="https://openfreemap.org">OpenFreeMap</a> <a href="https://www.openmaptiles.org/">© OpenMapTiles</a> Data from <a href="https://www.openstreetmap.org/copyright">OpenStreetMap</a>' },
    dem: { type: "raster-dem", tiles: [demUrl], encoding: "terrarium", tileSize: 256, minzoom: 0, maxzoom: 12, attribution: "Terrain: Mapzen, AWS" },
  };
  if (contoursUrl) sources.contours = { type: "vector", tiles: [contoursUrl], minzoom: 10, maxzoom: 15 };
  const text = (_size: number, color = C.ink, halo = "#ffffff") => ({ "text-color": color, "text-halo-color": halo, "text-halo-width": 1.4, "text-halo-blur": 0.2 });
  const layers: any[] = [
    { id: "bg", type: "background", paint: { "background-color": C.bg } },
    {
      id: "landcover", type: "fill", source: "omt", "source-layer": "landcover",
      paint: {
        "fill-color": ["match", ["get", "class"], "wood", C.wood, "grass", C.grass, "farmland", C.farm, "rock", C.rock, "ice", C.ice, "sand", C.sand, "wetland", C.wet, C.grass],
        "fill-opacity": ["match", ["get", "class"], "wood", 0.95, 0.7],
      },
    },
    {
      id: "landuse", type: "fill", source: "omt", "source-layer": "landuse",
      filter: ["in", ["get", "class"], ["literal", ["residential", "suburb", "neighbourhood", "commercial", "industrial", "village", "town", "city"]]],
      paint: { "fill-color": C.town, "fill-opacity": 0.8 },
    },
    { id: "park", type: "fill", source: "omt", "source-layer": "park", paint: { "fill-color": C.park, "fill-opacity": 0.35 } },
    { id: "park-line", type: "line", source: "omt", "source-layer": "park", minzoom: 9, paint: { "line-color": "#7fa36a", "line-width": 1, "line-dasharray": [3, 2], "line-opacity": 0.6 } },
  ];
  if (opts.shading) {
    layers.push({
      id: "shading", type: "hillshade", source: "dem", maxzoom: 17,
      paint: { "hillshade-exaggeration": 0.38, "hillshade-shadow-color": "#5d6e58", "hillshade-highlight-color": "#ffffff", "hillshade-accent-color": "#7d8a70", "hillshade-illumination-direction": 315 },
    });
  }
  if (contoursUrl && opts.contours) {
    layers.push(
      { id: "contour", type: "line", source: "contours", "source-layer": "contours", filter: ["!=", ["get", "level"], 1], paint: { "line-color": C.contour, "line-width": ["interpolate", ["linear"], ["zoom"], 11, 0.5, 15, 0.9] } },
      { id: "contour-major", type: "line", source: "contours", "source-layer": "contours", filter: ["==", ["get", "level"], 1], paint: { "line-color": C.contourMajor, "line-width": ["interpolate", ["linear"], ["zoom"], 11, 0.9, 15, 1.5] } },
    );
  }
  layers.push(
    { id: "water", type: "fill", source: "omt", "source-layer": "water", paint: { "fill-color": C.water } },
    {
      id: "waterway", type: "line", source: "omt", "source-layer": "waterway", minzoom: 8,
      paint: { "line-color": C.waterLine, "line-width": ["interpolate", ["linear"], ["zoom"], 8, ["match", ["get", "class"], "river", 1, 0.3], 14, ["match", ["get", "class"], "river", 3, "canal", 2, 1.2]] },
    },
    { id: "building", type: "fill", source: "omt", "source-layer": "building", minzoom: 13, paint: { "fill-color": C.building, "fill-outline-color": "#c4bcae" } },
    { id: "boundary", type: "line", source: "omt", "source-layer": "boundary", filter: ["<=", ["get", "admin_level"], 4], paint: { "line-color": "#9d8fb0", "line-width": 1, "line-dasharray": [4, 2, 1, 2] } },
    {
      id: "road-case", type: "line", source: "omt", "source-layer": "transportation", minzoom: 8,
      filter: ["in", ["get", "class"], ["literal", ["motorway", "trunk", "primary", "secondary", "tertiary", "minor", "service"]]],
      layout: { "line-cap": "round", "line-join": "round" },
      paint: {
        "line-color": ["match", ["get", "class"], ["motorway", "trunk", "primary"], C.majorCase, C.roadCase],
        "line-width": ["interpolate", ["exponential", 1.5], ["zoom"], 8, ["match", ["get", "class"], ["motorway", "trunk", "primary"], 2, 0.6], 16, ["match", ["get", "class"], ["motorway", "trunk", "primary"], 14, ["secondary", "tertiary"], 11, 7]],
      },
    },
    {
      id: "road", type: "line", source: "omt", "source-layer": "transportation", minzoom: 8,
      filter: ["in", ["get", "class"], ["literal", ["motorway", "trunk", "primary", "secondary", "tertiary", "minor", "service"]]],
      layout: { "line-cap": "round", "line-join": "round" },
      paint: {
        "line-color": ["match", ["get", "class"], ["motorway", "trunk", "primary"], C.major, C.road],
        "line-width": ["interpolate", ["exponential", 1.5], ["zoom"], 8, ["match", ["get", "class"], ["motorway", "trunk", "primary"], 1.2, 0.3], 16, ["match", ["get", "class"], ["motorway", "trunk", "primary"], 11, ["secondary", "tertiary"], 8.5, 5]],
      },
    },
    {
      id: "track", type: "line", source: "omt", "source-layer": "transportation", minzoom: 11,
      filter: ["==", ["get", "class"], "track"],
      paint: { "line-color": C.track, "line-width": ["interpolate", ["linear"], ["zoom"], 11, 0.8, 16, 2.4], "line-dasharray": [3, 1.5] },
    },
    {
      id: "path", type: "line", source: "omt", "source-layer": "transportation", minzoom: 11,
      filter: ["==", ["get", "class"], "path"],
      paint: { "line-color": C.path, "line-width": ["interpolate", ["linear"], ["zoom"], 11, 0.7, 16, 2.2], "line-dasharray": [2, 1.4] },
    },
    { id: "rail", type: "line", source: "omt", "source-layer": "transportation", filter: ["==", ["get", "class"], "rail"], paint: { "line-color": "#8c8c8c", "line-width": 1.2, "line-dasharray": [5, 2] } },
  );
  if (contoursUrl && opts.contours) {
    layers.push({
      id: "contour-label", type: "symbol", source: "contours", "source-layer": "contours", minzoom: 13,
      filter: ["==", ["get", "level"], 1],
      layout: { "symbol-placement": "line", "text-field": ["concat", ["number-format", ["get", "ele"], {}], ""], "text-font": ["Archivo Medium"], "text-size": 10, "text-max-angle": 30 },
      paint: text(10, "#8a7448", "#f3efe2"),
    });
  }
  layers.push(
    {
      id: "water-name", type: "symbol", source: "omt", "source-layer": "water_name",
      layout: { "text-field": name, "text-font": ["Archivo Medium Italic", "Archivo Medium"], "text-size": 12, "symbol-placement": "point" },
      paint: text(12, "#3b6f9e", "#eef5fa"),
    },
    {
      id: "waterway-name", type: "symbol", source: "omt", "source-layer": "waterway", minzoom: 12,
      layout: { "text-field": name, "text-font": ["Archivo Medium"], "text-size": 11, "symbol-placement": "line" },
      paint: text(11, "#3b6f9e", "#eef5fa"),
    },
    {
      id: "road-name", type: "symbol", source: "omt", "source-layer": "transportation_name", minzoom: 13,
      layout: { "text-field": name, "text-font": ["Archivo Medium"], "text-size": 11, "symbol-placement": "line" },
      paint: text(11, C.muted),
    },
    {
      id: "poi", type: "symbol", source: "omt", "source-layer": "poi", minzoom: 12,
      filter: ["in", ["get", "subclass"], ["literal", ["alpine_hut", "wilderness_hut", "shelter", "drinking_water", "spring", "viewpoint", "camp_site", "picnic_site", "parking", "toilets", "information"]]],
      layout: {
        "text-field": ["concat", ["match", ["get", "subclass"], ["drinking_water", "spring"], "● ", ["alpine_hut", "wilderness_hut", "shelter"], "■ ", "viewpoint", "◉ ", "camp_site", "▲ ", "· "], ["coalesce", name, ["match", ["get", "subclass"], "drinking_water", "Water", "spring", "Spring", "viewpoint", "Viewpoint", "shelter", "Shelter", "parking", "Parking", ""]]],
        "text-font": ["Archivo Medium"], "text-size": 11, "text-anchor": "left", "text-offset": [0.2, 0], "text-optional": true,
      },
      paint: { ...text(11, C.muted), "text-color": ["match", ["get", "subclass"], ["drinking_water", "spring"], "#2c74b3", ["alpine_hut", "wilderness_hut", "shelter"], "#8a3b12", C.muted] },
    },
    {
      id: "peak", type: "symbol", source: "omt", "source-layer": "mountain_peak", minzoom: 9,
      filter: ["in", ["get", "class"], ["literal", ["peak", "volcano", "saddle"]]],
      layout: {
        "text-field": ["format", ["match", ["get", "class"], "saddle", "⌒ ", "▲ "], {}, name, { "font-scale": 1 }, ["case", ["has", "ele"], ["concat", "\n", ["number-format", ["get", "ele"], {}], " m"], ""], { "font-scale": 0.85 }],
        "text-font": ["Archivo SemiBold"], "text-size": 12, "text-anchor": "top", "text-max-width": 9,
      },
      paint: text(12, "#4a3a1f", "#f6f2e6"),
    },
    {
      id: "place", type: "symbol", source: "omt", "source-layer": "place",
      filter: ["in", ["get", "class"], ["literal", ["city", "town", "village", "hamlet", "suburb", "locality"]]],
      layout: {
        "text-field": name, "text-font": ["Archivo SemiBold"], "text-max-width": 8,
        "text-size": ["match", ["get", "class"], "city", 16, "town", 14, "village", 12.5, 11],
      },
      paint: text(13, C.ink),
    },
  );
  return {
    version: 8,
    sources,
    layers,
    "font-faces": {
      "Archivo Medium": fonts(500),
      "Archivo Medium Italic": fonts(500),
      "Archivo SemiBold": fonts(600),
    },
  } as unknown as StyleSpecification;
}
