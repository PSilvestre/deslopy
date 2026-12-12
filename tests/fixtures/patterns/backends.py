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


def reader(settings: Settings):
    if settings.backend is Backend.CSV:
        return CsvReader()
    elif settings.backend is Backend.JSON:
        return JsonReader()
    raise ValueError(settings.backend)


def writer(settings: Settings):
    match settings.backend:
        case Backend.JSON:
            return JsonWriter()
        case Backend.CSV:
            return CsvWriter()
        case _:
            raise ValueError(settings.backend)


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
