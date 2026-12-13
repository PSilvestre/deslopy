import unittest

from timeline import Timeline


class TestTimeline(unittest.TestCase):
    def test_bookings(self):
        timeline = Timeline()
        self.assertEqual(timeline.busy(), 0)
        timeline.book(3, 8)
        timeline.book(0, 3)
        for start, end in [(4, 4), (2, 1), (2, 5), (0, 9)]:
            with self.assertRaises(ValueError):
                timeline.book(start, end)
            self.assertEqual(timeline.busy(), 8)
