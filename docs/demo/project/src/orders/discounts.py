from orders import pricing
from orders.cart import Cart

COUPONS = {"WELCOME": 5, "SPRING": 10}


def value(coupon: str, cart: Cart) -> int:
    percent = COUPONS.get(coupon, 0)
    return pricing.gross(cart.total()) * percent // 100
