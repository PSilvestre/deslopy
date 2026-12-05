from typing import Protocol


class _Config(Protocol):
    @property
    def log_zeros(self) -> bool: ...


def zeros(config: _Config) -> bool:
    return config.log_zeros
