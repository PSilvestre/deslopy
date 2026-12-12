from dataclasses import dataclass


@dataclass(frozen=True)
class Draft:
    name: str
    version: int = 1
    stamp: str = ""


def stamp(name, version):
    draft = Draft(name, version, "")
    return Draft(name=name, version=version, stamp=str(draft))


class Preview:
    def render(self, mode):
        previous = self.mode
        try:
            self.mode = mode
            return self.draw()
        finally:
            self.mode = previous

    def measure(self, mode):
        saved = self.mode
        try:
            self.mode = mode
            return self.size()
        finally:
            self.mode = saved


class Options:
    def __init__(self, values):
        self.values = values

    @property
    def width(self) -> int:
        """Width in cells."""
        return self.values["width"]

    @width.setter
    def width(self, value: int):
        self.values["width"] = value

    @property
    def height(self) -> int:
        """Height in cells."""
        return self.values["height"]

    @height.setter
    def height(self, value: int):
        self.values["height"] = value

    @property
    def depth(self) -> int:
        """Depth in cells."""
        return self.values["depth"]

    @depth.setter
    def depth(self, value: int):
        self.values["depth"] = value


def cache(request):
    return request.cached


def lookup(request):
    return request.lookup()


def dispatch(request):
    result = cache(request)
    if result is not None:
        return result
    result = lookup(request)
    if result is not None:
        return result
    return None


def preview(query):
    found = cache(query)
    if found is not None:
        return found
    found = lookup(query)
    if found is not None:
        return found
    return None
