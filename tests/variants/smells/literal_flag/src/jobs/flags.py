def merge(totals: dict[str, int], more: dict[str, int], *, skip_total: bool = False) -> None:
    for key, value in more.items():
        if skip_total and key == "Total":
            continue
        totals[key] = totals.get(key, 0) + value


def render(rows: list[str], compact: bool = False) -> str:
    return " ".join(rows) if compact else "\n".join(rows)


def scan(rows: list[str], *, strict: bool = True) -> int:
    if not strict:
        return 0
    return len(rows)


class Picker:
    def pick(self, rows: list[str], first: bool = False) -> str:
        return rows[0] if first else rows[-1]


def show(rows: list[str], wide: bool = False) -> str:
    return "  ".join(rows) if wide else ",".join(rows)


def store(rows: list[str], ordered: bool = False) -> tuple[list[str], bool]:
    return rows, ordered


def emit(rows: list[str], loud: bool = False) -> None:
    print(show(rows, loud))


def run(quiet: bool) -> None:
    totals: dict[str, int] = {}
    merge(totals, {"a": 1})
    merge(totals, {"Total": 1}, skip_total=True)
    merge(totals, {"b": 2})
    print(render(["a"]), render(["b"], compact=True), render(["c"], True))
    print(scan(["a"]), scan(["b"]))
    print(Picker().pick(["a"], True), Picker().pick(["b"]))
    print(show(["a"]), show(["b"], wide=quiet), store(["a"], True))
    emit(["a"], True)
