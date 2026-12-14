#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
import unittest
from ready import schedule


def task(key, needs="", verified="-"):
    return dict(id=key, owner="integration", deliverable=key, needs=needs, verified=verified)


class QueueTest(unittest.TestCase):
    def test_join_and_missing_commit(self):
        tasks = [task("join", "left right"), task("left", verified="aaaaaaaa"),
                 task("right", verified="bbbbbbbb"), task("other")]
        states = {key: state for _, key, state, _ in schedule(tasks, lambda _: True)}
        self.assertEqual(states["join"], "ready")
        states = {key: state for _, key, state, _ in schedule(tasks, lambda rev: rev == "aaaaaaaa")}
        self.assertEqual(states["join"], "blocked by right")
        self.assertEqual(states["right"], "awaiting bbbbbbbb")
        self.assertEqual(states["other"], "ready")

    def test_errors(self):
        for tasks in ([task("a", "b")], [task("a", "a")], [task("a"), task("a")],
                      [task("a", "b"), task("b", "a")], [task("a", verified="HEAD")]):
            with self.assertRaises(ValueError):
                schedule(tasks, lambda _: True)


if __name__ == "__main__":
    unittest.main()
