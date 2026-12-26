#!/usr/bin/env bash
# Screen recording for Google Play's foreground service declaration: start recording a hike,
# leave the app, and show the "Recording" notification keeping count of the distance while
# the app is in the background (location foreground service), then come back and save.
PKG=com.anuragstpl.trailkeeper
source "$(dirname "$0")/head.sh"
python3 "$HERE/trail_gpx.py" "Llanberis Path" "53.06,-4.15,53.13,-4.06" "$OUT/route.gpx" | tee -a "$OUT/js.log"
WALK=$(python3 -c "
import re, math
pts=[(float(a),float(b)) for a,b in re.findall(r'lat=\"([-\d.]+)\" lon=\"([-\d.]+)\"', open('$OUT/route.gpx').read())]
def d(a,b):
    k=math.cos(math.radians(a[0])); return math.hypot((b[0]-a[0])*111320, (b[1]-a[1])*111320*k)
out=[pts[0]]; carry=0.0
for a,b in zip(pts,pts[1:]):
    L=d(a,b); t=9.0-carry
    while t<=L:
        f=t/L; out.append((a[0]+(b[0]-a[0])*f, a[1]+(b[1]-a[1])*f)); t+=9.0
    carry=L-(t-9.0)
for la,lo in out[:90]: print(lo, la)")
geo() { adb emu geo fix "$1" "$2" 120 >/dev/null 2>&1; }
walk() { echo "$WALK" | sed -n "$1,$2p" | while read -r lo la; do geo "$lo" "$la"; sleep 1.2; done; }
geo $(echo "$WALK" | head -1)
sleep 3
connect
W='const w=ms=>new Promise(r=>setTimeout(r,ms)); const $=id=>document.getElementById(id);'
sleep 8
adb shell screenrecord --time-limit 170 --bit-rate 4000000 /sdcard/fgs.mp4 &
REC=$!
sleep 6
# start recording a hike from the map
js "(async()=>{$W \$('btn-record').click(); await w(2500); return JSON.stringify(window.__tk.state().rec)})()"
walk 1 15
sleep 2
# leave the app: the recording carries on in the background
adb shell input keyevent KEYCODE_HOME; sleep 3
adb shell cmd statusbar expand-notifications; sleep 4
walk 16 52
adb shell dumpsys notification --noredact 2>/dev/null | grep -A3 "pkg=$PKG" | grep -m3 -E "android.title|android.text" | tee -a "$OUT/js.log"
adb shell cmd statusbar collapse; sleep 2
walk 53 72
adb shell cmd statusbar expand-notifications; sleep 5
adb shell cmd statusbar collapse; sleep 2
# back into the app: the track kept growing while it was in the background
adb shell am start -n "$PKG/.MainActivity"; sleep 5
connect
walk 73 82
js "(async()=>{$W return JSON.stringify(window.__tk.state().rec) + ' | ' + document.getElementById('panel-live').innerText.replace(/\n/g,' ').slice(0,160)})()"
sleep 3
js "(async()=>{$W \$('btn-stop').click(); await w(2500); return document.getElementById('sheet').innerText.slice(0,160).replace(/\n/g,' ')})()"
sleep 3
js "(async()=>{$W \$('fin-save').click(); await w(4000); return JSON.stringify(window.__tk.view().routes.map(r=>[r.name, Math.round(r.stats.distance)]))})()"
sleep 6
adb shell pkill -INT screenrecord || true
wait $REC 2>/dev/null || true
sleep 3
adb pull /sdcard/fgs.mp4 "$OUT/fgs-raw.mp4"
if command -v ffmpeg >/dev/null; then
  ffmpeg -v error -y -i "$OUT/fgs-raw.mp4" -vf "scale=540:-2" -c:v libx264 -preset veryfast -crf 28 -pix_fmt yuv420p -movflags +faststart -an "$OUT/fgs.mp4" && rm -f "$OUT/fgs-raw.mp4"
fi
shot 99-end
finish
