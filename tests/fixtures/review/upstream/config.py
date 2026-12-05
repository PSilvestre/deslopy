from dataclasses import dataclass


@dataclass
class OptimizerConfig:
    log_zeros: bool = False
    lr: float = 1.0
