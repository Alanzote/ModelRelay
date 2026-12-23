import json
from pathlib import Path
from typing import Dict, List, Optional

from taskboard.models import Task


class TaskStore:
    def __init__(self, path: Path):
        self.path = Path(path)

    def load(self) -> List[Task]:
        if not self.path.exists():
            return []
        raw = json.loads(self.path.read_text(encoding="utf-8"))
        return [Task.from_dict(item) for item in raw]

    def save(self, tasks: List[Task]) -> None:
        self.path.parent.mkdir(parents=True, exist_ok=True)
        payload = [t.to_dict() for t in tasks]
        self.path.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")

    def add(self, task: Task) -> Task:
        tasks = self.load()
        if any(t.id == task.id for t in tasks):
            raise ValueError(f"duplicate task id: {task.id}")
        tasks.append(task)
        self.save(tasks)
        return task

    def get(self, task_id: str) -> Optional[Task]:
        for t in self.load():
            if t.id == task_id:
                return t
        return None

    def set_status(self, task_id: str, status: str) -> Task:
        tasks = self.load()
        for idx, t in enumerate(tasks):
            if t.id == task_id:
                updated = Task.from_dict({**t.to_dict(), "status": status})
                tasks[idx] = updated
                self.save(tasks)
                return updated
        raise KeyError(f"unknown task id: {task_id}")

    def by_id(self) -> Dict[str, Task]:
        return {t.id: t for t in self.load()}
