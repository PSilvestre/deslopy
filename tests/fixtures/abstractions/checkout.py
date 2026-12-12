from orders import Order
from gateway import price, name


def _create(sku, units, cost):
    return Order(sku, units, cost)


def _format(order, mode):
    if mode == "short":
        return name(order)
    else:
        return f"{name(order)} {price(order)}"


def eligible(count: int, amount: int) -> bool:
    return count >= 8 and amount > 20


def run():
    a = _create("box", 8, 40)
    b = _create("bag", 2, 12)
    return _format(a, "short"), _format(b, mode="short")
