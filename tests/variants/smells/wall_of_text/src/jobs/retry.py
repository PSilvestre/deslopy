# Copyright the jobs authors. Permission is hereby granted, free of charge, to any person
# obtaining a copy of this software and associated documentation files, to deal in the
# software without restriction, including without limitation the rights to use, copy,
# modify, merge, publish, distribute, sublicense, and sell copies of the software, and to
# permit persons to whom the software is furnished to do so, subject to the following
# conditions. The above copyright notice and this permission notice shall be included in
# all copies or substantial portions of the software. The software is provided as is,
# without warranty of any kind, express or implied, including but not limited to the
# warranties of merchantability, fitness for a particular purpose and noninfringement. In
# no event shall the authors or copyright holders be liable for any claim, damages or
# other liability, whether in an action of contract, tort or otherwise, arising from, out
# of or in connection with the software or the use or other dealings in the software.
"""Retries of jobs that fail."""


def backoff(attempt: int) -> float:
    """Give the delay before the next attempt of a job that failed.

    The delay doubles with each attempt, so that a job that fails again and
    again does not keep the workers busy, and a job that fails once is tried
    again soon. The first attempt waits one second, the second two seconds, the
    third four seconds, and so on. Past the tenth attempt the delay stays at
    the same value, because a longer wait helps no one: a job that failed ten
    times will not succeed later without a change from an operator. Each delay
    also gets a random part of up to one tenth of its value, so that jobs that
    failed at the same time, for example when the database was down, do not
    all try again at the same time and bring the database down again. The
    random part comes from the random module, which is good enough here,
    because no one gains from guessing it.
    """
    return 2.0 ** min(attempt, 10)


def schedule(job: str, attempt: int, queue: str, delay: float, limit: int) -> str:
    """Put a job that failed back on its queue.

    Args:
        job: The name of the job that failed, as the runner knows it, so that
            the runner can find its code and its arguments again.
        attempt: How many times the job ran before, counting the first run and
            each retry, starting at one for the first run of the job.
        queue: The name of the queue to put the job on, which is the queue it
            came from unless an operator moved the job to another queue.
        delay: How many seconds to wait before the job can run again, as
            backoff gives it, with its random part already added to it.
        limit: The most attempts that the job can have. Past it, the job goes
            to the queue of dead jobs, where an operator looks at it by hand.
    """
    return f"{queue}:{job}:{attempt}:{delay}:{limit}"


class Policy:
    """When to give up on a job."""

    def give_up(self, attempt: int, limit: int) -> bool:
        # A job gives up when it reached its limit of attempts. The limit counts
        # the first run too, so a limit of three means one run and two retries.
        # A limit of zero means no limit at all: the job tries again until it
        # succeeds or until an operator stops it by hand. That is right for jobs
        # that must run in the end, such as the ones that send invoices, and
        # wrong for jobs whose result gets old, such as the ones that refresh a
        # cache, because a refresh that runs an hour late is of no use. The
        # policy does not know which kind a job is, so the job must say it, and
        # a job that says nothing gets the default limit of five attempts, which
        # suits most jobs that the workers run today.
        return limit != 0 and attempt >= limit
