#!/usr/bin/env python3
"""Writes a GPX of a real footpath from OpenStreetMap (Overpass API), for the screen tests.
Usage: trail_gpx.py "<way name>" <south,west,north,east> <out.gpx> [reverse]
Falls back to a straight-ish synthetic path between the box corners if Overpass fails."""
import json, math, sys, urllib.parse, urllib.request

name, box, out = sys.argv[1], sys.argv[2], sys.argv[3]
rev = len(sys.argv) > 4 and sys.argv[4] == "reverse"
s, w, n, e = map(float, box.split(","))
q = f'[out:json][timeout:60];way["name"="{name}"]({s},{w},{n},{e});out geom;'
pts = []
try:
    req = urllib.request.Request("https://overpass-api.de/api/interpreter", data=urllib.parse.urlencode({"data": q}).encode(),
                                 headers={"User-Agent": "Trailkeeper-screen-tests/1.0 (github.com/anuragstpl/trailkeeper-app)"})
    ways = [[(g["lat"], g["lon"]) for g in el["geometry"]] for el in json.load(urllib.request.urlopen(req, timeout=90))["elements"] if el.get("geometry")]
    # join the ways end to end into one line, starting from a loose end
    key = lambda p: (round(p[0], 6), round(p[1], 6))
    def ends(ws):
        c = {}
        for wy in ws:
            for p in (wy[0], wy[-1]):
                c[key(p)] = c.get(key(p), 0) + 1
        return c
    best = []
    cnt = ends(ways)
    starts = [wy for wy in ways if cnt[key(wy[0])] == 1 or cnt[key(wy[-1])] == 1] or ways[:1]
    for st in starts:
        left = [wy for wy in ways if wy is not st]
        line = list(st) if cnt[key(st[0])] == 1 else list(reversed(st))
        grew = True
        while grew:
            grew = False
            for wy in left:
                if key(wy[0]) == key(line[-1]):
                    line += wy[1:]; left.remove(wy); grew = True; break
                if key(wy[-1]) == key(line[-1]):
                    line += list(reversed(wy))[1:]; left.remove(wy); grew = True; break
        if len(line) > len(best):
            best = line
    pts = best
except Exception as ex:
    print("overpass failed:", ex, file=sys.stderr)
if len(pts) < 10:
    pts = [(s + (n - s) * t / 60 + 0.002 * math.sin(t / 4), w + (e - w) * t / 60) for t in range(61)]
if rev:
    pts.reverse()
with open(out, "w") as f:
    f.write('<?xml version="1.0" encoding="UTF-8"?>\n<gpx version="1.1" creator="Trailkeeper tests" xmlns="http://www.topografix.com/GPX/1/1">\n')
    f.write(f"<trk><name>{name}</name><trkseg>\n")
    for la, lo in pts:
        f.write(f'<trkpt lat="{la:.6f}" lon="{lo:.6f}"/>\n')
    f.write("</trkseg></trk></gpx>\n")
print(len(pts), "points", pts[0], pts[-1])
