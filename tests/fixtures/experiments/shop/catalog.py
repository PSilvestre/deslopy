class Catalog:
    def __init__(self):
        self.counts = {}

    def stock(self, name: str) -> int:
        return self.counts[name]

    def set_stock(self, name: str, count: int) -> None:
        self.counts[name] = count
