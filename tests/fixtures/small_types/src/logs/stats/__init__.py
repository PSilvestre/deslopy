from logs.stats.rate import Rate
from logs.stats.tally import Tally
from logs.stats.window import Window

__all__ = ["Rate", "Tally", "Window", "percent"]


def percent(part: int, whole: int) -> int:
    return 0 if whole == 0 else part * 100 // whole
