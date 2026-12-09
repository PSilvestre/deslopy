class Pool:
    def fill(self, size: int) -> None:
        print(size)

    def close(self) -> None:
        print("closed")


def open_pool() -> Pool:
    return Pool()


def use(size: int) -> None:
    # An exception in the `try` can leave `pool` None: the cleanup checks it. `size` is never None.
    pool: Pool | None = None
    try:
        pool = open_pool()
        pool.fill(size)
    except OSError:
        if pool is None:
            raise
    finally:
        if pool is not None:
            pool.close()
        if size is not None:
            print(size)


def run() -> None:
    use(2)
