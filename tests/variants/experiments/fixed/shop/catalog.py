class Catalog:
    def __init__(self):
        self.counts = {}

    def reserve(self, name: str) -> None:
        self.counts[name] -= 1
