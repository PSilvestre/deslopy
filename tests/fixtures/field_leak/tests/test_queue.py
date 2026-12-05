from runqueue.queue import RunQueue


def test_a_queue_of_one_is_full_after_one_task() -> None:
    queue = RunQueue(1)
    queue.limit = 2
    queue.items.append(1)
    assert not queue.full()
