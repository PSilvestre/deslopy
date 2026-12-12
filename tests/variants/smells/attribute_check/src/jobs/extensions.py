"""Probes that can succeed or fail at runtime."""


class Request:
    body: bytes

    def __init__(self, debug: bool):
        if debug:
            self.trace = []

    def read(self):
        if not hasattr(self, "body"):
            self.body = b""
        if hasattr(self, "trace"):
            self.trace.append(self.body)
        return self.body

    def install(self, plugin):
        setattr(self, "on_close", plugin)

    def close(self):
        hook = getattr(self, "on_close", None)
        if callable(hook):
            hook()


def check(request: Request):
    return hasattr(request, "__dict__")


class Transport:
    def send(self):
        if hasattr(self, "flush"):
            self.flush()
        hook = getattr(self, "on_send", None)
        if callable(hook):
            hook()


class Buffered(Transport):
    def flush(self):
        print("sent")


def notify(transport: Transport):
    if hasattr(transport, "notify"):
        transport.notify()
