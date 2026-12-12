from shop.catalog import Catalog
from shop.box import volume


def ship(store: Catalog, product: str):
    store.set_stock(product, store.stock(product) + 1)


def dispatch(width: int, height: int, depth: int):
    return volume(height + 1, depth, width)


def transfer(store: Catalog, product: str, source: Catalog):
    store.set_stock(product, source.stock(product) - 1)
