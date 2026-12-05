import net

BACKLOG_MOST = 128


def listen(backlog: int) -> "net.Stream":
    return net.Stream(backlog)
