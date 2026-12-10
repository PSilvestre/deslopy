from runqueue.queue.stats import Ledger, Stats


def tally(stats: Stats, ledger: Ledger) -> None:
    stats.done.append(1)
    stats.failed.append(2)
    ledger.used.clear()
    print(stats.total(), stats.name(1))
    ledger.add(3)
