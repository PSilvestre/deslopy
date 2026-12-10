from lib.switches.kinds import Bar, Transfer


def style(bar: Bar) -> str:
    if bar.kind == "compute":
        return "solid"
    if bar.kind in ("send", "recv"):
        return "hatched"
    raise ValueError(bar.kind)


def timing(bar: Bar) -> int:
    kind = bar.kind
    if kind == "compute":
        return 1
    if kind in ("send", "recv"):
        return 2
    raise ValueError(kind)


def run(transfer: Transfer) -> None:
    if transfer.kind == "start":
        print("start")
    if transfer.kind == "send":
        print("send")
    if transfer.kind == "recv":
        print("recv")
