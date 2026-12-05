from orders.catalog.names import key


class Catalog:
    def __init__(self) -> None:
        self._prices: dict[str, int] = {}
        self._stock: dict[str, int] = {}

    def add(self, name: str, price: int, count: int) -> None:
        self._prices[key(name)] = price
        self._stock[key(name)] = count

    def names(self) -> list[str]:
        return sorted(self._prices)

    def has(self, name: str) -> bool:
        return key(name) in self._prices

    def price(self, name: str) -> int:
        return self._prices[key(name)]

    def stock(self, name: str) -> int:
        return self._stock.get(key(name), 0)

    def set_stock(self, name: str, count: int) -> None:
        self._stock[key(name)] = max(count, 0)
