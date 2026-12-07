def first(jobs: list[str]) -> str | None:
    if jobs:
        return jobs[0]
    raise ValueError("no jobs")


def named(jobs: dict[str, str], name: str) -> str | None:
    return jobs.get(name)


def last(jobs: list[str]) -> str | None:
    for job in reversed(jobs):
        return job


def report(jobs: list[str]) -> None:
    head = first(jobs)
    if head is not None:
        print(head)
    print(named({}, "a"), last(jobs))
