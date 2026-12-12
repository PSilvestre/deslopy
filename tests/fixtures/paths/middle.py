def _leaf(x):
    return x * 2


def _left(x):
    return _leaf(x)


def _right(x):
    return _leaf(x)


def _shared(x):
    return x + 1


def _adapt(x):
    return finish(x)


def finish(x):
    return x + 3
