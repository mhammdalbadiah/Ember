#!/usr/bin/env python3
"""Builds the Ember 6-screen design sheet.

Writes:
  index.html          standalone page (open in a browser; add #shot for the PNG layout)
  <out>/fragment.html optional page body without <html>/<head>, for publishing

Usage: python3 build.py [fragment_out_path]
"""
import base64
import pathlib
import random
import sys

HERE = pathlib.Path(__file__).resolve().parent
LOGO = HERE.parent.parent / "assets" / "logo-teal" / "png"


def b64(name):
    return base64.b64encode((LOGO / name).read_bytes()).decode()


LOGO_SM = "data:image/png;base64," + b64("coal-32.png")
LOGO_LG = "data:image/png;base64," + b64("coal-64.png")

# ---------------------------------------------------------------- icons
P = {
    "search": '<circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/>',
    "theme": '<path d="M12 3a9 9 0 1 0 0 18c1.1 0 1.7-.9 1.4-1.8-.4-1 .3-2.2 1.4-2.2H17a4 4 0 0 0 4-4c0-5.5-4-10-9-10Z"/><circle cx="7.5" cy="11" r="1"/><circle cx="10.5" cy="7" r="1"/><circle cx="15.5" cy="8" r="1"/>',
    "settings": '<circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1Z"/>',
    "shuffle": '<path d="M16 3h5v5"/><path d="M4 20 21 3"/><path d="M21 16v5h-5"/><path d="m15 15 6 6"/><path d="M4 4l5 5"/>',
    "prev": '<path d="M19 20 9 12l10-8v16Z" fill="currentColor"/><path d="M5 19V5"/>',
    "next": '<path d="m5 4 10 8-10 8V4Z" fill="currentColor"/><path d="M19 5v14"/>',
    "repeat": '<path d="m17 2 4 4-4 4"/><path d="M3 11v-1a4 4 0 0 1 4-4h14"/><path d="m7 22-4-4 4-4"/><path d="M21 13v1a4 4 0 0 1-4 4H3"/>',
    "volume": '<path d="M11 5 6 9H2v6h4l5 4V5Z"/><path d="M15.5 8.5a5 5 0 0 1 0 7"/><path d="M19 5a10 10 0 0 1 0 14"/>',
    "heart": '<path d="M19 14c1.5-1.5 3-3.2 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.8 0-3 .5-4.5 2-1.5-1.5-2.7-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4 3 5.5l7 7Z"/>',
    "playlist": '<path d="M3 6h12"/><path d="M3 12h12"/><path d="M3 18h8"/><circle cx="18" cy="17" r="2.5"/><path d="M20.5 17V7l-3 1"/>',
    "vinyl": '<circle cx="12" cy="12" r="9"/><circle cx="12" cy="12" r="2.5"/><path d="M12 6.5a5.5 5.5 0 0 1 5.5 5.5"/>',
    "note": '<path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/>',
    "plus": '<path d="M12 5v14"/><path d="M5 12h14"/>',
    "sliders": '<path d="M4 21v-7"/><path d="M4 10V3"/><path d="M12 21v-9"/><path d="M12 8V3"/><path d="M20 21v-5"/><path d="M20 12V3"/><path d="M1 14h6"/><path d="M9 8h6"/><path d="M17 16h6"/>',
    "brush": '<path d="m9.06 11.9 8.07-8.06a2.85 2.85 0 1 1 4.03 4.03l-8.06 8.08"/><path d="M7.07 14.94c-1.66 0-3 1.35-3 3.02 0 1.33-2.5 1.52-2 2.02 1.08 1.1 2.49 2.02 4 2.02 2.2 0 4-1.8 4-4.04a3.01 3.01 0 0 0-3-3.02Z"/>',
    "quote": '<path d="M4 6h16"/><path d="M4 12h10"/><path d="M4 18h13"/>',
    "wave": '<path d="M2 12h2"/><path d="M6 8v8"/><path d="M10 4v16"/><path d="M14 7v10"/><path d="M18 10v4"/><path d="M22 12h0"/>',
    "info": '<circle cx="12" cy="12" r="9"/><path d="M12 16v-4"/><path d="M12 8h.01"/>',
    "back": '<path d="m15 18-6-6 6-6"/>',
}


def ic(name, cls="icon"):
    return f'<svg class="{cls}" viewBox="0 0 24 24" aria-hidden="true">{P[name]}</svg>'


def btn(name, label, extra=""):
    return f'<button class="btn {extra}" aria-label="{label}">{ic(name)}</button>'


PAUSE = '<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="6" y="4.5" width="4" height="15" rx="1.2"/><rect x="14" y="4.5" width="4" height="15" rx="1.2"/></svg>'

# ---------------------------------------------------------------- shared blocks


def topbar(extra_cls=""):
    return f"""
  <header class="topbar {extra_cls}">
    <div class="brand"><img src="{LOGO_SM}" alt="Ember logo"><span>Ember</span></div>
    <div class="top-actions">{btn('search','Search')}{btn('theme','Theme')}{btn('settings','Settings')}
      <div class="profile" aria-label="Signed in as Sam Carter"><div class="avatar" role="img" aria-label="Profile picture"></div><span>Sam Carter</span></div>
    </div>
  </header>"""


def progress(pct=41, cur="1:34", total="3:47", width=520):
    return f"""
      <div class="progress" style="width:{width}px">
        <div class="track" role="slider" aria-label="Seek" aria-valuetext="{cur} of {total}">
          <div class="fill" style="width:{pct}%"></div><div class="knob" style="left:{pct}%"></div>
        </div>
        <div class="times"><span>{cur}</span><span>{total}</span></div>
      </div>"""


def transport():
    return f"""
      <div class="transport">
        <button class="btn on" aria-label="Shuffle on">{ic('shuffle')}<span class="dot"></span></button>
        <button class="btn skip" aria-label="Previous track">{ic('prev')}</button>
        <button class="play" aria-label="Pause">{PAUSE}</button>
        <button class="btn skip" aria-label="Next track">{ic('next')}</button>
        <button class="btn" aria-label="Repeat off">{ic('repeat')}</button>
      </div>"""


LYRICS = [
    ("past old", "Salt on the window, the ferry's asleep"),
    ("past old", "You counted the lanterns we promised to keep"),
    ("past", "I left the porch light on, a small teal flame"),
    ("past", "So the dark would remember your name"),
    ("now", "And the harbor glass holds every light we made"),
    ("soon", "Turning slow like embers in the shade"),
    ("soon", "If the tide comes in and pulls the night away"),
    ("soon", "I'll still be here when the water turns to grey"),
    ("soon", "Hum it low, hum it low"),
]


def lyrics(cls="", lines=LYRICS):
    items = "".join(f'<li class="{c}">{t}</li>' for c, t in lines)
    return f"""
    <aside class="lyrics {cls}" aria-label="Synced lyrics">
      <div class="lyrics-head"><i></i>Lyrics</div>
      <ol class="lines">{items}</ol>
    </aside>"""


def volume(pct=68):
    return f"""
    <div class="volume">{ic('volume')}
      <div class="vol-track" role="slider" aria-label="Volume" aria-valuenow="{pct}">
        <div class="fill" style="width:{pct}%"></div><div class="knob" style="left:{pct}%"></div>
      </div>
    </div>"""


def right_actions():
    return f"""<div class="bottom-actions">{btn('heart','Liked','heart')}{btn('playlist','Playlist')}{btn('vinyl','Vinyl mode')}</div>"""


def bottombar(extra_cls=""):
    return f"""
  <footer class="bottombar {extra_cls}">{volume()}{right_actions()}</footer>"""


def meta(title="Harbor Glass", artist="Mira Solen · Low Tide Lights"):
    return f"""
      <div class="meta"><h2 class="title">{title}</h2><p class="artist">{artist}</p></div>"""


# ---------------------------------------------------------------- screens

def screen_login():
    rnd = random.Random(7)
    dots = []
    for _ in range(46):
        x, y = rnd.uniform(2, 98), rnd.uniform(4, 96)
        s = rnd.choice([2, 2, 3, 3, 4, 5])
        o = rnd.uniform(.15, .7)
        dots.append(f'<i style="left:{x:.1f}%;top:{y:.1f}%;width:{s}px;height:{s}px;opacity:{o:.2f}"></i>')
    return f"""
<div class="window s-login pal-teal">
  <div class="particles" aria-hidden="true">{''.join(dots)}</div>
  <div class="login">
    <div class="login-logo"><img src="{LOGO_LG}" alt="Ember glowing coal logo"></div>
    <h2 class="login-name">Ember</h2>
    <button class="connect">{ic('note')}<span>Connect with Spotify</span></button>
    <p class="login-note">Requires Spotify Premium</p>
  </div>
  <p class="login-foot">v0.1.0 · built in Rust</p>
</div>"""


def screen_flow():
    return f"""
<div class="window s-flow pal-purple">{topbar()}
  <main class="stage">
    <section class="player">
      <div class="carousel">
        <div class="album side prev art-c" role="img" aria-label="Previous album"></div>
        <div class="album current art-a" role="img" aria-label="Current album: Low Tide Lights"></div>
        <div class="album side next art-b" role="img" aria-label="Next album"></div>
      </div>{meta()}{progress()}{transport()}
    </section>{lyrics()}
  </main>{bottombar()}
</div>"""


def screen_wave():
    rnd = random.Random(3)
    bars = []
    for i in range(50):
        # a bass-heavy envelope with some jitter so it reads as live audio
        env = 0.95 - 0.55 * (i / 49) + 0.25 * abs(((i * 37) % 11) / 11 - 0.5)
        h = max(0.08, min(1.0, env * rnd.uniform(0.45, 1.05)))
        bars.append(f'<i style="height:{h*100:.0f}%"></i>')
    return f"""
<div class="window s-wave pal-orange">
  <div class="canvas-bg" aria-hidden="true"><div class="canvas-frame"></div></div>{topbar()}
  <main class="stage">
    <section class="player">
      <div class="album single art-a" role="img" aria-label="Current album: Low Tide Lights"></div>{meta()}{progress(pct=58, cur="2:12", width=480)}{transport()}
    </section>{lyrics('on-dark', lines=[
        ("past old", "I left the porch light on, a small teal flame"),
        ("past", "So the dark would remember your name"),
        ("past", "And the harbor glass holds every light we made"),
        ("now", "Turning slow like embers in the shade"),
        ("soon", "If the tide comes in and pulls the night away"),
        ("soon", "Hum it low, hum it low"),
    ])}
  </main>
  <div class="viz" aria-label="Audio visualizer">{''.join(bars)}</div>{bottombar('clear')}
</div>"""


def screen_glass():
    return f"""
<div class="window s-glass pal-blue">
  <div class="glass-bg" aria-hidden="true"><div class="bg-art art-a"></div><div class="bg-art two art-b"></div></div>{topbar('glass-bar')}
  <main class="stage">
    <section class="player">
      <div class="glass card-frame">
        <div class="album framed art-a" role="img" aria-label="Current album: Low Tide Lights"></div>{meta()}
      </div>
    </section>{lyrics('glass')}
  </main>
  <div class="dock glass">
    {volume(60)}
    <div class="dock-center">{transport()}{progress(pct=41, width=440)}</div>
    {right_actions()}
  </div>
</div>"""


def screen_vinyl():
    return f"""
<div class="window s-vinyl pal-pink">{topbar()}
  <main class="stage">
    <section class="player">
      <div class="deck">
        <div class="record" role="img" aria-label="Album art on a spinning vinyl record">
          <div class="grooves"></div>
          <div class="label art-a"></div>
          <div class="spindle"></div>
        </div>
        <svg class="tonearm" viewBox="0 0 160 260" aria-hidden="true">
          <circle cx="120" cy="34" r="26" fill="#1b2224" stroke="#2c3638" stroke-width="2"/>
          <circle cx="120" cy="34" r="9" style="fill: var(--accent)"/>
          <path d="M120 34 L132 150 L78 226" fill="none" stroke="#9aa6a8" stroke-width="6" stroke-linecap="round" stroke-linejoin="round"/>
          <rect x="58" y="214" width="34" height="20" rx="4" transform="rotate(-36 75 224)" fill="#c9d3d4"/>
          <rect x="102" y="2" width="36" height="14" rx="4" fill="#2c3638"/>
        </svg>
        <span class="rpm">33⅓ RPM</span>
      </div>{meta()}{progress(pct=41, width=460)}{transport()}
    </section>{lyrics('soft')}
  </main>
</div>"""


def theme_card(name, desc, kind, active=False):
    return f"""
        <div class="theme-card {'active' if active else ''}">
          <div class="preview pv-{kind}" aria-hidden="true">
            <div class="pv-art"></div><div class="pv-line w60"></div><div class="pv-line w40"></div>
            <div class="pv-lyr"><b></b><b></b><b class="hi"></b><b></b></div>
            {'<div class="pv-bars">' + ''.join('<i style="height:%d%%"></i>' % h for h in [70,90,55,80,40,65,30,50,25,35,20,28,15,22]) + '</div>' if kind=='wave' else ''}
            {'<div class="pv-dock"></div>' if kind=='glass' else ''}
          </div>
          <div class="theme-meta"><div><h4>{name}</h4><p>{desc}</p></div>{'<span class="badge">Active</span>' if active else '<span class="radio"></span>'}</div>
        </div>"""


def toggle(label, hint, on, tid):
    return f"""
        <div class="row">
          <div><label for="{tid}">{label}</label><p>{hint}</p></div>
          <button class="switch {'on' if on else ''}" id="{tid}" role="switch" aria-checked="{'true' if on else 'false'}"><i></i></button>
        </div>"""


def screen_settings():
    nav = [("sliders", "General"), ("brush", "Themes"), ("quote", "Lyrics"), ("wave", "Audio"), ("info", "About")]
    navh = "".join(
        f'<a class="nav-item {"active" if n=="Themes" else ""}">{ic(i)}<span>{n}</span></a>' for i, n in nav)
    return f"""
<div class="window s-settings pal-teal">
  <aside class="side-nav">
    <div class="side-head">{btn('back','Back to player')}<span>Settings</span></div>
    <nav>{navh}</nav>
    <div class="side-foot"><img src="{LOGO_SM}" alt=""><div><b>Ember 0.1.0</b><span>Signed in as listener</span></div></div>
  </aside>
  <section class="settings">
    <h2>Themes</h2>
    <p class="sub">Pick how the player looks. Changes apply right away.</p>
    <div class="theme-row">{theme_card('Flow','Album carousel with a soft color wash','flow',True)}{theme_card('Wave','Blurred Canvas video and a live visualizer','wave')}{theme_card('Glass','Frosted panels over the album colors','glass')}</div>
    <div class="custom">
      <div><h3>Custom themes</h3><p>Build your own from colors, blur and layout.</p></div>
      <button class="ghost">{ic('plus')}<span>Create theme</span></button>
    </div>
    <div class="group">{toggle('Vinyl spin mode','Show the album as a spinning record','on' == 'on','t-vinyl')}{toggle('Auto-hide controls','Hide controls after 3 seconds without movement',False,'t-hide')}
        <div class="row">
          <div><span class="lbl">Lyrics panel position</span><p>Where synced lyrics appear</p></div>
          <div class="seg" role="radiogroup" aria-label="Lyrics panel position"><button class="on" role="radio" aria-checked="true">Right</button><button role="radio" aria-checked="false">Left</button><button role="radio" aria-checked="false">Hidden</button></div>
        </div>
    </div>
  </section>
</div>"""


SCREENS = [
    ("01", "Login", "First launch, Spotify sign-in", screen_login, "teal", "Default", "#00CED1"),
    ("02", "Flow theme", "Main player with album carousel", screen_flow, "purple", "From album art", "#A970FF"),
    ("03", "Wave theme", "Blurred Canvas video and visualizer", screen_wave, "orange", "From album art", "#FF8A3D"),
    ("04", "Glass theme", "Frosted glass panels", screen_glass, "blue", "From album art", "#3B9CFF"),
    ("05", "Vinyl spin mode", "33⅓ RPM turntable view", screen_vinyl, "pink", "From album art", "#FF4FB0"),
    ("06", "Settings", "Themes tab and theme picker", screen_settings, "teal", "Default", "#00CED1"),
]

# ---------------------------------------------------------------- page

CSS = (HERE / "sheet.css").read_text()


def page_body():
    cells = "".join(
        f"""
    <figure class="cell pal-{pal}">
      <figcaption><span class="num">{n}</span><span class="name">{t}</span><span class="desc">{d}</span>
        <span class="swatch"><i></i>{src} accent <b>{hx}</b></span></figcaption>
      {fn()}
    </figure>""" for n, t, d, fn, pal, src, hx in SCREENS)
    return f"""<title>Ember Design Sheet</title>
<meta name="claude:viewport-fit-sides" content="cover">
<link rel="preconnect" href="https://fonts.googleapis.com">
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Inter:wght@400;500;600;700&display=swap">
<style>
{CSS}
</style>
<div class="fit"><div class="fit-inner" id="fit-inner">
  <div class="sheet">
    <header class="sheet-head">
      <img src="{LOGO_SM}" alt="">
      <div>
        <h1>Ember</h1>
        <p>Desktop Spotify client · 1280×800 · #0a0a0a background · Inter · default accent #00CED1</p>
      </div>
      <div class="how">The accent follows the album art: 4 dominant colors by k-means, most vibrant wins
        <span><i style="background:#00CED1"></i><i style="background:#A970FF"></i><i style="background:#FF8A3D"></i><i style="background:#3B9CFF"></i><i style="background:#FF4FB0"></i></span></div>
    </header>
    <div class="grid">{cells}
    </div>
  </div>
</div></div>
<script>
  (function () {{
    var outer = document.querySelector('.fit');
    var inner = document.getElementById('fit-inner');
    var W = inner.offsetWidth, H = inner.offsetHeight;
    function fit() {{
      var s = Math.min(1, outer.clientWidth / W);
      inner.style.transform = s < 1 ? 'scale(' + s + ')' : '';
      outer.style.height = (H * s) + 'px';
    }}
    if (location.hash === '#shot') document.body.classList.add('shot');
    fit();
    window.addEventListener('resize', fit);
  }})();
</script>
"""


def main():
    body = page_body()
    head, rest = body.split("</style>", 1)
    doc = ('<!doctype html>\n<html lang="en">\n<head>\n<meta charset="utf-8">\n'
           '<meta name="viewport" content="width=device-width, initial-scale=1">\n'
           + head + "</style>\n</head>\n<body>\n" + rest + "</body>\n</html>\n")
    (HERE / "index.html").write_text(doc)
    if len(sys.argv) > 1:
        pathlib.Path(sys.argv[1]).write_text(body)


if __name__ == "__main__":
    main()
