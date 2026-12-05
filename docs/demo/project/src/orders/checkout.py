from orders import pricing
from orders.cart import Cart
from orders.catalog import Catalog
from orders.payment import Gateway


def buy(catalog: Catalog, cart: Cart, name: str) -> bool:
    if not catalog.has(name) or catalog.stock(name) == 0:
        return False
    catalog.set_stock(name, catalog.stock(name) - 1)
    cart.add(name, catalog.price(name))
    return True


def pay(cart: Cart, gateway: Gateway, coupon: str | None = None, *, dry_run: bool = False) -> int:
    if not cart.items:
        return 0
    amount = pricing.total(cart, coupon) if coupon is not None else pricing.gross(cart.total())
    if not dry_run:
        gateway.charge(amount)
        cart.items.clear()
    return amount
