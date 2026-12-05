from lib.switches.events import Event


def reached(event: Event) -> None:
    if event is Event.MICROBATCH_END:
        print("flush")
    if event is Event.START:
        print("publish")


def passed(event: Event) -> None:
    if event is not Event.MICROBATCH_END:
        print("drain")


def acts_at(event: Event) -> bool:
    deadline = event is Event.STEP_PREPARED
    return deadline or event is Event.END


def at(event: Event) -> None:
    if event is Event.STEP_PREPARED:
        print("wait")
    else:
        print("count")
