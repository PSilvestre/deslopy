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


def command(deprecated: bool = False):
    """Make a command.

    :param deprecated: Tell callers
        that the command is deprecated.

    .. versionchanged:: 2.0
        Added the ``deprecated`` option.
    """
    return deprecated


def load_shimmer():
    """Read the shimmer settings."""
    return {}


# Backward-compatible alias.
read_pool = open_pool

# Shims for old scripts.
get_jobs = read_jobs


def decode(data):
    """Read a legacy archive format."""
    return data.split()


def bridge(stream):
    """A shim over a binary stream."""
    return stream


def describe(deprecated=False):
    """Format a field.

    Args:
        deprecated: Include deprecated keys.
    """
    return str(deprecated)


def active():
    # This API is not deprecated.
    return True


# Keep the legacy path only for callers that supply a file.
open_jobs = read_jobs
