from net import socket


class Stream:
    def __init__(self, backlog: int) -> None:
        self.backlog = min(backlog, socket.BACKLOG_MOST)
