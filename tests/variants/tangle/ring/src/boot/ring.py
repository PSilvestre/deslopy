from __future__ import annotations


class A:
    def __init__(self, next: B | None) -> None:
        self.next = next


class B:
    def __init__(self, next: C | None) -> None:
        self.next = next


class C:
    def __init__(self, next: D | None) -> None:
        self.next = next


class D:
    def __init__(self, next: E | None) -> None:
        self.next = next


class E:
    def __init__(self, next: F | None) -> None:
        self.next = next


class F:
    def __init__(self, next: G | None) -> None:
        self.next = next


class G:
    def __init__(self, next: H | None) -> None:
        self.next = next


class H:
    def __init__(self, next: A | None) -> None:
        self.next = next
