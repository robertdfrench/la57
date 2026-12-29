"""Temporary check of the required test workflow. Close without merging."""
import unittest


class BranchProtectionTest(unittest.TestCase):
    def test_required_check(self):
        self.fail("Deliberate failure to verify trunk protection")
