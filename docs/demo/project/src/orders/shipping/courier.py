from __future__ import annotations

from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from orders.shipping import Warehouse


class Courier:
    def __init__(self, warehouse: Warehouse) -> None:
        self.warehouse = warehouse

    def pick_up(self, parcel: str) -> str:
        return f"{parcel} from {self.warehouse.address}"
