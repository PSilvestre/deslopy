import orjson


def dumps(data: dict) -> bytes:
    return orjson.dumps(data)
