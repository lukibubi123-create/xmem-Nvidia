#!/usr/bin/env python3
"""Regression test for GTK clicked callbacks in the desktop GUI."""
import ast
from pathlib import Path
import unittest


SOURCE = Path(__file__).resolve().parents[1] / "gui" / "victory-xmem"
EXPECTED_ACTIONS = {"play", "shaders", "warm", "doctor"}


class GtkCallbackTests(unittest.TestCase):
    def test_main_action_callbacks_accept_clicked_signal_arguments(self):
        tree = ast.parse(SOURCE.read_text(encoding="utf-8"))
        callbacks = {}

        for node in ast.walk(tree):
            if not isinstance(node, ast.Call):
                continue
            if not (isinstance(node.func, ast.Attribute) and node.func.attr == "action_button"):
                continue
            if len(node.args) < 3 or not isinstance(node.args[2], ast.Lambda):
                continue
            callback = node.args[2]
            call = callback.body
            if not isinstance(call, ast.Call) or not call.args:
                continue
            action = call.args[0]
            if isinstance(action, ast.Constant) and isinstance(action.value, str):
                callbacks[action.value] = callback.args

        self.assertEqual(set(callbacks), EXPECTED_ACTIONS)
        for action, args in callbacks.items():
            accepts_signal_args = bool(args.vararg or args.kwarg or args.posonlyargs or args.args)
            self.assertTrue(accepts_signal_args, f"{action} callback rejects GTK clicked arguments")


if __name__ == "__main__":
    unittest.main()
