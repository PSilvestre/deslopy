def render(rows: list[str], width: int) -> str:
    return "\n".join(row.ljust(width) for row in rows)
