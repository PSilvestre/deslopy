import sys as runtime

MODE = "fast"


def scale(size: int) -> int:
    if not isinstance(size, int):
        raise TypeError("size")
    if MODE == "fast":
        return size * 2
    return size


def label(name: str | None = None) -> str:
    if name is None:
        return "job"
    return name


def run() -> None:
    print(scale(2), label(), label("a"))


def supports_feature():
    return runtime.version_info >= (3, 10)
