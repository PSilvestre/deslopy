from dataclasses import dataclass


@dataclass
class Order:
    sku: str
    units: int
    cost: int


@dataclass
class Ticket:
    sku: str
    units: int
    cost: int


def convert(order: Order) -> Ticket:
    return Ticket(order.sku, cost=order.cost, units=order.units)


def total(order: Order) -> int:
    return order.cost * order.units


def title(order: Order) -> str:
    return order.sku.upper()


def discounted(units: int, cost: int) -> bool:
    return units >= 8 and cost > 20
