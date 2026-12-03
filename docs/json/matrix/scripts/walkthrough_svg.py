import sys
W, H = 920, 948
B = 26          # pixels per byte in the block
X0 = 40
LOOP = 30.0     # seconds per loop of the animated version

CSS = '''
  .bg{fill:#fcfcfb;stroke:#e4e3df}
  .t{fill:#0b0b0b;font:600 18px system-ui,-apple-system,Segoe UI,sans-serif}
  .h{fill:#0b0b0b;font:600 14px system-ui,-apple-system,Segoe UI,sans-serif}
  .s{fill:#52514e;font:13px system-ui,-apple-system,Segoe UI,sans-serif}
  .xs{fill:#6b6a66;font:11px system-ui,-apple-system,Segoe UI,sans-serif}
  .m{fill:#0b0b0b;font:13px ui-monospace,SFMono-Regular,Menlo,monospace}
  .c{fill:#0b0b0b;font:12px ui-monospace,SFMono-Regular,Menlo,monospace}
  .tk{fill:#c2410c}
  .tv{fill:#1c5cab}
  .big{fill:#0b0b0b;font:600 26px system-ui,-apple-system,Segoe UI,sans-serif}
  .val{fill:#cde2fb;stroke:#2a78d6;stroke-width:1}
  .key{fill:#fde3d6;stroke:#eb6834;stroke-width:1}
  .hdr{fill:#e9e8e4;stroke:#8a8984;stroke-width:1}
  .kn{fill:#c2410c;font:600 11px system-ui,-apple-system,Segoe UI,sans-serif}
  .ln{stroke:#8a8984;stroke-width:1.5;fill:none}
  .hop{stroke:#eb6834;stroke-width:2;fill:none}
  .hi{fill:none;stroke:#eb6834;stroke-width:3}
  .badge{fill:#2a78d6}
  .bn{fill:#ffffff;font:600 13px system-ui,-apple-system,Segoe UI,sans-serif}
  .sep{stroke:#e4e3df;stroke-width:1}
  .dim{opacity:.38}
  .reply{fill:#0b0b0b;font:600 13px ui-monospace,SFMono-Regular,Menlo,monospace}
  @media (prefers-color-scheme: dark){
    .bg{fill:#1a1a19;stroke:#383835}
    .t,.h,.m,.c,.big,.reply{fill:#f0efec}
    .s{fill:#c3c2b7}
    .xs{fill:#a3a29b}
    .tk,.kn{fill:#f4a37f}
    .tv{fill:#86b6ef}
    .val{fill:#184f95;stroke:#6da7ec}
    .key{fill:#6b2a12;stroke:#d95926}
    .hdr{fill:#383835;stroke:#8a8984}
    .ln{stroke:#a3a29b}
    .sep{stroke:#383835}
    .badge{fill:#3987e5}
  }
'''

class Doc:
    def __init__(self, animated):
        self.animated, self.o, self.kf = animated, [], {}
    def a(self, s):
        self.o.append(s)
    def at(self, t):
        """Attributes that make an element appear t seconds into the loop."""
        if not self.animated:
            return ''
        p = 100.0 * t / LOOP
        name = 'a%d' % round(t * 10)
        self.kf[name] = '@keyframes %s{0%%,%.2f%%{opacity:0}%.2f%%,97%%{opacity:1}100%%{opacity:0}}' % (name, p, p + 1.6)
        return ' style="animation:%s %gs linear infinite"' % (name, LOOP)
    def out(self):
        css = CSS + ''.join('  %s\n' % v for v in self.kf.values())
        if self.animated:
            css += '  @media (prefers-reduced-motion: reduce){*{animation:none !important}}\n'
        head = ('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 %d %d" width="%d" height="%d" style="max-width:100%%;height:auto" role="img" '
                'aria-label="One JSON document followed through a store, a read and an update">\n<style>%s</style>\n'
                '<defs><marker id="ar" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto">'
                '<path d="M0,0 L10,5 L0,10 z" fill="#8a8984"/></marker>'
                '<marker id="ho" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6" markerHeight="6" orient="auto">'
                '<path d="M0,0 L10,5 L0,10 z" fill="#eb6834"/></marker></defs>\n') % (W, H, W, H, css)
        return head + '\n'.join(self.o) + '\n</svg>\n'

# The packed block: (kind, bytes, label, member name under a key cell)
CELLS = [('hdr', 3, 'object', None), ('key', 1, '', 'name'), ('val', 4, '"Ada"', None), ('key', 1, '', 'age'),
         ('val', 2, '36', None), ('key', 1, '', 'tags'), ('hdr', 3, 'array', None), ('val', 6, '"admin"', None),
         ('val', 4, '"dev"', None)]
assert sum(c[1] for c in CELLS) == 25

def cell_x(i):
    return X0 + B * sum(c[1] for c in CELLS[:i])

def block(d, y, dim=(), relabel=None, sizes=True, h=34):
    relabel = relabel or {}
    for i, (kind, n, label, kname) in enumerate(CELLS):
        x, w = cell_x(i), B * n
        cls = ' class="dim"' if i in dim else ''
        d.a('<g%s><rect class="%s" x="%d" y="%d" width="%d" height="%d" rx="3"/>' % (cls, kind, x, y, w, h))
        if relabel.get(i, label):
            d.a('<text class="c" x="%.1f" y="%d" text-anchor="middle">%s</text>' % (x + w / 2, y + h / 2 + 4, relabel.get(i, label)))
        if kname:
            d.a('<text class="kn" x="%.1f" y="%d" text-anchor="middle">%s</text>' % (x + w / 2, y + h + 14, kname))
        if sizes:
            d.a('<text class="xs" x="%.1f" y="%d" text-anchor="middle">%d B</text>' % (x + w / 2, y - 6, n))
        d.a('</g>')

def step(d, n, y, title, t):
    d.a('<g%s>' % d.at(t))
    d.a('<line class="sep" x1="20" y1="%d" x2="%d" y2="%d"/>' % (y - 22, W - 20, y - 22))
    d.a('<circle class="badge" cx="32" cy="%d" r="12"/><text class="bn" x="32" y="%d" text-anchor="middle">%d</text>' % (y, y + 5, n))
    d.a('<text class="h" x="54" y="%d">%s</text>' % (y + 5, title))

def hop(d, x1, x2, y, t):
    d.a('<path class="hop" marker-end="url(#ho)" d="M%.1f,%d C%.1f,%d %.1f,%d %.1f,%d"%s/>' % (x1, y, x1 + 8, y - 26, x2 - 8, y - 26, x2, y - 2, d.at(t)))

def build(animated):
    d = Doc(animated)
    d.a('<rect class="bg" x=".5" y=".5" width="%d" height="%d" rx="8"/>' % (W - 1, H - 1))
    d.a('<text class="t" x="20" y="34">One document, followed through a store, a read and an update</text>')

    # 1. the document
    y = 80
    step(d, 1, y, 'A client stores a 46-byte document', 0.3)
    d.a('<text class="m" x="54" y="%d">JSON.SET user:1 $ \'{<tspan class="tk">"name"</tspan>:<tspan class="tv">"Ada"</tspan>,'
        '<tspan class="tk">"age"</tspan>:<tspan class="tv">36</tspan>,<tspan class="tk">"tags"</tspan>:'
        '[<tspan class="tv">"admin"</tspan>,<tspan class="tv">"dev"</tspan>]}\'</text>' % (y + 36))
    d.a('</g>')

    # 2. valkey-json: a tree
    y = 166
    step(d, 2, y, 'valkey-json today keeps it as a tree of nodes joined by pointers', 3.0)
    ty = y + 34
    d.a('<rect class="hdr" x="54" y="%d" width="92" height="34" rx="3"/><text class="c" x="100" y="%d" text-anchor="middle">object</text>' % (ty, ty + 21))
    d.a('<text class="xs" x="100" y="%d" text-anchor="middle">24 bytes</text>' % (ty + 50))
    d.a('<path class="ln" marker-end="url(#ar)" d="M146,%d L184,%d"/>' % (ty + 17, ty + 17))
    mx = 186
    for i, (k, v) in enumerate((('name', '"Ada"'), ('age', '36'), ('tags', ''))):
        x = mx + i * 140
        d.a('<rect class="key" x="%d" y="%d" width="52" height="34" rx="3"/><text class="kn" x="%d" y="%d" text-anchor="middle">%s</text>' % (x, ty, x + 26, ty + 21, k))
        d.a('<rect class="val" x="%d" y="%d" width="88" height="34" rx="3"/><text class="c" x="%d" y="%d" text-anchor="middle">%s</text>' % (x + 52, ty, x + 96, ty + 21, v))
    d.a('<text class="xs" x="%d" y="%d" text-anchor="middle">3 fields of 24 bytes each, in an 80-byte allocation</text>' % (mx + 210, ty + 50))
    ax = mx + 420 + 44
    d.a('<circle cx="%d" cy="%d" r="3.5" fill="#8a8984"/>' % (mx + 280 + 96, ty + 17))
    d.a('<path class="ln" marker-end="url(#ar)" d="M%d,%d L%d,%d"/>' % (mx + 280 + 96, ty + 17, ax - 2, ty + 17))
    for i, v in enumerate(('"admin"', '"dev"')):
        x = ax + i * 88
        d.a('<rect class="val" x="%d" y="%d" width="88" height="34" rx="3"/><text class="c" x="%d" y="%d" text-anchor="middle">%s</text>' % (x, ty, x + 44, ty + 21, v))
    d.a('<text class="xs" x="%d" y="%d" text-anchor="middle">2 values of 16 bytes each</text>' % (ax + 88, ty + 50))
    d.a('<text class="big" x="54" y="%d">136 bytes</text><text class="s" x="184" y="%d">in three allocations (24 + 80 + 32). Reading a field means following the pointers between them.</text>' % (ty + 92, ty + 90))
    d.a('</g>')

    # 3. the new engine: one block
    y = 340
    step(d, 3, y, 'Built-in JSON keeps it as one block, with the values side by side', 8.0)
    by = y + 44
    block(d, by)
    lx, ly = 716, by - 8
    for i, (cls, txt) in enumerate((('hdr', 'container: type, size, count'), ('key', 'field name, as a 1-byte ID'), ('val', 'value'))):
        d.a('<rect class="%s" x="%d" y="%d" width="12" height="12" rx="2"/><text class="xs" x="%d" y="%d">%s</text>' % (cls, lx, ly + i * 18, lx + 18, ly + i * 18 + 10, txt))
    d.a('<text class="big" x="54" y="%d">40 bytes</text><text class="s" x="170" y="%d">in one allocation: the 25 bytes shown and a small header, rounded up. '
        'No pointers inside.</text>' % (by + 88, by + 86))
    d.a('<text class="s" x="54" y="%d">Both designs keep field names in a table shared by all keys. Using a name costs 1 byte here and 8 bytes in valkey-json.</text>' % (by + 116))
    d.a('</g>')

    # 4. a read
    y = 548
    step(d, 4, y, 'A read still goes straight to the value', 13.5)
    d.a('<text class="m" x="54" y="%d">JSON.GET user:1 $.tags[1]</text>' % (y + 32))
    by = y + 80
    block(d, by, dim=(2, 4, 7), sizes=False)
    d.a('</g>')
    hop(d, cell_x(1) + B / 2, cell_x(3) + B / 2, by, 15.0)      # over name and "Ada"
    hop(d, cell_x(3) + B / 2, cell_x(5) + B / 2, by, 16.0)      # over age and 36
    hop(d, cell_x(7) + 6, cell_x(8) + 14, by, 17.2)             # over "admin"
    d.a('<g%s><rect class="hi" x="%d" y="%d" width="%d" height="34" rx="3"/>' % (d.at(18.2), cell_x(8), by, 4 * B))
    d.a('<text class="reply" x="%d" y="%d">→  ["dev"]</text></g>' % (cell_x(8) + 4 * B + 14, by + 22))
    d.a('<g%s><text class="s" x="54" y="%d">valkey-json reaches "dev" by following pointers. Here each value records its own length instead,</text>'
        '<text class="s" x="54" y="%d">so the read steps over name and age, enters tags, steps over "admin" and stops at "dev".</text></g>'
        % (d.at(13.5), by + 74, by + 94))

    # 5. an update
    y = 768
    step(d, 5, y, 'An update still changes only the bytes it needs', 21.0)
    d.a('<text class="m" x="54" y="%d">JSON.NUMINCRBY user:1 $.age 1</text>' % (y + 32))
    by = y + 62
    block(d, by, dim=(0, 1, 2, 5, 6, 7, 8), relabel={4: '37'}, sizes=False)
    d.a('</g>')
    d.a('<g%s><rect class="hi" x="%d" y="%d" width="%d" height="34" rx="3"/>' % (d.at(22.5), cell_x(4), by, 2 * B))
    d.a('<text class="reply" x="%d" y="%d">→  [37]</text></g>' % (cell_x(8) + 4 * B + 14, by + 22))
    d.a('<g%s><text class="s" x="54" y="%d">37 fits in the same two bytes as 36, so they are overwritten in place, as valkey-json overwrites its node.</text>'
        '<text class="s" x="54" y="%d">Nothing else moves and nothing is allocated. A value that needs more room shifts the bytes after it.</text></g>'
        % (d.at(21.0), by + 74, by + 94))
    return d.out()

open('walkthrough.svg', 'w').write(build(False))
open('walkthrough-animated.svg', 'w').write(build(True))
