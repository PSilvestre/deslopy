try:
    import yaml
except ImportError:
    yaml = None

try:
    import attrs
except ModuleNotFoundError:
    attrs = None

try:
    import orjson
except ImportError:
    orjson = None

try:
    import uvloop
except ImportError:
    uvloop = None

try:
    import orjson as fast
    import yaml as slow
except ImportError:
    fast = slow = None


def dump(data: dict) -> str:
    try:
        from .fast import dumps
    except (ImportError, AttributeError):
        return str(data)
    try:
        import yaml as text
    except ImportError:
        text = None
    if text is None or attrs is None:
        return str(data)
    return str(dumps(data), orjson, uvloop, fast, slow)
