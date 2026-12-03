#!/usr/bin/env python3
# Optimized valkey-json (option 1) against Built-in JSON on the 596-byte user profile: one bar per side and
# one line on why. Figures are the issue's: server time per command, median of three runs on Graviton3.
# Run from docs/json: python3 matrix/scripts/compare_svg.py
ROWS = [
    ("Memory per key", "", "bytes", 1037, 506,
     "A tree: 16-byte nodes, an allocation per object and array",
     "One block: values side by side, 1-byte field IDs"),
    ("JSON.GET key $.address.city", "one field", "µs", 0.76, 0.39,
     "Reads the path text again, compares names as strings",
     "Path parsed once and cached, compares field IDs"),
    ("JSON.SET key $ <document>", "the whole document", "µs", 5.05, 2.35,
     "Allocates each object and array, 30% in the name table",
     "Writes one block, with a shortcut for repeated field names"),
    ("JSON.GET key", "the whole document", "µs", 1.96, 0.70,
     "Follows pointers between allocations, waits on memory",
     "Reads one block in order"),
]
SIDES = [("valkey-json, optimized (option 1)", "b1"), ("Built-in JSON", "b3")]
W = 920
LX, BX, BW, TX = 20, 250, 170, 530   # label column, bar start, longest bar, reason text
Y0, RH = 96, 86                     # first row, row height
H = Y0 + len(ROWS) * RH + 8
o = []
a = o.append
a('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 %d %d" width="%d" height="%d" style="max-width:100%%;height:auto" role="img" '
  'aria-label="Optimized valkey-json against Built-in JSON on a 596-byte profile: memory and three commands, with the reason for each">' % (W, H, W, H))
a('''<style>
  .bg{fill:#fcfcfb;stroke:#e4e3df}
  .t{fill:#0b0b0b;font:600 18px system-ui,-apple-system,Segoe UI,sans-serif}
  .c{fill:#0b0b0b;font:600 13px ui-monospace,SFMono-Regular,Menlo,monospace}
  .h{fill:#0b0b0b;font:600 13px system-ui,-apple-system,Segoe UI,sans-serif}
  .s{fill:#52514e;font:13px system-ui,-apple-system,Segoe UI,sans-serif}
  .n{fill:#0b0b0b;font:12px system-ui,-apple-system,Segoe UI,sans-serif;font-variant-numeric:tabular-nums}
  .nb{fill:#0b0b0b;font:600 12px system-ui,-apple-system,Segoe UI,sans-serif;font-variant-numeric:tabular-nums}
  .xs{fill:#6b6a66;font:11px system-ui,-apple-system,Segoe UI,sans-serif}
  .b1{fill:#b3b1aa}
  .b3{fill:#2a78d6}
  .sep{stroke:#e4e3df;stroke-width:1}
  @media (prefers-color-scheme: dark){
    .bg{fill:#1a1a19;stroke:#383835}
    .t,.c,.h,.n,.nb{fill:#f0efec}
    .s{fill:#c3c2b7}
    .xs{fill:#a3a29b}
    .b1{fill:#5f5e5a}
    .b3{fill:#3987e5}
    .sep{stroke:#383835}
  }
</style>''')
a('<rect class="bg" x=".5" y=".5" width="%d" height="%d" rx="8"/>' % (W - 1, H - 1))
a('<text class="t" x="%d" y="32">Optimized valkey-json against Built-in JSON, on the 596-byte user profile</text>' % LX)
x = LX
for name, cls in SIDES:
    a('<rect class="%s" x="%d" y="50" width="12" height="12" rx="2"/><text class="s" x="%d" y="61">%s</text>' % (cls, x, x + 18, name))
    x += 18 + len(name) * 7.1 + 26
for i, (label, sub, unit, v1, v2, why1, why2) in enumerate(ROWS):
    y = Y0 + i * RH
    a('<line class="sep" x1="%d" y1="%d" x2="%d" y2="%d"/>' % (LX, y - 14, W - 20, y - 14))
    cls = "h" if not label.startswith("JSON") else "c"
    a('<text class="%s" x="%d" y="%d">%s</text>' % (cls, LX, y + 16, label.replace("<", "&lt;").replace(">", "&gt;")))
    if sub:
        a('<text class="s" x="%d" y="%d">%s</text>' % (LX, y + 36, sub))
    for j, (v, why, (side, bc)) in enumerate(((v1, why1, SIDES[0]), (v2, why2, SIDES[1]))):
        by = y + 4 + j * 30
        w = BW * v / v1
        val = "{:,}".format(v) if unit == "bytes" else "%.2f" % v
        a('<rect class="%s" x="%d" y="%d" width="%.1f" height="16" rx="2.5"/>' % (bc, BX, by, w))
        a('<text class="%s" x="%.1f" y="%d">%s %s</text>' % ("nb" if j == 1 else "n", BX + w + 6, by + 12, val, unit))
        a('<text class="s" x="%d" y="%d">%s</text>' % (TX, by + 13, why))
a('<text class="xs" x="%d" y="%d">Memory per key and server time per command on AWS Graviton3, median of three runs, as in the chart above.</text>' % (LX, H - 14))
a('</svg>')
open("compare.svg", "w").write("\n".join(o) + "\n")
