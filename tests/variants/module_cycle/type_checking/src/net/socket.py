from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from net.kinds import Stream

BACKLOG_MOST = 128


def accept(stream: "Stream") -> None:
    print(stream)
