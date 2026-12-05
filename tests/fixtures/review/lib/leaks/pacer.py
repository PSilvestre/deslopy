from lib.leaks.records import Grid, Pool, Schema


class Pacer:
    def __init__(self, grid: Grid) -> None:
        self._grid = grid

    def restart_at(self, line: int) -> None:
        self._grid.resume_at(line)


class Context:
    """A context object: the collaborators it hands to each plug-in, and two queries."""

    def __init__(self, pool: Pool, name: str) -> None:
        self.pool = pool
        self.name = name
        self._calls = 0

    def label(self) -> str:
        self._calls += 1
        return f"{self.name}-{self._calls}"


class Plugin:
    def __init__(self, context: Context, schema: Schema) -> None:
        self.context = context
        self.schema = schema

    def run(self) -> int:
        self.schema.selections["y"] = 2
        return self.context.pool.take()


class Other:
    def __init__(self, context: Context) -> None:
        self.context = context

    def run(self) -> int:
        taken = self.context.pool.take()
        return taken


def free(context: Context) -> int:
    return context.pool.take()
