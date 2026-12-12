import orders


def price(order):
    return orders.total(order)


def name(order):
    return orders.title(order)
