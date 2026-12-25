#!/usr/bin/env bash
# Smoke test on an emulator or simulator, on a real trail (Snowdon's Llanberis Path):
# the map online, import a GPX, navigate it while GPS moves along it (recording with the
# screen's position, mark a spot), save the area offline, turn the network off, finish and
# save the hike, share it as GPX, then reopen the app.
PKG=com.anuragstpl.trailkeeper
source "$(dirname "$0")/${SMOKE_HEAD:-head.sh}"
IOS=0; [ "${SMOKE_HEAD:-head.sh}" = ios-head.sh ] && IOS=1
python3 "$HERE/trail_gpx.py" "Llanberis Path" "53.06,-4.15,53.13,-4.06" "$OUT/route.gpx" | tee -a "$OUT/js.log"
GPX=$(python3 -c "import json,sys; print(json.dumps(open('$OUT/route.gpx').read()))")
# the first points of the path, to walk along
WALK=$(python3 -c "
import re; pts=re.findall(r'lat=\"([-\d.]+)\" lon=\"([-\d.]+)\"', open('$OUT/route.gpx').read())
step=max(1,len(pts)//60)
for la,lo in pts[:len(pts)//2:step][:24]: print(lo, la)")
geo() { adb emu geo fix "$1" "$2" 120 >/dev/null 2>&1; }
geo $(echo "$WALK" | head -1)
sleep 3
shot 01-start
connect
W='const w=ms=>new Promise(r=>setTimeout(r,ms)); const $=id=>document.getElementById(id);'
js "JSON.stringify({banner: getComputedStyle(document.documentElement).getPropertyValue('--banner'), top: getComputedStyle(document.documentElement).getPropertyValue('--top'), chip: document.getElementById('chip-net-t').innerText, gps: document.getElementById('chip-gps-t').innerText})"
sleep 12
js "(async()=>{$W const s=window.__tk.state(); return JSON.stringify({fix: s.fix, screen: s.screen})})()"
shot 02-map-online
js "(async()=>{$W const m = await window.__tk.importText($GPX, 'llanberis-path.gpx'); await w(2500); return JSON.stringify(m && {name: m.name, km: m.stats.distance, gain: m.stats.gain, shape: m.shape}) + ' | ' + document.getElementById('route-body').innerText.slice(0,200).replace(/\n/g,' ')})()"
sleep 4; shot 03-route
js "(async()=>{$W \$('route-go').click(); await w(3000); return JSON.stringify(window.__tk.state().course) + ' rec=' + JSON.stringify(window.__tk.state().rec)})()"
echo "$WALK" | while read -r lo la; do geo "$lo" "$la"; sleep 1.5; done
sleep 3
js "(async()=>{$W return JSON.stringify(window.__tk.state().rec) + ' | ' + document.getElementById('panel-live').innerText.replace(/\n/g,' ').slice(0,220)})()"
adb shell dumpsys notification --noredact 2>/dev/null | grep -A3 "pkg=$PKG" | grep -m3 -E "android.title|android.text" | tee -a "$OUT/js.log"
shot 04-navigating
js "(async()=>{$W \$('btn-spot').click(); await w(600); \$('spot-view').click(); \$('spot-note').value='Great view of the lake'; \$('spot-save').click(); await w(800); return JSON.stringify(window.__tk.state().rec)})()"
shot 05-spot
# save the area around the route for offline use
js "(async()=>{$W await window.__tk.openMaps(); await w(3500); return document.getElementById('area-size').innerText})()"
shot 06-maps
js "(async()=>{$W \$('btn-download').click(); await w(800); \$('pk-go').click(); await w(1500); return JSON.stringify(window.__tk.view().packs.map(p=>p.status))})()"
for i in $(seq 1 60); do
  S=$(js "(async()=>{await window.__tk.refresh(); const p=window.__tk.view().packs[0]; return p ? p.status + ' ' + p.tiles + ' ' + p.bytes : 'none'})()")
  case "$S" in *ready*|*partial*) break ;; esac
  sleep 4
done
echo "pack: $S" | tee -a "$OUT/js.log"
shot 07-saved
if [ "$IOS" = 0 ]; then
  adb shell svc wifi disable; adb shell svc data disable; sleep 4
  js "(async()=>{$W document.getElementById('maps-back').click(); await w(1500); window.dispatchEvent(new Event('offline')); await w(500); return document.getElementById('chip-net-t').innerText})()"
  sleep 4; shot 08-offline
fi
js "(async()=>{$W \$('btn-stop').click(); await w(700); return document.getElementById('sheet').innerText.slice(0,200).replace(/\n/g,' ')})()"
shot 09-finish
js "(async()=>{$W \$('fin-save').click(); await w(3500); return JSON.stringify(window.__tk.view().routes.map(r=>[r.name, r.source, Math.round(r.stats.distance)]))})()"
shot 10-saved-hike
if [ "$IOS" = 0 ]; then
  adb shell svc wifi enable; adb shell svc data enable
  js "(async()=>{$W \$('route-more').click(); await w(600); \$('rm-share').click(); await w(3000); return 'share'})()"
  shot 11-share
  adb shell input keyevent KEYCODE_BACK; sleep 2
fi
adb shell am force-stop "$PKG"; sleep 2
adb shell am start -W -n "$PKG/.MainActivity"; sleep 12
connect
js "(async()=>{const s=window.__tk.state(); return JSON.stringify({routes: s.routes, packs: s.packs, rec: s.rec})})()"
shot 12-reopened
finish
