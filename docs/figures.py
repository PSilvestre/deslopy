"""Draws the README's figures: for each lint, the code of the demo project (docs/demo/project)
that deslopy reports, and one way to fix it. Run from this directory: python3 figures.py

A line that starts with `!` is what the report is about; with `+`, the fix. An arrow goes from a
line that uses something to the line that defines it."""

from html import escape

CHAR, LINE, PAD, HEAD, GAP = 7.22, 19, 12, 26, 64

STYLE = '''  <style>
    text { font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, "DejaVu Sans Mono", monospace; font-size: 12px; fill: #24292f; }
    .title { font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Helvetica, Arial, sans-serif; font-size: 15px; font-weight: 600; }
    .label { font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Helvetica, Arial, sans-serif; font-size: 13px; }
    .file { fill: #57606a; }
    .card { fill: #ffffff; stroke: #d0d7de; }
    .head { fill: #f6f8fa; }
    .bad { fill: #ffebe9; } .badbar { fill: #cf222e; } .badtext { fill: #cf222e; }
    .good { fill: #dafbe1; } .goodbar { fill: #1a7f37; } .goodtext { fill: #1a7f37; }
    .arrow-bad { stroke: #cf222e; stroke-width: 1.6; fill: none; }
    .arrow-good { stroke: #1a7f37; stroke-width: 1.6; fill: none; }
    .tip-bad { fill: #cf222e; } .tip-good { fill: #1a7f37; }
    @media (prefers-color-scheme: dark) {
      text { fill: #e6edf3; }
      .file { fill: #8d96a0; }
      .card { fill: #0d1117; stroke: #30363d; }
      .head { fill: #161b22; }
      .bad { fill: #3c1618; } .badbar, .tip-bad { fill: #f85149; } .badtext { fill: #ff7b72; }
      .good { fill: #12261e; } .goodbar, .tip-good { fill: #3fb950; } .goodtext { fill: #56d364; }
      .arrow-bad { stroke: #f85149; } .arrow-good { stroke: #3fb950; }
    }
  </style>
  <defs>
''' + ''.join(
    f'    <marker id="{k}" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6" markerHeight="6" orient="auto">'
    f'<path d="M0,0 L10,5 L0,10 z" class="tip-{k}"/></marker>\n' for k in ('bad', 'good')) + '  </defs>\n'


def card(out, x, y, width, name, lines):
    """A file: its name over its lines. Returns the middle of each line, for the arrows."""
    height = HEAD + LINE * len(lines) + PAD
    out.append(f'  <rect class="card" x="{x}" y="{y}" width="{width}" height="{height}" rx="6"/>\n')
    out.append(f'  <path class="head" d="M{x+0.5},{y+HEAD} V{y+6} q0,-5.5 5.5,-5.5 H{x+width-6} q5.5,0 5.5,5.5 V{y+HEAD} z"/>\n')
    out.append(f'  <text class="file" x="{x+PAD}" y="{y+17}">{escape(name)}</text>\n')
    middles = []
    for i, line in enumerate(lines):
        top = y + HEAD + PAD / 2 + LINE * i
        mark, code = line[:1], line[2:]
        if mark in '!+':
            kind = 'bad' if mark == '!' else 'good'
            out.append(f'  <rect class="{kind}" x="{x+1}" y="{top}" width="{width-2}" height="{LINE}"/>\n')
            out.append(f'  <rect class="{kind}bar" x="{x+1}" y="{top}" width="3" height="{LINE}"/>\n')
        out.append(f'  <text x="{x+PAD}" y="{top+13.5}" xml:space="preserve">{escape(code)}</text>\n')
        middles.append(top + LINE / 2)
    return height, middles


def arrow(out, kind, start, end):
    """A curve from `start` to `end`, each a point on the edge of a card."""
    (x0, y0), (x1, y1) = start, end
    bend = (x1 - x0) / 2
    out.append(f'  <path class="arrow-{kind}" d="M{x0},{y0} C{x0+bend},{y0} {x1-bend},{y1} {x1},{y1}" marker-end="url(#{kind})"/>\n')


def row(out, y, width, kind, label, left, right, arrows):
    """One half of a figure: a label over two files. Each arrow is (from, to): ('L', 3) is line 3
    of the left file."""
    tag = 'Before' if kind == 'bad' else 'After'
    out.append(f'  <text class="label" x="16" y="{y+14}"><tspan class="{kind}text" font-weight="600">{tag}</tspan>  {escape(label)}</text>\n')
    y += 26
    cw = (width - 32 - GAP) / 2
    xs = {'L': 16, 'R': 16 + cw + GAP}
    lh, lm = card(out, xs['L'], y, cw, *left)
    rh, rm = card(out, xs['R'], y, cw, *right)
    middles = {'L': lm, 'R': rm}
    for (fs, fi), (ts, ti) in arrows:
        edge = {('L', 'R'): (xs['L'] + cw, xs['R']), ('R', 'L'): (xs['R'], xs['L'] + cw)}[fs, ts]
        arrow(out, kind, (edge[0], middles[fs][fi]), (edge[1] + (-3 if fs == 'L' else 3), middles[ts][ti]))
    return y + max(lh, rh) + 22


def figure(name, title, alt, before, after):
    longest = max(len(line) - 2 for half in (before, after) for _, lines in half[1:3] for line in lines)
    width = round(2 * (longest * CHAR + 2 * PAD) + 32 + GAP)
    out = [f'  <text class="title" x="16" y="28">{escape(title)}</text>\n']
    y = row(out, 46, width, 'bad', *before)
    y = row(out, y, width, 'good', *after)
    open(name + '.svg', 'w').write(
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {y}" width="{width}" height="{y}" role="img" aria-label="{escape(alt)}">\n'
        + STYLE + ''.join(out) + '</svg>\n')


figure(
    'module-cycle', 'module-cycle: pricing and discounts use each other',
    'module-cycle: pricing.total asks discounts.value for the coupon, and discounts imports pricing back '
    'for gross; after, pricing hands discounts the gross amount, and discounts imports nothing',
    ('pricing asks discounts for the coupon; discounts asks pricing for the gross price',
     ('pricing.py', ['  from orders import discounts', '  ', '  def gross(net: int) -> int:',
                     '      return net + net * VAT // 100', '  ', '  def total(cart: Cart, coupon: str) -> int:',
                     '!     off = discounts.value(coupon, cart)', '      return gross(cart.total()) - off']),
     ('discounts.py', ['! from orders import pricing', '  ', '  def value(coupon: str, cart: Cart) -> int:',
                       '      percent = COUPONS.get(coupon, 0)',
                       '!     return pricing.gross(cart.total()) * percent // 100']),
     [(('L', 6), ('R', 2)), (('R', 4), ('L', 2))]),
    ('pricing hands discounts the gross amount; discounts imports nothing',
     ('pricing.py', ['  from orders import discounts', '  ', '  def gross(net: int) -> int:',
                     '      return net + net * VAT // 100', '  ', '  def total(cart: Cart, coupon: str) -> int:',
                     '+     amount = gross(cart.total())', '+     return amount - discounts.value(coupon, amount)']),
     ('discounts.py', ['+ def value(coupon: str, gross: int) -> int:',
                       '+     return gross * COUPONS.get(coupon, 0) // 100']),
     [(('L', 7), ('R', 0))]))

figure(
    'tangle', 'tangle: Warehouse and Courier know each other',
    'tangle: Warehouse.dispatch makes a Courier with itself, and the Courier reads the warehouse address back; '
    'after, the Warehouse gives the Courier its address, and the Courier no longer knows the Warehouse',
    ('the warehouse hands itself to the courier, which reads its address back',
     ('shipping/__init__.py', ['  class Warehouse:', '      def __init__(self, address: str) -> None:',
                               '          self.address = address', '  ', '      def dispatch(self, parcel: str) -> str:',
                               '!         return Courier(self).pick_up(parcel)']),
     ('shipping/courier.py', ['  class Courier:', '!     def __init__(self, warehouse: Warehouse) -> None:',
                              '          self.warehouse = warehouse', '  ', '      def pick_up(self, parcel: str) -> str:',
                              '!         return f"{parcel} from {self.warehouse.address}"']),
     [(('L', 5), ('R', 0)), (('R', 5), ('L', 2))]),
    ('the warehouse gives the courier what it needs: the address',
     ('shipping/__init__.py', ['  class Warehouse:', '      def __init__(self, address: str) -> None:',
                               '          self.address = address', '  ', '      def dispatch(self, parcel: str) -> str:',
                               '+         return Courier(self.address).pick_up(parcel)']),
     ('shipping/courier.py', ['  class Courier:', '+     def __init__(self, address: str) -> None:',
                              '+         self.address = address', '  ', '      def pick_up(self, parcel: str) -> str:',
                              '+         return f"{parcel} from {self.address}"']),
     [(('L', 5), ('R', 0))]))

figure(
    'field-leak', 'field-leak: checkout works on the list inside Cart',
    'field-leak: pay checks and clears cart.items itself; after, it asks the cart whether it is empty, '
    'and tells it to clear, and only Cart works on its list',
    ('pay reads and clears the list that Cart\'s own methods rely on',
     ('checkout.py', ['  def pay(cart: Cart, gateway: Gateway, ...) -> int:', '!     if not cart.items:',
                      '          return 0', '      amount = ...', '      if not dry_run:',
                      '          gateway.charge(amount)', '!         cart.items.clear()', '      return amount']),
     ('cart.py', ['  class Cart:', '      def __init__(self) -> None:', '!         self.items = []',
                  '          self._discount = 0', '  ', '      def total(self) -> int:',
                  '          return sum(p for _, p in self.items) - ...']),
     [(('L', 1), ('R', 2)), (('L', 6), ('R', 2))]),
    ('pay asks the cart; only Cart works on its list',
     ('checkout.py', ['  def pay(cart: Cart, gateway: Gateway, ...) -> int:', '+     if cart.is_empty():',
                      '          return 0', '      amount = ...', '      if not dry_run:',
                      '          gateway.charge(amount)', '+         cart.clear()', '      return amount']),
     ('cart.py', ['  class Cart:', '      ...', '  ', '+     def is_empty(self) -> bool:', '+         return not self.items',
                  '  ', '+     def clear(self) -> None:', '+         self.items.clear()']),
     [(('L', 1), ('R', 3)), (('L', 6), ('R', 6))]))

figure(
    'shallow-module', 'shallow-module: Catalog shows six small methods',
    'shallow-module: buy calls has, stock, set_stock and price of Catalog to take one item; '
    'after, Catalog has reserve, which does those steps, and shows three methods',
    ('buy takes an item from the stock in four calls',
     ('checkout.py', ['  def buy(catalog: Catalog, cart: Cart, name: str) -> bool:',
                      '!     if not catalog.has(name) or catalog.stock(name) == 0:', '          return False',
                      '!     catalog.set_stock(name, catalog.stock(name) - 1)', '!     cart.add(name, catalog.price(name))',
                      '      return True']),
     ('catalog/__init__.py', ['  class Catalog:', '      def add(self, name, price, count): ...',
                              '      def names(self): ...', '!     def has(self, name): ...', '!     def price(self, name): ...',
                              '!     def stock(self, name): ...', '!     def set_stock(self, name, count): ...']),
     [(('L', 1), ('R', 3)), (('L', 1), ('R', 5)), (('L', 3), ('R', 6)), (('L', 4), ('R', 4))]),
    ('Catalog does the steps in one method, and keeps the stock to itself',
     ('checkout.py', ['  def buy(catalog: Catalog, cart: Cart, name: str) -> bool:',
                      '+     price = catalog.reserve(name)', '      if price is None:', '          return False',
                      '      cart.add(name, price)', '      return True']),
     ('catalog/__init__.py', ['  class Catalog:', '      def add(self, name, price, count): ...',
                              '      def names(self): ...', '+     def reserve(self, name) -> int | None:',
                              '+         """Takes one from the stock; returns its price."""']),
     [(('L', 1), ('R', 3))]))
