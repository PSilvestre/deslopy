from jobs.store import load


def first(path: str) -> str:
    """The first job in ``path`` (failure_model.md §7)."""
    # Load the jobs
    jobs = load(path)
    # The first wins (Ana, 2026-11-13).
    return jobs[0]  # one job at a time, as we decided
