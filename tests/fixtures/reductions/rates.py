def _price(units, scale, /):
    return units * scale


def _display(amount, *, verbose):
    if verbose:
        return f"{amount} USD"
    return str(amount)


def _round(amount, places):
    places = 2
    return round(amount, places)


def _units(order):
    return int(order.quantity)


def bill(order):
    units = _units(order)
    return _display(_price(units, 10), verbose=False), _round(order.total, 3)


def preview(order):
    return _display(_price(order.quantity, 10), verbose=False)


def items(values):
    return tuple(list(values))
