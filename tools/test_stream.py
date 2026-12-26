import unittest
from unittest.mock import patch
from stream import Audience


class AudienceTest(unittest.TestCase):
    def test_aggregation_only_keeps_numeric_counts(self):
        totals = Audience()
        with patch("stream.time.monotonic", return_value=17):
            totals.add("twitch", "GG")
            totals.add("youtube", "哈哈")
            totals.add("youtube", "is that a secret?")
            self.assertEqual(totals.counts(), {"twitch": 1, "youtube": 2, "cheers": 1, "laughs": 1, "questions": 1})
        with patch("stream.time.monotonic", return_value=80):
            self.assertEqual(sum(totals.counts().values()), 0)

    def test_bounded_under_load(self):
        totals = Audience()
        for _ in range(1000):
            totals.add("youtube", "message")
        self.assertEqual(totals.counts()["youtube"], 500)


if __name__ == "__main__":
    unittest.main()
