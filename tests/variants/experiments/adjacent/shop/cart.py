from shop.catalog import Catalog
from shop.shipping import dispatch


def buy(catalog: Catalog, name: str):
    catalog.stock(name)
    catalog.set_stock(name, 0)


def pack(width: int, height: int, depth: int):
    return dispatch(depth=depth, width=width, height=height)
