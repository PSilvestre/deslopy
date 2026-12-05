from orders import discounts
from orders.cart import Cart
from orders.delivery import Delivery

VAT = 20


def gross(net: int) -> int:
    return net + net * VAT // 100


def total(cart: Cart, coupon: str) -> int:
    off = discounts.value(coupon, cart)
    return gross(cart.total()) - off


def shipping_fee(delivery: Delivery) -> int:
    if delivery is Delivery.EXPRESS:
        return 9
    if delivery is Delivery.PICKUP:
        return 0
    return 4
