from lib.interfaces.channel import report


class Link:
    def send(self, payload: bytes) -> None:
        print(payload)


def main() -> None:
    report(Link(), b"x")


def zeros_of() -> bool:
    from lib.interfaces.stats import zeros
    from upstream.config import OptimizerConfig

    return zeros(OptimizerConfig())
