class Cart:
    def __init__(self) -> None:
        self.items: list[tuple[str, int]] = []
        self._discount = 0

    def add(self, name: str, price: int) -> None:
        self.items.append((name, price))

    def total(self) -> int:
        return sum(price for _, price in self.items) - self._discount
