# Trailkeeper

Offline trail maps and GPS for hiking, on Android and iOS. Save the area you're going to
as a map that works with no signal (paths, contours, hill shading, water, huts and peaks),
import a route as GPX or record your own, and follow it: distance and climb left, the time
it will take at your own pace, a warning if you'd finish after sunset, and a way back along
your own path. Recording carries on with the screen off. Free, with one banner ad: no
subscription, no account, no limit on maps or routes.

Built with [Tauri 2](https://tauri.app): a Rust core shared by Android and iOS, MapLibre GL
for the map, and an HTML/TypeScript interface.

## What it fixes

The 1- and 2-star reviews of popular hiking apps keep coming back to the same things, so:

- **"Offline maps are behind a subscription"**: saving maps is free, as many areas as you like.
- **"Navigation and the way back are paid"**: following a route, time left and the way
  back are all free.
- **"It stopped recording when the screen turned off"**: recording runs as a proper
  location service (Android) or with background location (iOS).
- **"The time estimates are useless"**: times come from Tobler's hiking function on the
  route's own climb, scaled by the pace learned from your recorded hikes.

## Maps

Vector tiles come from [OpenFreeMap](https://openfreemap.org) (OpenMapTiles schema, ©
OpenStreetMap contributors) and terrain from the AWS open
[terrain tiles](https://registry.opendata.aws/terrain-tiles/) (Terrarium encoding).
Offline areas follow OpenFreeMap's rules for apps: each download is at most 3,000 tiles and
50 MB, with 4 requests at a time and the app's own User-Agent; bigger areas are saved as
several downloads. Contours are drawn on the phone from the terrain with
[maplibre-contour](https://github.com/onthegomap/maplibre-contour).

## Layout

| Path | What |
| --- | --- |
| `crates/trailkeeper-core` | GPX, track statistics, pace, following a route, sunrise/sunset, tile areas, the SQLite tile store (with tests) |
| `src-tauri` | App commands, the `tk://` tile protocol the map reads, the map downloader |
| `plugins/mobilekit` | Native bits: GPS and compass, the recording service, AdMob banner, insets, share sheet (Kotlin + Swift) |
| `src` | Screens: map and live panel, routes, trail details, offline maps |
| `scripts/smoke` | Emulator and simulator walkthroughs on Snowdon's paths |
| `branding` | Icon and store graphics |

## Build

```
npm ci
npm run tauri android build -- --aab
```

Tests: `cargo test --manifest-path crates/trailkeeper-core/Cargo.toml`.
Browser preview of the screens with sample routes: `npm run dev`, then open `?sample=1`
(there are no map tiles in a plain browser).

Privacy policy: [PRIVACY.md](PRIVACY.md).
