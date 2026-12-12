from shop.catalog import Catalog
from shop.box import volume


def ship(store: Catalog, product: str):
    store.stock(product)
    store.set_stock(product, 0)


def dispatch(width: int, height: int, depth: int):
    return volume(height, depth, width)
