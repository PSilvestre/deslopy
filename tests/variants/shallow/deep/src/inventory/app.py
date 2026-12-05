from inventory.store import Store


def run(pairs: list[tuple[int, int]]) -> int:
    store = Store(8)
    kept = store.load(pairs)
    return store.summary() + kept
