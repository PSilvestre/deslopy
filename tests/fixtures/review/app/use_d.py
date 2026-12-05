from lib.leaks.pacer import Context


def outside(context: Context) -> int:
    return context.pool.take() + 1
