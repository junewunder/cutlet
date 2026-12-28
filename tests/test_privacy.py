import unittest

from workers.privacy import classify


class Privacy(unittest.TestCase):
    def test_categories(self):
        for category, sample in [
            ("email", "demo @ example.org"),
            ("account", "Signed in as Example"),
            ("token", "API_KEY = example"),
            ("token", "ghp_" + "sample" * 6),
            ("password", "password: example"),
            ("home", "/home/example/Desktop"),
            ("home", r"C:\Users\example"),
        ]:
            self.assertIn(category, classify(sample))
        self.assertEqual(classify("Open the first project"), [])
