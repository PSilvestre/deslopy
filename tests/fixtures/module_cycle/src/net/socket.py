from net.kinds import Stream

BACKLOG_MOST = 128


def listen(backlog: int) -> Stream:
    return Stream(backlog)
