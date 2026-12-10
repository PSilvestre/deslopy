from net.kinds import Stream


def listen(backlog: int) -> Stream:
    return Stream(backlog)
