class Base:
    def bind(self, store: object, context: object) -> None:
        self.store = store
        self.context = context


def group_of(context: object, groups: tuple[int, ...]) -> list[int]:
    return list(groups)


class Left(Base):
    def __init__(self, groups: tuple[int, ...]) -> None:
        self._groups = groups

    def bind(self, store: object, context: object) -> None:
        from lib.methods.helpers import group_of

        super().bind(store, context)
        self.replicas = group_of(context, self._groups)


class Right(Base):
    def __init__(self, groups: tuple[int, ...]) -> None:
        self._groups = groups

    def bind(self, store: object, context: object) -> None:
        from lib.methods.helpers import group_of

        super().bind(store, context)
        self.replicas = group_of(context, self._groups)
        self.extra = group_of(context, self._groups)
