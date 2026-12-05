class Reader:
    def read(self, path: str) -> str:
        return path


class JsonReader(Reader):
    pass


class CsvReader(Reader):
    pass


class XmlReader(Reader):
    pass


class Writer:
    def write(self, text: str) -> str:
        return text


# Below `Writer`, `TextWriter` holds the same pairs: the lower one is reported.
class TextWriter(Writer):
    pass


class JsonWriter(TextWriter):
    pass


class CsvWriter(TextWriter):
    pass


class XmlWriter(TextWriter):
    pass


# Three of its seven kinds have a reader: not most of them.
class Parser:
    def parse(self, text: str) -> str:
        return text


class JsonParser(Parser):
    pass


class CsvParser(Parser):
    pass


class XmlParser(Parser):
    pass


class YamlParser(Parser):
    pass


class TomlParser(Parser):
    pass


class IniParser(Parser):
    pass


class HtmlParser(Parser):
    pass
