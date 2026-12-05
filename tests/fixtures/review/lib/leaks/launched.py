from dataclasses import dataclass

from lib.leaks.records import Pool


@dataclass(frozen=True)
class Launched:
    """What a put set going: a record, with one derived view."""

    sends: tuple[Pool, ...] = ()
    receives: tuple[Pool, ...] = ()

    @property
    def transfers(self) -> tuple[Pool, ...]:
        return (*self.sends, *self.receives)
