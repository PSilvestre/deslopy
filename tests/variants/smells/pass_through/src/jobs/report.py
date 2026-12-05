def render(rows: list[str], width: int) -> str:
    return "\n".join(row.ljust(width) for row in rows)


def section(title: str, rows: list[str], width: int) -> str:
    return title + "\n" + render(rows, width)


def page(titles: list[str], rows: list[str], width: int) -> str:
    return "\n\n".join(section(title, rows, width=width) for title in titles)


def report(rows: list[str], *, width: int = 80) -> str:
    return page(["Sales", "Stock"], rows, width)


def framed(rows: list[str], width: int) -> str:
    return report(rows, width=width)


def summary(rows: list[str], width: int) -> str:
    return render(rows, width) + section("Total", rows, width)


def digest(rows: list[str], width: int) -> str:
    return summary(rows, width).upper()


def run() -> None:
    print(framed(["a"], 40), digest(["b"], 20))
