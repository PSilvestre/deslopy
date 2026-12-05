from typing import assert_never

from jobs.kinds import Circle, Color, Shape, Square, Triangle

Plain = Circle | Square | Triangle


def area(shape: Shape) -> float:
    if isinstance(shape, Circle):
        return 3.14
    if isinstance(shape, Square):
        return 1.0
    if isinstance(shape, Triangle):
        return 0.5
    return 0.0


def name(shape: Shape) -> str:
    match shape:
        case Circle():
            return "circle"
        case Square():
            return "square"
        case Triangle():
            return "triangle"
    return "shape"


def corners(shape: Plain) -> int:
    match shape:
        case Circle():
            return 0
        case Square():
            return 4
        case Triangle():
            return 3
        case _:
            assert_never(shape)


def plain(shape: Shape) -> bool:
    return isinstance(shape, (Circle, Square, Triangle))


def paint(color: Color) -> str:
    if color == Color.RED:
        return "#f00"
    elif color == Color.GREEN:
        return "#0f0"
    return "#00f"


def warm(color: Color) -> bool:
    match color:
        case Color.RED:
            return True
        case Color.GREEN | Color.BLUE:
            return False
    return False


def blend(color: Color, soft: bool) -> list[str]:
    # Guards: each holds the colors that it does not name, and a new one too.
    steps = []
    if color is Color.RED and soft:
        steps.append("fade")
    if color is not Color.BLUE:
        steps.append("mix")
    return steps


def bright(colors: list[Color]) -> list[Color]:
    return [color for color in colors if color is Color.RED or color is Color.GREEN]


def unit(mode: str) -> str:
    if mode == "fast":
        return "ms"
    if mode == "slow":
        return "s"
    return "?"


def budget(mode: str) -> int:
    return 10 if mode == "fast" else 100 if mode == "slow" else 0


def known(mode: str) -> bool:
    return mode in ("fast", "slow")


def show(shape: Shape, color: Color, mode: str) -> None:
    print(area(shape), name(shape), plain(shape), corners(Circle()), paint(color), warm(color), color.label())
    print(unit(mode), budget(mode), known(mode), blend(color, True), bright([color]))
