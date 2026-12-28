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

    def test_home_requires_a_named_account(self):
        for sample in ("/home/demo42", "/Users/editor-a/file", r"C:\Users\editor.b"):
            self.assertIn("home", classify(sample))
        for sample in ("~/.local/bin/wf", "~/Documents", "/home/user", "/Users/you/",
                       r"C:\Users\USERNAME\file", "/home/<name>", "/home/"):
            self.assertNotIn("home", classify(sample))
