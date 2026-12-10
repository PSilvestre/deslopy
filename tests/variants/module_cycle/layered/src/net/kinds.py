from net.wire.limits import BACKLOG_MOST


class Stream:
    def __init__(self, backlog: int) -> None:
        self.backlog = min(backlog, BACKLOG_MOST)
