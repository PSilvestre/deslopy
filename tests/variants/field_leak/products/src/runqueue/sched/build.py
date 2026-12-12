from runqueue.queue.build import Context, Event, Job, Resettable


def build(ctx: Context, event: Event):
    graph = ctx.graph
    graph.add("first")
    event.start = 1
    event.duration = 2
    event.stop = 3
    return event.copy().row()


def write(job: Job, context: Resettable):
    job.result = 7
    return context.graph
