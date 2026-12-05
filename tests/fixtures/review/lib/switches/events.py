import enum


class Event(enum.Enum):
    START = "start"
    FORWARD = "forward"
    BACKWARD = "backward"
    MICROBATCH_END = "microbatch_end"
    STEP_PREPARED = "step_prepared"
    END = "end"
