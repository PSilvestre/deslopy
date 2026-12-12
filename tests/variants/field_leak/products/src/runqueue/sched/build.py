from runqueue.queue.build import Context, Event


def build(ctx: Context, event: Event):
    ctx.graph.add("first")
    event.start = 1
    event.duration = 2
    event.stop = 3
    return event.copy().row()
