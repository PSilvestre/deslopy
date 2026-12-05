from net.kinds import Kind, describe
from net.socket.datagram import Datagram


def open_datagram(port: int) -> str:
    return f"{describe(Kind.DATAGRAM)} on {Datagram(port).port}"
