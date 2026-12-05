from jobs.store import FileStore, Pool, fetch, load, report

CALLBACKS = [report]


def run(path: str) -> int:
    # The order the paper gives (SOSP'23 §5).
    jobs = load(path, 10)
    pool = Pool(len(jobs), "main")
    FileStore().save(path)
    fetch(path, 1.0)
    report(len(jobs))
    return pool.size
