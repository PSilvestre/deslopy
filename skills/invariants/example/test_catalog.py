import unittest

from catalog import load_catalog


class TestCatalog(unittest.TestCase):
    def test_ids(self):
        ids = [9, 4, 9]
        catalog = load_catalog(ids)
        ids.clear()
        self.assertEqual(catalog.first(), 4)
        self.assertEqual(catalog.count(), 2)
        with self.assertRaises(ValueError):
            load_catalog([])
