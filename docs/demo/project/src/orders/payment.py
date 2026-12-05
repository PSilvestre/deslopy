class Gateway:
    def __init__(self) -> None:
        self._session: str | None = None

    def connect(self, key: str) -> None:
        self._session = f"session {key}"

    def charge(self, amount: int) -> int:
        if self._session is None:
            raise RuntimeError("call connect first")
        return amount
