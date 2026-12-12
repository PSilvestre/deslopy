__all__ = ["public"]


def public(item, option):
    return item


def _price(units, scale=1):
    return units * scale


def _display(amount, *, verbose):
    verbose = bool(amount) and verbose
    if verbose:
        return f"{amount} USD"
    return str(amount)


def _round(amount, places):
    if amount > 10:
        places = 2
    return round(amount, places)


def _units(order):
    return int(order.quantity)


def _callback(value, flag):
    return value


def _dynamic(x, unused):
    return locals()


def _capture(x, y):
    def add():
        return x + y
    return add()


def bill(order):
    units = _units(order)
    return _display(_price(units, 10), verbose=False), _round(order.total, 3)


def preview(order):
    return _display(_price(_units(order)), verbose=False)


def items(values):
    return list(set(values)), tuple(sorted(values))


def custom(values, list):
    return tuple(list(values))


def run(x):
    callbacks = [_callback]
    return callbacks, _callback(x, 2), _callback(x, 2), public(x, 1), _dynamic(x, 1), _capture(x, 2)
