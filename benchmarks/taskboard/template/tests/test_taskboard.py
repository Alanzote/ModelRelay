import tempfile
import unittest
from pathlib import Path

from taskboard.models import Task
from taskboard.store import TaskStore


class TaskStoreTest(unittest.TestCase):
    def test_add_get_and_set_status(self):
        with tempfile.TemporaryDirectory() as td:
            store = TaskStore(Path(td) / "tasks.json")
            store.add(Task(id="T1", title="Bootstrap", priority="high", tags=["core"]))
            loaded = store.get("T1")
            self.assertIsNotNone(loaded)
            self.assertEqual(loaded.title, "Bootstrap")
            self.assertEqual(loaded.status, "todo")
            store.set_status("T1", "done")
            self.assertEqual(store.get("T1").status, "done")

    def test_duplicate_id_raises(self):
        with tempfile.TemporaryDirectory() as td:
            store = TaskStore(Path(td) / "tasks.json")
            store.add(Task(id="T1", title="One"))
            with self.assertRaises(ValueError):
                store.add(Task(id="T1", title="Two"))


if __name__ == "__main__":
    unittest.main()
