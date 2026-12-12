from contextlib import contextmanager
from dataclasses import dataclass, replace
from typing import overload


@dataclass(frozen=True)
class Draft:
    name: str
    version: int = 1
    stamp: str = ""


def stamp(name, version):
    draft = Draft(name, version, "")
    return replace(draft, stamp=str(draft))


class Preview:
    @contextmanager
    def using_mode(self, mode):
        previous = self.mode
        try:
            self.mode = mode
            yield
        finally:
            self.mode = previous

    def render(self, mode):
        with self.using_mode(mode):
            return self.draw()

    def measure(self, mode):
        with self.using_mode(mode):
            return self.size()


class Dimension:
    def __init__(self, doc):
        self.__doc__ = doc

    def __set_name__(self, owner, name):
        self.name = name

    @overload
    def __get__(self, obj: None, owner: type) -> "Dimension": ...

    @overload
    def __get__(self, obj: "Options", owner: type | None = None) -> int: ...

    def __get__(self, obj, owner=None):
        return self if obj is None else obj.values[self.name]

    def __set__(self, obj, value: int):
        obj.values[self.name] = value


class Options:
    width: Dimension = Dimension("Width in cells.")
    height: Dimension = Dimension("Height in cells.")
    depth: Dimension = Dimension("Depth in cells.")

    def __init__(self, values):
        self.values = values


def cache(request):
    return request.cached


def lookup(request):
    return request.lookup()


def dispatch(request):
    for handler in (cache, lookup):
        result = handler(request)
        if result is not None:
            return result
    return None


def preview(query):
    return dispatch(query)
