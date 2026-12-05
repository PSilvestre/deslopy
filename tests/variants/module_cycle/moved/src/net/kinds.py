BACKLOG_MOST = 128


class Stream:
    def __init__(self, backlog: int) -> None:
        self.backlog = min(backlog, BACKLOG_MOST)
