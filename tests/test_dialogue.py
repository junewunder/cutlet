import unittest

from workers.transcribe import compare


def check(expected, heard, offset=0):
    words = [dict(text=w, at=i/4, timed=True, id="a") for i, w in enumerate(expected.split())]
    audio = [dict(text=w, at=i/4+offset) for i, w in enumerate(heard.split())]
    return compare(words, audio)["differences"]


class Dialogue(unittest.TestCase):
    def test_normal_transcription_variants(self):
        self.assertEqual(check("It's two ice-creams.", "ITS 2 ice creams"), [])
        self.assertEqual(check("The colour", "the color"), [])
        self.assertEqual(check("You can", "you can!", .4), [])

    def test_omissions_extras_and_caption_drift(self):
        missing = check("please open the file", "open the file")
        self.assertEqual(missing[0]["kind"], "missing")
        self.assertEqual(missing[0]["at"], 0)
        self.assertEqual(check("please open", "")[0]["expected_words"], 2)
        self.assertEqual(check("left", "right")[0]["kind"], "different")
        self.assertEqual(check("keep going", "keep um going")[0]["kind"], "extra")
        self.assertEqual(check("late", "late", 1.5)[0]["kind"], "timing")
