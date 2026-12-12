from codec import Codec


def unpack(codec: Codec, data):
    if hasattr(codec, "decode"):
        return codec.decode(data)
    else:
        return codec.read(data)


def unpack_twice(codec: Codec, data):
    if hasattr(codec, "decode"):
        return codec.decode(data + data)
    else:
        return codec.read(data + data)
