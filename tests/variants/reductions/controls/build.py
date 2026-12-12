def build(xs):
    return (
        list([1]),
        tuple((1, 2)),
        list(tuple(xs)),
        tuple(tuple(x for x in xs)),
        tuple([x for x in xs]),
    )


def keep(xs):
    list([xs])  # Keep xs alive through this call.
    return list(xs), tuple(xs), tuple([1, 2]), dict(list(xs)), set(tuple(xs)), frozenset(list(xs))


def custom(xs, tuple):
    return tuple(list(xs)), list(tuple(xs)), tuple([x for x in xs])


async def collect(xs):
    return tuple([await x for x in xs]), tuple([x async for x in xs])
