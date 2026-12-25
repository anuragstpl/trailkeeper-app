#!/usr/bin/env bash
# Store screenshots (1080x1920) on Snowdon (Yr Wyddfa), with real paths from OpenStreetMap:
# the hiking map, navigating the Llanberis Path, marking a spot, the trail's details,
# offline maps and the routes list.
PKG=com.anuragstpl.trailkeeper
source "$(dirname "$0")/${SMOKE_HEAD:-head.sh}"
source "$(dirname "$0")/${STORE_HEAD:-store-head.sh}"
BOX="53.055,-4.15,53.125,-4.03"
python3 "$HERE/trail_gpx.py" "Llanberis Path" "$BOX" "$OUT/llanberis.gpx" | tee -a "$OUT/js.log"
python3 "$HERE/trail_gpx.py" "Pyg Track" "$BOX" "$OUT/pyg.gpx" | tee -a "$OUT/js.log"
python3 "$HERE/trail_gpx.py" "Miners' Track" "$BOX" "$OUT/miners.gpx" | tee -a "$OUT/js.log"
gpx() { python3 -c "import json; print(json.dumps(open('$OUT/$1.gpx').read()))"; }
# start where the Llanberis Path leaves the village
read -r LO LA < <(python3 -c "import re; p=re.findall(r'lat=\"([-\d.]+)\" lon=\"([-\d.]+)\"', open('$OUT/llanberis.gpx').read()); print(p[0][1], p[0][0])")
adb emu geo fix "$LO" "$LA" 110 >/dev/null 2>&1
store_setup
W='const w=ms=>new Promise(r=>setTimeout(r,ms)); const $=id=>document.getElementById(id);'
# save Snowdon for offline use (also gives the routes their heights)
js "(async()=>{$W window.__tk.map().jumpTo({center:[-4.088,53.088], zoom:12.4}); await w(1500); await window.__tk.openMaps(); await w(3000); return document.getElementById('area-size').innerText})()"
js "(async()=>{$W \$('btn-download').click(); await w(800); \$('pk-name').value='Yr Wyddfa (Snowdon)'; \$('pk-go').click(); await w(1500); return JSON.stringify(window.__tk.view().packs.map(p=>p.status))})()"
for i in $(seq 1 75); do
  S=$(js "(async()=>{await window.__tk.refresh(); const p=window.__tk.view().packs[0]; return p ? p.status : 'none'})()")
  case "$S" in *ready*|*partial*) break ;; esac
  sleep 4
done
echo "pack: $S" | tee -a "$OUT/js.log"
# a second, smaller area nearby
js "(async()=>{$W window.__tk.map().jumpTo({center:[-4.00,53.115], zoom:12.8}); await w(2500); \$('btn-download').click(); await w(800); \$('pk-name').value='Glyderau ridge'; \$('pk-go').click(); await w(1500); return 'second'})()"
for i in $(seq 1 60); do
  S=$(js "(async()=>{await window.__tk.refresh(); const p=window.__tk.view().packs[0]; return p ? p.status : 'none'})()")
  case "$S" in *ready*|*partial*) break ;; esac
  sleep 4
done
js "(async()=>{$W window.__tk.map().jumpTo({center:[-4.07,53.09], zoom:11.9}); await w(4000); return document.getElementById('storage-t').innerText})()"
sshot 4-offline-maps 2
# routes
js "(async()=>{$W \$('maps-back').click(); await w(500); await window.__tk.importText($(gpx miners), 'miners-track.gpx'); await w(800); await window.__tk.importText($(gpx pyg), 'pyg-track.gpx'); await w(800); const m = await window.__tk.importText($(gpx llanberis), 'llanberis-path.gpx'); await w(3500); return JSON.stringify(window.__tk.view().routes.map(r=>[r.name, Math.round(r.stats.distance), Math.round(r.stats.gain)]))})()"
sshot 3-trail-details 2
js "(async()=>{$W \$('route-back').click(); await w(1200); return document.getElementById('route-list').innerText.slice(0,200)})()"
sshot 5-routes 1
# the map on its own: contours, shading, paths and peaks around the summit
js "(async()=>{$W \$('routes-back').click(); await w(500); window.__tk.map().jumpTo({center:[-4.082,53.073], zoom:14.2, bearing:0}); await w(6000); return 'map'})()"
sshot 1-map 2
# navigate the Llanberis Path from the start, walking a third of the way up
js "(async()=>{$W const id = window.__tk.view().routes.find(r=>r.name.includes('Llanberis')).id; await window.__tk.openRoute(id); await w(1500); \$('route-go').click(); await w(3000); return JSON.stringify(window.__tk.state().course)})()"
python3 -c "
import re; p=re.findall(r'lat=\"([-\d.]+)\" lon=\"([-\d.]+)\"', open('$OUT/llanberis.gpx').read())
n=len(p); step=max(1,n//120)
for la,lo in p[:int(n*0.42):step]: print(lo, la)" | while read -r lo la; do adb emu geo fix "$lo" "$la" 400 >/dev/null 2>&1; sleep 1.2; done
sleep 4
js "(async()=>{$W window.__tk.heading(200); const s=window.__tk.state(); window.__tk.map().easeTo({center:[s.fix.lon, s.fix.lat], zoom:14.6, duration:0}); await w(5000); return document.getElementById('panel-live').innerText.replace(/\n/g,' ')})()"
sshot 2-navigate 2
js "(async()=>{$W \$('btn-spot').click(); await w(600); \$('spot-view').click(); \$('spot-note').value='Llyn Du\\'r Arddu below the cliffs'; await w(400); return 'spot'})()"
sshot 6-mark-spot 1
finish
