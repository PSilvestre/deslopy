class Block:
    def __init__(self):
        self.slices: dict[str, str] = {}
        self.outputs: list[str] = []
        self._prefix = "slice"

    def add_slice(self, value: str) -> str:
        key = f"{self._prefix}{len(self.slices)}"
        self.slices[key] = value
        return key

    def finish(self):
        return self._prefix, self.slices, tuple(self.outputs)
