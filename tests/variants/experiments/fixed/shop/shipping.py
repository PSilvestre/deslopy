from shop.catalog import Catalog
from shop.box import volume


def ship(store: Catalog, product: str):
    store.reserve(product)


def dispatch(size: tuple[int, int, int]):
    return volume(*size)
