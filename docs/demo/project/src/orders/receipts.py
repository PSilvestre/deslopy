class Receipt:
    def __init__(self, amount: int) -> None:
        self.amount = amount

    def text(self) -> str:
        return f"Paid {self.amount}"


class EmailReceipt(Receipt):
    def text(self) -> str:
        return f"<p>Paid <b>{self.amount}</b></p>"


class SmsReceipt(Receipt):
    def text(self) -> str:
        return f"PAID {self.amount}"


class PostReceipt(Receipt):
    def text(self) -> str:
        return f"Paid {self.amount}\n\nThank you."
