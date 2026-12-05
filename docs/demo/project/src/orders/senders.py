class Sender:
    def send(self, to: str, text: str) -> str:
        raise NotImplementedError


class EmailSender(Sender):
    def send(self, to: str, text: str) -> str:
        return f"mail {to}: {text}"


class SmsSender(Sender):
    def send(self, to: str, text: str) -> str:
        return f"sms {to}: {text[:160]}"


class PostSender(Sender):
    def send(self, to: str, text: str) -> str:
        return f"post {to}: {text}"
