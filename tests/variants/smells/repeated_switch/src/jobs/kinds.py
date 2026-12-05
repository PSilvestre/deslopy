import enum


class Shape:
    pass


class Circle(Shape):
    pass


class Square(Shape):
    pass


class Triangle(Shape):
    pass


class Color(enum.Enum):
    RED = 1
    GREEN = 2
    BLUE = 3

    def label(self) -> str:
        if self is Color.RED:
            return "red"
        if self is Color.GREEN:
            return "green"
        return "blue"
