import base64


def decode(value):
    try:
        if hasattr(base64, "decodebytes"):
            return base64.decodebytes(value)
        else:
            return base64.decodestring(value)
    except ValueError as exc:
        raise RuntimeError("invalid data") from exc


load_message = load_attachment = decode


def load_optional(value):
    try:
        if hasattr(base64, "decodebytes"):
            return base64.decodebytes(value)
        else:
            return base64.decodestring(value)
    except ValueError:
        return None
