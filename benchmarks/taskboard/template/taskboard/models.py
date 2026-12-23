from dataclasses import dataclass, field
from typing import List


VALID_STATUSES = ("todo", "in_progress", "done")
VALID_PRIORITIES = ("low", "medium", "high")


@dataclass
class Task:
    id: str
    title: str
    status: str = "todo"
    priority: str = "medium"
    tags: List[str] = field(default_factory=list)
    depends_on: List[str] = field(default_factory=list)

    def to_dict(self) -> dict:
        return {
            "id": self.id,
            "title": self.title,
            "status": self.status,
            "priority": self.priority,
            "tags": list(self.tags),
            "depends_on": list(self.depends_on),
        }

    @classmethod
    def from_dict(cls, data: dict) -> "Task":
        status = data.get("status", "todo")
        if status not in VALID_STATUSES:
            raise ValueError(f"invalid status: {status}")
        priority = data.get("priority", "medium")
        if priority not in VALID_PRIORITIES:
            raise ValueError(f"invalid priority: {priority}")
        return cls(
            id=str(data["id"]),
            title=str(data["title"]),
            status=status,
            priority=priority,
            tags=list(data.get("tags", [])),
            depends_on=list(data.get("depends_on", [])),
        )
