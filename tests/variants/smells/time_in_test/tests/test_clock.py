import asyncio
import time
from time import monotonic as now

from jobs.clock import pause, sleep


def test_waits_for_the_worker() -> None:
    pause()
    time.sleep(0.5)


def test_reads_the_clock() -> None:
    started = now()

    def poll() -> None:
        while now() - started < 1:
            pass

    poll()


async def test_yields() -> None:
    await asyncio.sleep(0)


def test_calls_its_own_sleep() -> None:
    assert sleep(2) == 2
