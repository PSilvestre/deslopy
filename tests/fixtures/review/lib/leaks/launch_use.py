from lib.leaks.launched import Launched


def wait(launched: Launched) -> int:
    return sum(pool.take() for pool in launched.sends)


def count(launched: Launched) -> int:
    total = len(launched.sends)
    return total
