from orders.cart import Cart
from orders.catalog import Catalog
from orders.checkout import buy, pay
from orders.delivery import Delivery
from orders.payment import Gateway
from orders.pricing import shipping_fee
from orders.receipts import EmailReceipt
from orders.senders import EmailSender
from orders.shipping import Warehouse


def main() -> None:
    cart, gateway, catalog = Cart(), Gateway(), Catalog()
    catalog.add("tea", 4, count=10)
    print(", ".join(catalog.names()))
    buy(catalog, cart, "tea")
    gateway.connect("key")
    print(pay(cart, gateway, "WELCOME"))
    print(pay(cart, gateway, "SPRING", dry_run=True))
    warehouse = Warehouse("Dock 3")
    print(warehouse.dispatch("tea"), warehouse.days(Delivery.EXPRESS), shipping_fee(Delivery.EXPRESS))
    print(EmailSender().send("ana@example.com", EmailReceipt(4).text()))
