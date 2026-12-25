# Trailkeeper's icon: a mountain with a dashed orange trail zigzagging to a flag, on forest green.
import cairosvg

BG = "#1f5a3d"

def art(scale=1.0, mono=False):
    s = scale
    X = lambda v: 512 + (v - 512) * s
    W = lambda v: v * s
    white = "#ffffff"
    orange = "#ffffff" if mono else "#ff7a45"
    p = []
    # mountain
    p.append(f'<path d="M{X(170)} {X(760)} L{X(450)} {X(300)} L{X(560)} {X(470)} L{X(640)} {X(380)} L{X(860)} {X(760)} Z" fill="{white}" opacity="{0.0 if mono else 1}"/>')
    if mono:
        p.append(f'<path d="M{X(170)} {X(760)} L{X(450)} {X(300)} L{X(560)} {X(470)} L{X(640)} {X(380)} L{X(860)} {X(760)} Z" fill="none" stroke="{white}" stroke-width="{W(44)}" stroke-linejoin="round"/>')
    # snow cap shadow
    if not mono:
        p.append(f'<path d="M{X(450)} {X(300)} L{X(540)} {X(447)} L{X(500)} {X(420)} L{X(460)} {X(460)} L{X(420)} {X(410)} L{X(390)} {X(398)} Z" fill="#cfe3d6"/>')
    # dashed trail zigzag up to the summit
    trail = f"M{X(300)} {X(760)} L{X(520)} {X(650)} L{X(380)} {X(560)} L{X(500)} {X(470)} L{X(450)} {X(350)}"
    p.append(f'<path d="{trail}" fill="none" stroke="{"#1f5a3d" if not mono else "#000000"}" stroke-width="{W(30)}" stroke-linecap="round" stroke-linejoin="round" stroke-dasharray="{W(46)} {W(30)}" opacity="{0 if mono else 1}"/>')
    p.append(f'<path d="{trail}" fill="none" stroke="{orange if not mono else white}" stroke-width="{W(22)}" stroke-linecap="round" stroke-linejoin="round" stroke-dasharray="{W(46)} {W(30)}" opacity="{0 if mono else 1}"/>')
    # flag on top
    p.append(f'<path d="M{X(450)} {X(300)} V{X(180)}" stroke="{white}" stroke-width="{W(18)}" stroke-linecap="round"/>')
    p.append(f'<path d="M{X(459)} {X(184)} L{X(560)} {X(212)} L{X(459)} {X(244)} Z" fill="{orange}"/>')
    return "".join(p)

def svg(body, bg=None):
    b = f'<rect width="1024" height="1024" fill="{bg}"/>' if bg else ""
    return f'<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">{b}{body}</svg>'

files = {
    "icon.svg": svg(art(1.0), BG),
    "icon-fg.svg": svg(art(0.8)),
    "icon-bg.svg": svg("", BG),
    "icon-mono.svg": svg(art(0.8, mono=True)),
}
for name, content in files.items():
    open(name, "w").write(content)
    cairosvg.svg2png(bytestring=content.encode(), write_to=name.replace(".svg", ".png"), output_width=1024, output_height=1024)
cairosvg.svg2png(bytestring=files["icon.svg"].encode(), write_to="play-icon-512.png", output_width=512, output_height=512)
print("ok")
