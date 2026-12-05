class Report:
    def render(self, rows: list[str]) -> str:
        raise NotImplementedError

    def signed(self, body: str) -> str:
        return body + "\n-- jobs"


class Html(Report):
    def render(self, rows: list[str]) -> str:
        """Rows as HTML paragraphs."""
        cleaned = [row.strip() for row in rows]
        kept = [row for row in cleaned if row]
        body = "".join(f"<p>{row}</p>" for row in kept)
        return self.signed(body)

    def title(self) -> str:
        name = type(self).__name__
        return name.lower()


class Text(Report):
    def render(self, rows: list[str]) -> str:
        cleaned = [row.strip() for row in rows]
        kept = [row for row in cleaned if row]
        body = "\n".join(kept)
        return self.signed(body)

    def title(self) -> str:
        name = type(self).__name__
        return name.lower()


class Csv(Report):
    def render(self, rows: list[str]) -> str:
        return ",".join(rows)


def publish(rows: list[str]) -> None:
    for report in (Html(), Text(), Csv()):
        print(report.render(rows))
    print(Html().title(), Text().title())
