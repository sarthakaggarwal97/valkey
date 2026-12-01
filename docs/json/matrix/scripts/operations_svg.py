# Server time per command in microseconds on Graviton3, median of three rounds.
# Order of values: valkey-json, valkey-json optimised, same layout in Rust, built-in.
SERIES = [("valkey-json today", "b0"), ("valkey-json, optimised", "b1"), ("New layout in Rust", "b2"), ("New layout in C, built in", "b3")]
OPS = [
    ("JSON.SET", "the whole document", [6.09, 5.05, 3.16, 2.35]),
    ("JSON.GET", "the whole document", [2.29, 1.96, 0.95, 0.70]),
    ("JSON.GET", "one field", [1.56, 0.76, 0.42, 0.39]),
    ("JSON.SET", "one field", [2.11, 1.11, 1.05, 0.77]),
    ("JSON.NUMINCRBY", "one field", [1.56, 0.73, 0.77, 0.53]),
]
MEM = [1037, 1037, 506, 506]
W = 920
BH, GAP, GH = 13, 3, 4 * 13 + 3 * 3   # bar height, gap, group height
Y0, GS = 112, 22                       # first group, space between groups
LX, SX, SW, SMAX = 20, 190, 370, 7.0
MX, MW, MMAX = 664, 170, 1200.0
bot = Y0 + len(OPS) * GH + (len(OPS) - 1) * GS
H = bot + 62
o = []
a = o.append
a('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 %d %d" width="%d" height="%d" role="img" aria-label="Five operations on a 596-byte profile document, for each approach">' % (W, H, W, H))
a('''<style>
  .bg{fill:#fcfcfb;stroke:#e4e3df}
  .t{fill:#0b0b0b;font:600 18px system-ui,-apple-system,Segoe UI,sans-serif}
  .h{fill:#0b0b0b;font:600 14px system-ui,-apple-system,Segoe UI,sans-serif}
  .s{fill:#52514e;font:13px system-ui,-apple-system,Segoe UI,sans-serif}
  .c{fill:#0b0b0b;font:600 13px ui-monospace,SFMono-Regular,Menlo,monospace}
  .n{fill:#0b0b0b;font:12px system-ui,-apple-system,Segoe UI,sans-serif;font-variant-numeric:tabular-nums}
  .nb{fill:#0b0b0b;font:600 12px system-ui,-apple-system,Segoe UI,sans-serif;font-variant-numeric:tabular-nums}
  .xs{fill:#6b6a66;font:11px system-ui,-apple-system,Segoe UI,sans-serif}
  .b0{fill:#6b6a66}
  .b1{fill:#b3b1aa}
  .b2{fill:#f0a37c}
  .b3{fill:#2a78d6}
  .grid{stroke:#e4e3df;stroke-width:1}
  .g{transform-box:fill-box;transform-origin:left center;animation:g .9s cubic-bezier(.2,.7,.2,1) both}
  .f{animation:f .5s ease-out .8s both}
  @keyframes g{from{transform:scaleX(0)}}
  @keyframes f{from{opacity:0}}
  @media (prefers-reduced-motion: reduce){.g,.f{animation:none}}
  @media (prefers-color-scheme: dark){
    .bg{fill:#1a1a19;stroke:#383835}
    .t,.h,.c,.n,.nb{fill:#f0efec}
    .s{fill:#c3c2b7}
    .xs{fill:#a3a29b}
    .b0{fill:#a3a29b}
    .b1{fill:#5f5e5a}
    .b2{fill:#c76a3c}
    .b3{fill:#3987e5}
    .grid{stroke:#383835}
  }
</style>''')
a('<rect class="bg" x=".5" y=".5" width="%d" height="%d" rx="8"/>' % (W - 1, H - 1))
a('<text class="t" x="%d" y="32">Five everyday operations on a 596-byte user profile</text>' % LX)
x = LX
for name, cls in SERIES:
    a('<rect class="%s" x="%d" y="50" width="12" height="12" rx="2"/><text class="s" x="%d" y="61">%s</text>' % (cls, x, x + 18, name))
    x += 18 + len(name) * 7.1 + 26
a('<text class="h" x="%d" y="94">Server time per command, microseconds (shorter is better)</text>' % SX)
a('<text class="h" x="%d" y="94">Memory per key, bytes</text>' % MX)
for v in range(0, 8):
    gx = SX + SW * v / SMAX
    a('<line class="grid" x1="%.1f" y1="%d" x2="%.1f" y2="%d"/><text class="xs" x="%.1f" y="%d" text-anchor="middle">%d</text>' % (gx, Y0 - 6, gx, bot + 4, gx, bot + 20, v))
for i, (cmd, what, vals) in enumerate(OPS):
    y = Y0 + i * (GH + GS)
    a('<text class="c" x="%d" y="%d">%s</text><text class="s" x="%d" y="%d">%s</text>' % (LX, y + GH / 2 - 3, cmd, LX, y + GH / 2 + 15, what))
    for j, v in enumerate(vals):
        by = y + j * (BH + GAP)
        w = SW * v / SMAX
        a('<rect class="%s g" style="animation-delay:%.2fs" x="%d" y="%d" width="%.1f" height="%d" rx="2.5"/><text class="%s f" x="%.1f" y="%d">%.2f</text>' % (SERIES[j][1], 0.06 * i, SX, by, w, BH, "nb" if j == 3 else "n", SX + w + 6, by + 11, v))
my = Y0
for v in (0, 500, 1000):
    gx = MX + MW * v / MMAX
    a('<line class="grid" x1="%.1f" y1="%d" x2="%.1f" y2="%d"/><text class="xs" x="%.1f" y="%d" text-anchor="middle">%s</text>' % (gx, my - 6, gx, my + GH + 4, gx, my + GH + 20, "{:,}".format(v)))
for j, v in enumerate(MEM):
    by = my + j * (BH + GAP)
    w = MW * v / MMAX
    a('<rect class="%s g" x="%d" y="%d" width="%.1f" height="%d" rx="2.5"/><text class="%s f" x="%.1f" y="%d">%s</text>' % (SERIES[j][1], MX, by, w, BH, "nb" if j == 3 else "n", MX + w + 6, by + 11, "{:,}".format(v)))
ny = my + GH + 54
for k, line in enumerate(("Optimising valkey-json speeds it up", "but cannot shrink it: the memory is", "in the layout, which stays the same.", "",
                          "The same new layout in Rust gets the", "memory saving and most of the speed.")):
    a('<text class="s" x="%d" y="%d">%s</text>' % (MX, ny + k * 18, line))
a('<text class="xs" x="%d" y="%d">Graviton3 (c7g.16xlarge), server pinned to two cores, median of three rounds. The new engine loaded as a module measures the same as built in.</text>' % (LX, bot + 46))
a('</svg>')
open("operations.svg", "w").write("\n".join(o) + "\n")
