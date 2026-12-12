from middle import _adapt, _left, _right, _shared


def _unused(x):
    return _left(x) + _right(x) + _shared(x)


def _start(x):
    return _adapt(x)


def run(x):
    return _start(x), _shared(x)
