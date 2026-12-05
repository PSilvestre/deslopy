"""Names that old callers use."""

import warnings

from jobs.store import Pool, load

# Backward compatibility: the old name of `load`.
read_jobs = load


def open_pool(size: int) -> Pool:
    warnings.warn("use Pool", DeprecationWarning, stacklevel=2)
    return Pool(size, None)


def capsule(array: object) -> object:
    # Ask for the legacy DLPack capsule, in JAX's legacy spelling, with JAX_LEGACY_PRNG off: the
    # words of others.
    return array
