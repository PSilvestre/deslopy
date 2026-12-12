from shop.catalog import Catalog
from shop.box import volume


def ship(store: Catalog, product: str):
    store.set_stock(product, store.stock(product) - 1)


def dispatch(width: int, height: int, depth: int):
    return measure(height, depth, width)


def measure(x: int, y: int, z: int):
    return volume(x, y, z)
