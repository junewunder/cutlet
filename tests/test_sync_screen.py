"""Run from the repository root with python -m unittest discover -s tests."""
import unittest

import numpy as np

from workers.sync_screen import RATE, offset


class ScreenSync(unittest.TestCase):
    def test_sign_and_gain(self):
        audio = np.random.default_rng(3).normal(size=RATE * 4)
        for shift in (-1200, 0, 704):
            camera = audio[RATE:3 * RATE]
            screen = audio[RATE + shift:3 * RATE + shift]
            self.assertEqual(offset(camera, screen * 0.3)[0], shift / RATE)

    def test_rejects_silence_and_repeated_tones(self):
        for audio in (np.zeros(RATE), np.sin(np.arange(RATE) * np.pi / 8)):
            with self.assertRaises(ValueError):
                offset(audio, audio)
