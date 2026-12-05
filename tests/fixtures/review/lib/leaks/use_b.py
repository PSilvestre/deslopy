from lib.leaks.records import Context, Grid, Result, Schema


def plug(context: Context, result: Result, schema: Schema, grid: Grid) -> int:
    schema.selections["x"] = 1
    grid.resume_at(3)
    result.sends.append(1)
    return context.pool.take() + len(result.sends) + len(str(result.where))
