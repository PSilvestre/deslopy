from shop.catalog import Catalog
from shop.shipping import dispatch


def buy(catalog: Catalog, name: str):
    catalog.set_stock(name, catalog.stock(name) - 1)


def pack(width: int, height: int, depth: int):
    return dispatch(depth=depth, width=width, height=height)
