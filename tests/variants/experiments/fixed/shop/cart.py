from shop.catalog import Catalog
from shop.shipping import dispatch


def buy(catalog: Catalog, name: str):
    catalog.reserve(name)


def pack(width: int, height: int, depth: int):
    return dispatch((width, height, depth))
