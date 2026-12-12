from enum import Enum


class Backend(Enum):
    CSV = "csv"
    JSON = "json"


class Settings:
    def __init__(self, backend: Backend):
        self.backend = backend


class CsvReader: ...
class JsonReader: ...
class CsvWriter: ...
class JsonWriter: ...


PRODUCTS = {Backend.CSV: (CsvReader, CsvWriter), Backend.JSON: (JsonReader, JsonWriter)}


def products(settings: Settings):
    pair = PRODUCTS.get(settings.backend)
    if pair is None:
        raise ValueError(settings.backend)
    return pair


def reader(settings: Settings):
    read, _ = products(settings)
    return read()


def writer(settings: Settings):
    _, write = products(settings)
    return write()


def inverted(settings: Settings):
    if settings.backend is Backend.CSV:
        return JsonWriter()
    elif settings.backend is Backend.JSON:
        return CsvWriter()
    raise ValueError(settings.backend)


def independent(backend: Backend):
    if backend is Backend.CSV:
        return CsvWriter()
    elif backend is Backend.JSON:
        return JsonWriter()
    raise ValueError(backend)
