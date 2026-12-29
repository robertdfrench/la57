"""Temporary check of the required test workflow. Close without merging."""
import unittest


class BranchProtectionTest(unittest.TestCase):
    def test_required_check(self):
        self.assertEqual("  mesa  ".strip(), "mesa")
