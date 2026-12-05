from orders.delivery import Delivery
from orders.shipping.courier import Courier


class Warehouse:
    def __init__(self, address: str) -> None:
        self.address = address

    def dispatch(self, parcel: str) -> str:
        return Courier(self).pick_up(parcel)

    def days(self, delivery: Delivery) -> int:
        if delivery is Delivery.EXPRESS:
            return 1
        if delivery is Delivery.PICKUP:
            return 0
        return 3
